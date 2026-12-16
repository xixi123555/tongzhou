//! tz-audit-ledger gRPC 服务入口；默认监听 0.0.0.0:7004。

use ed25519_dalek::SigningKey;
use tz_types::tz::audit::v1::audit_ledger_service_server::AuditLedgerServiceServer;

fn ledger_key_from_env() -> anyhow::Result<SigningKey> {
    match std::env::var("TZ_LEDGER_KEY_HEX") {
        Ok(raw) if !raw.trim().is_empty() => {
            let bytes =
                hex::decode(raw.trim()).map_err(|_| anyhow::anyhow!("TZ_LEDGER_KEY_HEX 不是十六进制"))?;
            let array: [u8; 32] =
                bytes.try_into().map_err(|_| anyhow::anyhow!("TZ_LEDGER_KEY_HEX 必须是 32 字节"))?;
            Ok(SigningKey::from_bytes(&array))
        }
        _ => Ok(SigningKey::generate(&mut rand::rngs::OsRng)),
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let guard = match tz_telemetry::init_telemetry(tz_audit_ledger::SERVICE_NAME) {
        Ok(guard) => Some(guard),
        Err(error) => {
            eprintln!("telemetry 初始化失败: {error}");
            None
        }
    };
    let addr = std::env::var("TZ_AUDIT_LEDGER_ADDR")
        .unwrap_or_else(|_| "0.0.0.0:7004".to_owned())
        .parse::<std::net::SocketAddr>()
        .map_err(|error| anyhow::anyhow!("TZ_AUDIT_LEDGER_ADDR 不是合法地址: {error}"))?;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let local_addr = listener.local_addr()?;
    println!("tz-audit-ledger listening on {local_addr}");
    let incoming = tokio_stream::wrappers::TcpListenerStream::new(listener);
    let service =
        AuditLedgerServiceServer::new(tz_audit_ledger::AuditLedgerService::new(ledger_key_from_env()?));
    tonic::transport::Server::builder()
        .add_service(service)
        .serve_with_incoming_shutdown(incoming, async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    if let Some(guard) = guard {
        if let Err(error) = guard.shutdown() {
            eprintln!("telemetry 关闭失败: {error}");
        }
    }
    Ok(())
}
