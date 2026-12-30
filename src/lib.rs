//! QQ 开放平台机器人 API v2 的 Rust SDK。
//!
//! # 模块
//! - [`bot`]：上层入口（一个 [`Bot`] 就能收发消息）
//! - [`client`]：API 客户端（鉴权、错误解析、按规则重试）
//! - [`api`]：具体接口（消息、富媒体上传）
//! - [`model`]：数据模型（事件、消息、富媒体、网关）
//! - [`gateway`]：WebSocket 网关（心跳、重连、Resume）
//! - [`config`] / [`token`]：凭证与 AccessToken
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
pub mod config;
mod digest;
pub mod error;
pub mod gateway;
pub mod model;
pub mod short_id;
pub mod token;

pub use bot::{Bot, To};
pub use cache::FileCache;
pub use client::BotClient;
pub use config::Credentials;
pub use error::{Error, Result};
pub use model::event::{Attachment, Event, EventKind, RawEvent};
pub use model::gateway::Intents;
pub use model::media::{FileType, UploadedFile};
pub use model::message::{OutgoingMessage, Target};
pub use short_id::ShortId;
