//! QQ 开放平台机器人 API v2 的 Rust SDK。
//!
//! # 模块
//! - [`bot`]：上层入口（一个 [`Bot`] 就能收发消息）
//! - [`api`]：具体接口（消息、富媒体上传、互动回应、指令面板）
//! - [`model`]：数据模型（事件、消息、富媒体、指令面板、网关）
//! - [`gateway`]：WebSocket 网关（心跳、重连、Resume）
//! - [`client`] / [`token`]：API 客户端（含凭证）与 AccessToken
//! - [`cache`]：`file_info` 缓存
//! - [`short_id`]：把长 id 压成短码（可选，`Bot::enable_short_id`）
//!
//! # 快速上手
//! ```no_run
//! use qq_bot_sdk::Bot;
//!
//! # async fn demo() -> Result<(), Box<dyn std::error::Error>> {
//! Bot::new("你的 appid", "你的 secret")
//!     .on_event(|event, bot| async move {
//!         if event.content == "ping" {
//!             let _ = bot.send_text(&event, "pong").await;
//!         }
//!     })
//!     .run()
//!     .await?;
//! # Ok(())
//! # }
//! ```

pub mod api;
pub mod bot;
pub mod cache;
pub mod client;
mod digest;
pub mod error;
pub mod gateway;
pub mod model;
pub mod short_id;
pub mod token;

pub use api::interaction::InteractionCode;
pub use bot::{Bot, To};
pub use cache::FileCache;
pub use client::{BotClient, Credentials};
pub use error::{Error, Result};
pub use model::event::{Attachment, Event, EventKind, Interaction, RawEvent};
pub use model::gateway::Intents;
pub use model::media::{FileType, UploadedFile};
pub use model::message::{
    Button, ButtonAction, ButtonStyle, Content, Keyboard, OutgoingMessage, ReplyTo, Target,
};
pub use model::panel::{Panel, PanelItem, PanelItemType, PanelPage, PanelRecord, PanelScope};
pub use short_id::ShortId;
