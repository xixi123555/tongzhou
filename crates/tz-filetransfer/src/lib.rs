//! 跨设备文件传输核心（P9-2）：TCP 上的分块文件上传，protobuf 帧 + 长度前缀；
//! 接收端校验 SHA-256、先写临时文件再原子重命名，支持把文件发到设备 B。
//!
//! 当前使用本机/局域网 TCP 直连进行验证，尚未接入 TZ 隧道与 WebRTC `file` DataChannel，
//! “在 B 上打开文件”“直接流式打开远程文件”也尚未实现。

use prost::Message;
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tz_types::tz::transfer::v1::transfer_frame::Kind;
use tz_types::tz::transfer::v1::{FileAck, FileChunk, FileOffer, TransferFrame};

/// 单块数据大小（1 MiB）。
pub const CHUNK_SIZE: usize = 1024 * 1024;
/// 单帧最大字节数（含 protobuf），防止恶意长度分配。
pub const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;

/// 文件传输错误。
#[derive(Debug, thiserror::Error)]
pub enum TransferError {
    #[error("IO 失败: {0}")]
    Io(#[from] std::io::Error),
    #[error("protobuf 编码失败: {0}")]
    Encode(#[from] prost::EncodeError),
    #[error("protobuf 解码失败: {0}")]
    Decode(#[from] prost::DecodeError),
    #[error("传输帧无效: {0}")]
    InvalidFrame(String),
    #[error("传输协议错误: {0}")]
    Protocol(String),
    #[error("文件名校验失败: {0}")]
    InvalidFileName(String),
    #[error("SHA-256 校验失败（期望 {expected}，实际 {actual}）")]
    ChecksumMismatch { expected: String, actual: String },
}

/// 接收完成的文件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceivedFile {
    pub transfer_id: String,
    pub file_name: String,
    pub path: PathBuf,
    pub bytes: u64,
    pub sha256: String,
}

/// 编码带 4 字节大端长度前缀的传输帧。
pub fn encode_frame(frame: &TransferFrame) -> Vec<u8> {
    let payload = frame.encode_to_vec();
    let mut bytes = Vec::with_capacity(4 + payload.len());
    bytes.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    bytes.extend_from_slice(&payload);
    bytes
}

/// 解码带长度前缀的传输帧；校验长度上限与完整性。
pub fn decode_frame(bytes: &[u8]) -> Result<TransferFrame, TransferError> {
    if bytes.len() < 4 {
        return Err(TransferError::InvalidFrame("长度前缀不足 4 字节".into()));
    }
    let length = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
    if length > MAX_FRAME_BYTES {
        return Err(TransferError::InvalidFrame(format!("帧长度 {length} 超过上限 {MAX_FRAME_BYTES}")));
    }
    if bytes.len() - 4 != length {
        return Err(TransferError::InvalidFrame(format!(
            "帧长度不匹配：前缀 {length}，实际 {}",
            bytes.len() - 4
        )));
    }
    Ok(TransferFrame::decode(&bytes[4..])?)
}

async fn write_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    frame: &TransferFrame,
) -> Result<(), TransferError> {
    writer.write_all(&encode_frame(frame)).await?;
    writer.flush().await?;
    Ok(())
}

async fn read_frame<R: AsyncRead + Unpin>(reader: &mut R) -> Result<TransferFrame, TransferError> {
    let mut prefix = [0u8; 4];
    reader.read_exact(&mut prefix).await?;
    let length = u32::from_be_bytes(prefix) as usize;
    if length > MAX_FRAME_BYTES {
        return Err(TransferError::InvalidFrame(format!("帧长度 {length} 超过上限 {MAX_FRAME_BYTES}")));
    }
    let mut payload = vec![0u8; length];
    reader.read_exact(&mut payload).await?;
    Ok(TransferFrame::decode(payload.as_slice())?)
}

fn validate_transfer_id(transfer_id: &str) -> Result<(), TransferError> {
    if transfer_id.is_empty()
        || transfer_id.len() > 64
        || !transfer_id.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
    {
        return Err(TransferError::Protocol("transfer_id 只能包含字母数字与 -_，长度 1..=64".into()));
    }
    Ok(())
}

fn validate_file_name(file_name: &str) -> Result<(), TransferError> {
    if file_name.is_empty()
        || file_name == "."
        || file_name == ".."
        || file_name.contains('/')
        || file_name.contains('\\')
        || file_name.contains('\0')
    {
        return Err(TransferError::InvalidFileName(file_name.to_owned()));
    }
    Ok(())
}

async fn send_ack<W: AsyncWrite + Unpin>(
    writer: &mut W,
    transfer_id: &str,
    received_bytes: u64,
    complete: bool,
    sha256: &str,
    error: &str,
) -> Result<(), TransferError> {
    write_frame(
        writer,
        &TransferFrame {
            kind: Some(Kind::Ack(FileAck {
                transfer_id: transfer_id.to_owned(),
                received_bytes,
                complete,
                sha256: sha256.to_owned(),
                error: error.to_owned(),
            })),
        },
    )
    .await
}

/// 接收一条连接上的单次文件传输（服务器端）。
pub async fn receive_file(stream: TcpStream, destination_dir: &Path) -> Result<ReceivedFile, TransferError> {
    let (mut reader, mut writer) = stream.into_split();
    let first = read_frame(&mut reader).await?;
    let offer = match first.kind {
        Some(Kind::Offer(offer)) => offer,
        _ => return Err(TransferError::Protocol("首帧必须是 FileOffer".into())),
    };
    if let Err(error) = validate_transfer_id(&offer.transfer_id) {
        let _ = send_ack(&mut writer, &offer.transfer_id, 0, false, "", &error.to_string()).await;
        return Err(error);
    }
    if let Err(error) = validate_file_name(&offer.file_name) {
        let _ = send_ack(&mut writer, &offer.transfer_id, 0, false, "", &error.to_string()).await;
        return Err(error);
    }
    tokio::fs::create_dir_all(destination_dir).await?;
    let temp_path = destination_dir.join(format!(".tz-{}-{}.part", offer.transfer_id, offer.file_name));
    let mut file = tokio::fs::File::create(&temp_path).await?;
    let mut hasher = Sha256::new();
    let mut received = 0u64;
    while received < offer.size {
        let frame = match read_frame(&mut reader).await {
            Ok(frame) => frame,
            Err(error) => {
                let _ = tokio::fs::remove_file(&temp_path).await;
                return Err(error);
            }
        };
        let chunk = match frame.kind {
            Some(Kind::Chunk(chunk)) => chunk,
            _ => {
                let _ = tokio::fs::remove_file(&temp_path).await;
                let _ =
                    send_ack(&mut writer, &offer.transfer_id, received, false, "", "期望 FileChunk").await;
                return Err(TransferError::Protocol("期望 FileChunk".into()));
            }
        };
        if chunk.transfer_id != offer.transfer_id || chunk.offset != received {
            let _ = tokio::fs::remove_file(&temp_path).await;
            let _ = send_ack(
                &mut writer,
                &offer.transfer_id,
                received,
                false,
                "",
                "chunk 的 transfer_id/offset 不匹配",
            )
            .await;
            return Err(TransferError::Protocol("chunk 的 transfer_id/offset 不匹配".into()));
        }
        let next = received + chunk.data.len() as u64;
        if next > offer.size {
            let _ = tokio::fs::remove_file(&temp_path).await;
            let _ = send_ack(&mut writer, &offer.transfer_id, received, false, "", "数据超过声明的文件大小")
                .await;
            return Err(TransferError::Protocol("数据超过声明的文件大小".into()));
        }
        file.write_all(&chunk.data).await?;
        hasher.update(&chunk.data);
        received = next;
    }
    file.flush().await?;
    file.sync_all().await?;
    drop(file);
    let actual_sha = hex::encode(hasher.finalize());
    if !offer.sha256.is_empty() && !offer.sha256.eq_ignore_ascii_case(&actual_sha) {
        let _ = tokio::fs::remove_file(&temp_path).await;
        let _ =
            send_ack(&mut writer, &offer.transfer_id, received, false, &actual_sha, "SHA-256 校验失败").await;
        return Err(TransferError::ChecksumMismatch { expected: offer.sha256, actual: actual_sha });
    }
    let final_path = destination_dir.join(&offer.file_name);
    tokio::fs::rename(&temp_path, &final_path).await?;
    send_ack(&mut writer, &offer.transfer_id, received, true, &actual_sha, "").await?;
    Ok(ReceivedFile {
        transfer_id: offer.transfer_id,
        file_name: offer.file_name,
        path: final_path,
        bytes: received,
        sha256: actual_sha,
    })
}

/// 等待一个连接并完成一次文件接收。
pub async fn serve_one(
    listener: &TcpListener,
    destination_dir: &Path,
) -> Result<ReceivedFile, TransferError> {
    let (stream, _) = listener.accept().await?;
    receive_file(stream, destination_dir).await
}

/// 发送文件到指定地址；返回接收端确认（`complete=false` 时查看 `error`）。
pub async fn send_file_to(
    address: SocketAddr,
    transfer_id: &str,
    file_name: &str,
    size: u64,
    sha256: &str,
    source: &mut (impl AsyncRead + Unpin),
) -> Result<FileAck, TransferError> {
    let stream = TcpStream::connect(address).await?;
    send_file_stream(stream, transfer_id, file_name, size, sha256, source).await
}

/// 从已有连接发送一次文件传输。
pub async fn send_file_stream(
    stream: TcpStream,
    transfer_id: &str,
    file_name: &str,
    size: u64,
    sha256: &str,
    source: &mut (impl AsyncRead + Unpin),
) -> Result<FileAck, TransferError> {
    validate_transfer_id(transfer_id)?;
    let (mut reader, mut writer) = stream.into_split();
    write_frame(
        &mut writer,
        &TransferFrame {
            kind: Some(Kind::Offer(FileOffer {
                transfer_id: transfer_id.to_owned(),
                file_name: file_name.to_owned(),
                size,
                sha256: sha256.to_owned(),
            })),
        },
    )
    .await?;
    let mut offset = 0u64;
    let mut buffer = vec![0u8; CHUNK_SIZE];
    while offset < size {
        let remaining = (size - offset).min(CHUNK_SIZE as u64) as usize;
        let read = source.read(&mut buffer[..remaining]).await?;
        if read == 0 {
            return Err(TransferError::Protocol(format!(
                "数据源提前结束：已发送 {offset} 字节，声明大小 {size}"
            )));
        }
        write_frame(
            &mut writer,
            &TransferFrame {
                kind: Some(Kind::Chunk(FileChunk {
                    transfer_id: transfer_id.to_owned(),
                    offset,
                    data: buffer[..read].to_vec(),
                })),
            },
        )
        .await?;
        offset += read as u64;
    }
    let ack_frame = read_frame(&mut reader).await?;
    match ack_frame.kind {
        Some(Kind::Ack(ack)) => Ok(ack),
        _ => Err(TransferError::Protocol("未收到 FileAck".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_dir(name: &str) -> PathBuf {
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        std::env::temp_dir().join(format!("tz-filetransfer-{name}-{}-{stamp}", std::process::id()))
    }

    fn sha256_hex(data: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(data);
        hex::encode(hasher.finalize())
    }

    #[test]
    fn frames_roundtrip_and_reject_bad_lengths() {
        let frame = TransferFrame {
            kind: Some(Kind::Offer(FileOffer {
                transfer_id: "t1".into(),
                file_name: "a.txt".into(),
                size: 3,
                sha256: String::new(),
            })),
        };
        let encoded = encode_frame(&frame);
        let decoded = decode_frame(&encoded).expect("解码失败");
        assert_eq!(decoded, frame);
        assert!(decode_frame(&encoded[..3]).is_err());
        let mut bad = encoded.clone();
        bad[0] = 0x7f;
        assert!(decode_frame(&bad).is_err());
    }

    #[tokio::test]
    async fn transfers_file_over_tcp_with_sha_verification() {
        let data: Vec<u8> = (0..(2 * 1024 * 1024 + 123)).map(|index| (index % 251) as u8).collect();
        let expected_sha = sha256_hex(&data);
        let directory = temp_dir("ok");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("绑定失败");
        let address = listener.local_addr().expect("地址缺失");
        let dir_for_server = directory.clone();
        let server = tokio::spawn(async move { serve_one(&listener, &dir_for_server).await });
        let mut source: &[u8] = &data;
        let ack = send_file_to(address, "t-e2e", "report.bin", data.len() as u64, &expected_sha, &mut source)
            .await
            .expect("发送失败");
        assert!(ack.complete);
        assert_eq!(ack.received_bytes, data.len() as u64);
        assert_eq!(ack.sha256, expected_sha);
        let received = server.await.expect("服务器任务失败").expect("接收失败");
        assert_eq!(received.file_name, "report.bin");
        assert_eq!(received.bytes, data.len() as u64);
        assert_eq!(received.sha256, expected_sha);
        let written = tokio::fs::read(&received.path).await.expect("读取失败");
        assert_eq!(written, data);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[tokio::test]
    async fn checksum_mismatch_is_rejected_and_no_file_is_committed() {
        let data = vec![7u8; 4096];
        let directory = temp_dir("checksum");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("绑定失败");
        let address = listener.local_addr().expect("地址缺失");
        let dir_for_server = directory.clone();
        let server = tokio::spawn(async move { serve_one(&listener, &dir_for_server).await });
        let mut source: &[u8] = &data;
        let ack = send_file_to(address, "t-bad", "bad.bin", data.len() as u64, &"00".repeat(32), &mut source)
            .await
            .expect("发送调用失败");
        assert!(!ack.complete);
        assert!(ack.error.contains("SHA-256"));
        assert!(server.await.expect("服务器任务失败").is_err());
        assert!(!directory.join("bad.bin").exists());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[tokio::test]
    async fn path_traversal_file_name_is_rejected() {
        let data = vec![1u8; 128];
        let directory = temp_dir("name");
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("绑定失败");
        let address = listener.local_addr().expect("地址缺失");
        let dir_for_server = directory.clone();
        let server = tokio::spawn(async move { serve_one(&listener, &dir_for_server).await });
        let mut source: &[u8] = &data;
        let ack = send_file_to(address, "t-name", "../escape.bin", data.len() as u64, "", &mut source)
            .await
            .expect("发送调用失败");
        assert!(!ack.complete);
        assert!(ack.error.contains("文件名"));
        assert!(server.await.expect("服务器任务失败").is_err());
        assert!(!directory.parent().unwrap().join("escape.bin").exists());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn file_names_and_transfer_ids_are_validated() {
        assert!(validate_file_name("report.pdf").is_ok());
        assert!(validate_file_name("../x").is_err());
        assert!(validate_file_name("").is_err());
        assert!(validate_transfer_id("abc-123_XYZ").is_ok());
        assert!(validate_transfer_id("bad/id").is_err());
    }
}
