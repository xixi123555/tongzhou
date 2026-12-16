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

    /// `tz.event.v1`：会话事件流。
    pub mod event {
        pub mod v1 {
            include!("gen/tz/event/v1/tz.event.v1.rs");
        }
    }

    /// `tz.audit.v1`：审计记录与校验结果。
    pub mod audit {
        pub mod v1 {
            include!("gen/tz/audit/v1/tz.audit.v1.rs");
        }
    }

    /// `tz.task.v1`：异步任务。
    pub mod task {
        pub mod v1 {
            include!("gen/tz/task/v1/tz.task.v1.rs");
        }
    }
}
