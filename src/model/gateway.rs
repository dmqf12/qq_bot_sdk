//! 网关协议相关的数据模型。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 网关 opcode。
pub mod op {
    /// 事件推送
    pub const DISPATCH: u8 = 0;
    /// 心跳
    pub const HEARTBEAT: u8 = 1;
    /// 鉴权
    pub const IDENTIFY: u8 = 2;
    /// 恢复会话
    pub const RESUME: u8 = 6;
    /// 服务端要求重连
    pub const RECONNECT: u8 = 7;
    /// 鉴权失败，需要重新 identify
    pub const INVALID_SESSION: u8 = 9;
    /// 连接后首包，含心跳间隔
    pub const HELLO: u8 = 10;
    /// 心跳回执
    pub const HEARTBEAT_ACK: u8 = 11;
}

/// 事件订阅位（按需按位或组合）。
///
/// 默认有权限的是 `GUILDS`、`GUILD_MEMBERS`、`PUBLIC_GUILD_MESSAGES`，
/// 其余需要在开放平台申请权限。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Intents(pub u32);

impl Intents {
    pub const GUILDS: Self = Self(1 << 0);
    pub const GUILD_MEMBERS: Self = Self(1 << 1);
    pub const GUILD_MESSAGES: Self = Self(1 << 9);
    pub const GUILD_MESSAGE_REACTIONS: Self = Self(1 << 10);
    pub const DIRECT_MESSAGE: Self = Self(1 << 12);
    /// 群聊 + 单聊事件（GROUP_AT_MESSAGE_CREATE / C2C_MESSAGE_CREATE / GROUP_JOIN_REQUEST 等）
    pub const GROUP_AND_C2C_EVENT: Self = Self(1 << 25);
    pub const INTERACTION: Self = Self(1 << 26);
    pub const MESSAGE_AUDIT: Self = Self(1 << 27);
    pub const FORUMS_EVENT: Self = Self(1 << 28);
    pub const AUDIO_ACTION: Self = Self(1 << 29);
    pub const PUBLIC_GUILD_MESSAGES: Self = Self(1 << 30);

    pub fn bits(self) -> u32 {
        self.0
    }
}

impl std::ops::BitOr for Intents {
    type Output = Self;

    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

/// 网关收发报文。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Payload {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub op: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub d: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub s: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
}

impl Payload {
    pub fn new(op: u8, d: Value) -> Self {
        Self {
            op: Some(op),
            d: Some(d),
            s: None,
            t: None,
            id: None,
        }
    }
}

/// `GET /gateway` 的响应。
#[derive(Debug, Clone, Deserialize)]
pub struct GatewayUrl {
    pub url: String,
}

/// op=10 Hello。
#[derive(Debug, Clone, Deserialize)]
pub struct Hello {
    /// 心跳间隔（毫秒）
    pub heartbeat_interval: u64,
}

/// `READY` 事件的数据。
#[derive(Debug, Clone, Deserialize)]
pub struct Ready {
    #[serde(default)]
    pub session_id: String,
}
