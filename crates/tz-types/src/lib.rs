//! proto 生成的协议类型与跨模块公共类型（时间、坐标、ID、错误）。
//!
//! `gen/` 下是 `make proto` 生成的代码，模块层级与 proto 包名保持一致：
//! `tz::<domain>::v1::*`。生成代码内使用 `super::super` 引用兄弟包，因此
//! 必须保持这层模块结构，不能把生成文件挪到别处。

pub mod tz {
    /// `tz.common.v1`：跨模块共享的坐标、显示器、窗口与图像格式。
    pub mod common {
        pub mod v1 {
            include!("gen/tz/common/v1/tz.common.v1.rs");
        }
    }

    /// `tz.action.v1`：观测与动作协议。
    pub mod action {
        pub mod v1 {
            include!("gen/tz/action/v1/tz.action.v1.rs");
        }
    }

    /// `tz.session.v1`：会话、授权与事件流。
    pub mod session {
        pub mod v1 {
            include!("gen/tz/session/v1/tz.session.v1.rs");
        }
    }

    /// `tz.input.v1`：控制端输入事件。
    pub mod input {
        pub mod v1 {
            include!("gen/tz/input/v1/tz.input.v1.rs");
        }
    }

    /// `tz.transport.v1`：信令与 DataChannel 消息。
    pub mod transport {
        pub mod v1 {
            include!("gen/tz/transport/v1/tz.transport.v1.rs");
        }
    }

    /// `tz.identity.v1`：账号、设备绑定、访问码与在线状态。
    pub mod identity {
        // protoc-gen-tonic 0.5.0 生成的客户端/服务端实现里带空 `///` 注释，clippy 会报 empty_docs。
        #[allow(clippy::empty_docs)]
        pub mod v1 {
            include!("gen/tz/identity/v1/tz.identity.v1.rs");
        }
    }

    /// `tz.event.v1`：会话事件流。
    pub mod event {
        pub mod v1 {
            include!("gen/tz/event/v1/tz.event.v1.rs");
        }
    }

    /// `tz.audit.v1`：审计记录与校验结果。
    pub mod audit {
        // protoc-gen-tonic 生成代码含空文档注释，clippy empty_docs 在此模块豁免。
        #[allow(clippy::empty_docs)]
        pub mod v1 {
            include!("gen/tz/audit/v1/tz.audit.v1.rs");
        }
    }

    /// `tz.task.v1`：异步任务。
    pub mod task {
        // tonic 生成的 TaskService 客户端/服务端含空文档注释，在此模块豁免 clippy empty_docs。
        #[allow(clippy::empty_docs)]
        pub mod v1 {
            include!("gen/tz/task/v1/tz.task.v1.rs");
        }
    }

    /// `tz.playbook.v1`：经验沉淀 Playbook。
    pub mod playbook {
        #[allow(clippy::empty_docs)]
        pub mod v1 {
            include!("gen/tz/playbook/v1/tz.playbook.v1.rs");
        }
    }

    /// `tz.transfer.v1`：跨设备文件传输帧。
    pub mod transfer {
        pub mod v1 {
            include!("gen/tz/transfer/v1/tz.transfer.v1.rs");
        }
    }

    /// `tz.semantic.v1`：语义流增量帧。
    pub mod semantic {
        pub mod v1 {
            include!("gen/tz/semantic/v1/tz.semantic.v1.rs");
        }
    }

    /// `tz.gateway.v1`：AI 执行层统一 gRPC 服务。
    pub mod gateway {
        #[allow(clippy::empty_docs)]
        pub mod v1 {
            include!("gen/tz/gateway/v1/tz.gateway.v1.rs");
        }
    }
}

/// proto JSON 映射：REST/MCP/SDK 统一使用 proto 定义的 JSON 形态，避免手写临时 DTO。
pub mod protojson {
    use prost::Message;
    use prost_reflect::{DescriptorPool, DeserializeOptions, DynamicMessage};
    use serde_json::Value;
    use std::sync::LazyLock;

    static POOL: LazyLock<DescriptorPool> = LazyLock::new(|| {
        DescriptorPool::decode(include_bytes!("descriptor.bin").as_ref())
            .expect("内置 proto 描述符集无效，请运行 make proto 重新生成")
    });

    #[derive(Debug, thiserror::Error)]
    pub enum ProtoJsonError {
        #[error("未知 proto 消息类型: {0}")]
        UnknownType(String),
        #[error("JSON 编解码失败: {0}")]
        Json(#[from] serde_json::Error),
        #[error("protobuf 编解码失败: {0}")]
        Protobuf(#[from] prost::DecodeError),
        #[error("protobuf 编码失败: {0}")]
        Encode(#[from] prost::EncodeError),
    }

    fn descriptor(full_name: &str) -> Result<prost_reflect::MessageDescriptor, ProtoJsonError> {
        POOL.get_message_by_name(full_name).ok_or_else(|| ProtoJsonError::UnknownType(full_name.to_owned()))
    }

    /// 把强类型 proto 消息转换为 proto JSON（lowerCamelCase 字段名）。
    pub fn message_to_json<M: Message>(full_name: &str, message: &M) -> Result<Value, ProtoJsonError> {
        let descriptor = descriptor(full_name)?;
        let dynamic = DynamicMessage::decode(descriptor, message.encode_to_vec().as_slice())?;
        serde_json::to_value(&dynamic).map_err(ProtoJsonError::from)
    }

    /// 把 proto JSON 解析为强类型 proto 消息。
    pub fn json_to_message<M: Message + Default>(full_name: &str, value: Value) -> Result<M, ProtoJsonError> {
        let descriptor = descriptor(full_name)?;
        let json = serde_json::to_string(&value)?;
        let mut deserializer = serde_json::Deserializer::from_str(&json);
        let options = DeserializeOptions::new().deny_unknown_fields(true);
        let dynamic: DynamicMessage =
            DynamicMessage::deserialize_with_options(descriptor, &mut deserializer, &options)?;
        deserializer.end()?;
        M::decode(dynamic.encode_to_vec().as_slice()).map_err(ProtoJsonError::from)
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::tz::action::v1::action::Kind;
        use crate::tz::action::v1::{ActRequest, Action, Click};
        use serde_json::json;

        #[test]
        fn act_request_roundtrips_through_proto_json() {
            let request = ActRequest {
                session_id: "s-1".into(),
                task_id: "t-1".into(),
                step: 2,
                idempotency_key: "idem-1".into(),
                action: Some(Action {
                    kind: Some(Kind::Click(Click {
                        target: None,
                        button: "left".into(),
                        count: 1,
                        modifiers: vec![],
                    })),
                }),
                precondition: None,
                expect: None,
                intent: "点击确定".into(),
                timeout_ms: 5000,
                dry_run: false,
            };
            let value = message_to_json("tz.action.v1.ActRequest", &request).expect("转 JSON 失败");
            assert_eq!(value["sessionId"], "s-1");
            assert_eq!(value["action"]["click"]["button"], "left");
            let parsed: ActRequest =
                json_to_message("tz.action.v1.ActRequest", value).expect("解析 JSON 失败");
            assert_eq!(parsed, request);
        }

        #[test]
        fn test_cross_language_conformance() {
            let requests: Vec<Value> =
                serde_json::from_str(include_str!("../../../proto/conformance/act_requests.json"))
                    .expect("读取动作对照集失败");
            let hexes: Vec<String> =
                serde_json::from_str(include_str!("../../../proto/conformance/act_requests.hex.json"))
                    .expect("读取规范 hex 失败");
            assert_eq!(requests.len(), 150);
            assert_eq!(hexes.len(), 150);
            for (request, expected) in requests.iter().zip(hexes.iter()) {
                let message: ActRequest =
                    json_to_message("tz.action.v1.ActRequest", request.clone()).expect("解析对照动作失败");
                let encoded = prost::Message::encode_to_vec(&message);
                let hex = encoded.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
                assert_eq!(hex, *expected);
            }
        }

        #[test]
        fn unknown_type_or_shape_is_rejected() {
            assert!(json_to_message::<ActRequest>("tz.unknown.v1.Nope", json!({})).is_err());
            // 字段类型错误必须报错，不能静默得到默认值。
            assert!(
                json_to_message::<ActRequest>("tz.action.v1.ActRequest", json!({"sessionId": 123})).is_err()
            );
        }
    }
}
