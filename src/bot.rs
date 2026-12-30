//! 上层入口：一个 [`Bot`] 就能收消息、发消息。

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

use futures_util::future::BoxFuture;

use crate::api::interaction::InteractionCode;
use crate::client::{BotClient, Credentials};
use crate::error::{Error, Result};
use crate::gateway::{EventHandler, Gateway, GatewayOptions};
use crate::model::event::{Event, EventKind};
use crate::model::gateway::Intents;
use crate::model::media::FileType;
use crate::model::message::{OutgoingMessage, SentMessage, Target};
use crate::model::panel::{Panel, PanelItem, PanelScope};
use crate::short_id::SHORT_ID_DIR;

/// 事件回调：`Fn(事件, Bot)`，在独立任务里执行，不阻塞收包。
type Handler = Arc<dyn Fn(Event, Bot) -> BoxFuture<'static, ()> + Send + Sync>;

/// 发送目标：一条收到的事件（被动回复），或一个 chat_id（主动消息）。
#[derive(Debug, Clone)]
pub struct To {
    pub chat_id: String,
    /// 被动回复的消息 id；主动消息为 `None`
    pub msg_id: Option<String>,
    /// 回应事件的 event_id；普通消息为 `None`
    pub event_id: Option<String>,
}

impl To {
    /// 主动消息：`chat_id` 形如 `groups/{group_openid}` / `users/{user_openid}`，
    /// 开启短 id 时传 `g{短码}` / `u{短码}`。
    pub fn new(chat_id: impl Into<String>) -> Self {
        Self {
            chat_id: chat_id.into(),
            msg_id: None,
            event_id: None,
        }
    }

    fn target(&self) -> Result<Target> {
        Target::parse(&self.chat_id)
    }
}

impl From<&Event> for To {
    fn from(event: &Event) -> Self {
        let (msg_id, event_id) = match event.kind {
            EventKind::Interaction => (None, Some(event.event_id.as_str())),
            _ => (Some(event.msg_id.as_str()), None),
        };
        Self {
            chat_id: event.chat_id.clone(),
            msg_id: msg_id.filter(|id| !id.is_empty()).map(str::to_string),
            event_id: event_id.filter(|id| !id.is_empty()).map(str::to_string),
        }
    }
}

impl From<&str> for To {
    fn from(chat_id: &str) -> Self {
        Self::new(chat_id)
    }
}

impl From<String> for To {
    fn from(chat_id: String) -> Self {
        Self::new(chat_id)
    }
}

/// 机器人：持有客户端，负责连网关、分发事件、发消息。
///
/// 需要短 id 时在 `on_event` 前加 `.enable_short_id()?`。
///
/// ```no_run
/// use qq_bot_sdk::Bot;
///
/// # async fn demo() -> Result<(), Box<dyn std::error::Error>> {
/// Bot::new("你的 appid", "你的 secret")
///     .on_event(|event, bot| async move {
///         if event.content == "ping" {
///             let _ = bot.send_text(&event, "pong").await;
///         }
///     })
///     .run()
///     .await?;
/// # Ok(())
/// # }
/// ```
#[derive(Clone)]
pub struct Bot {
    client: Arc<BotClient>,
    intents: Intents,
    handler: Option<Handler>,
}

impl Bot {
    /// 用 appid / secret 创建。
    pub fn new(app_id: impl Into<String>, client_secret: impl Into<String>) -> Self {
        Self::with_credentials(Credentials::new(app_id, client_secret))
    }

    /// 用凭证创建。
    pub fn with_credentials(creds: Credentials) -> Self {
        Self {
            client: Arc::new(BotClient::new(creds)),
            intents: Intents::GROUP_AND_C2C_EVENT,
            handler: None,
        }
    }

    /// 改用其它 `file_info` 缓存路径（默认 `file_info.json`）。
    pub fn with_file_cache(mut self, path: impl Into<PathBuf>) -> Result<Self> {
        self.client = Arc::new(BotClient::clone(&self.client).with_file_cache(path)?);
        Ok(self)
    }

    /// 启用短 id：事件里的 id 都换成短码，映射存在 `qqid/`。
    pub fn enable_short_id(self) -> Result<Self> {
        self.enable_short_id_in(SHORT_ID_DIR)
    }

    /// 启用短 id，并指定映射目录。
    pub fn enable_short_id_in(mut self, dir: impl Into<PathBuf>) -> Result<Self> {
        self.client = Arc::new(BotClient::clone(&self.client).with_short_id(dir)?);
        Ok(self)
    }

    /// 改订阅的事件类型，默认 `GROUP_AND_C2C_EVENT`。
    pub fn intents(mut self, intents: Intents) -> Self {
        self.intents = intents;
        self
    }

    /// API 客户端。
    pub fn client(&self) -> &BotClient {
        &self.client
    }

    /// 注册事件回调；回调里拿到的 `Bot` 可以直接发消息。
    pub fn on_event<F, Fut>(mut self, handler: F) -> Self
    where
        F: Fn(Event, Bot) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let handler = Arc::new(handler);
        self.handler = Some(Arc::new(move |event, bot| {
            let handler = Arc::clone(&handler);
            Box::pin(async move { handler(event, bot).await })
        }));
        self
    }

    /// 连上网关开始收事件，断线自动重连，直到进程退出。
    pub async fn run(self) -> Result<()> {
        let handler = self
            .handler
            .clone()
            .ok_or_else(|| Error::Other("先用 on_event 注册回调".into()))?;
        let bot = self.clone();
        let event_handler: EventHandler = Arc::new(move |event: Event| {
            let handler = Arc::clone(&handler);
            let bot = bot.clone();
            Box::pin(async move { handler(event, bot).await })
        });

        Gateway::new(Arc::clone(&self.client), GatewayOptions::new(self.intents))
            .run(event_handler)
            .await
    }

    /// 发任意消息；`to` 可以是一条事件（被动回复）或 chat_id（主动消息）。
    pub async fn send(&self, to: impl Into<To>, message: OutgoingMessage) -> Result<SentMessage> {
        let to = to.into();
        let target = to.target()?;
        self.client
            .send_message(&target, &bind_reply(&to, message))
            .await
    }

    /// 发文本消息。
    pub async fn send_text(
        &self,
        to: impl Into<To>,
        text: impl Into<String>,
    ) -> Result<SentMessage> {
        self.send(to, OutgoingMessage::text(text)).await
    }

    /// 发 Markdown 消息。
    pub async fn send_markdown(
        &self,
        to: impl Into<To>,
        markdown: impl Into<String>,
    ) -> Result<SentMessage> {
        self.send(to, OutgoingMessage::markdown(markdown)).await
    }

    /// 发图片（本地路径或 http(s) 链接）。
    pub async fn send_picture(
        &self,
        to: impl Into<To>,
        source: impl AsRef<str>,
    ) -> Result<SentMessage> {
        self.send_media(to.into(), FileType::Image, source.as_ref())
            .await
    }

    /// 发语音（本地路径或 http(s) 链接）。
    pub async fn send_voice(
        &self,
        to: impl Into<To>,
        source: impl AsRef<str>,
    ) -> Result<SentMessage> {
        self.send_media(to.into(), FileType::Voice, source.as_ref())
            .await
    }

    /// 发文件（本地路径或 http(s) 链接）。
    pub async fn send_file(
        &self,
        to: impl Into<To>,
        source: impl AsRef<str>,
    ) -> Result<SentMessage> {
        self.send_media(to.into(), FileType::File, source.as_ref())
            .await
    }

    /// 回应互动事件（按钮回调 / 快捷菜单）：收到事件后 3 秒内必须调用，
    /// 否则用户端一直转圈。只回应一次，之后可以正常给该会话发消息。
    pub async fn respond_interaction(
        &self,
        event: &Event,
        result: InteractionCode,
    ) -> Result<()> {
        let interaction = event
            .interaction
            .as_ref()
            .ok_or_else(|| Error::Other("这不是互动事件".into()))?;
        self.client
            .respond_interaction(&interaction.id, result)
            .await
    }

    /// 注册指令：新建一个对该场景全体生效的指令面板，返回 `panel_id`。
    ///
    /// ```
    /// # use qq_bot_sdk::{PanelItem, PanelScope};
    /// let items = vec![
    ///     PanelItem::command("/add", "添加提醒"),
    ///     PanelItem::command("/list", "查看提醒"),
    ///     PanelItem::link("官网", "打开官网", "https://example.com"),
    /// ];
    /// # let _ = (items, PanelScope::Group);
    /// ```
    pub async fn register_commands(
        &self,
        scope: PanelScope,
        items: Vec<PanelItem>,
    ) -> Result<String> {
        self.client
            .create_panel(scope, &Panel::new(items), Vec::new())
            .await
    }

    /// 覆盖已注册的指令。
    pub async fn update_commands(&self, panel_id: &str, items: Vec<PanelItem>) -> Result<()> {
        self.client
            .update_panel(panel_id, &Panel::new(items))
            .await
    }

    /// 用短码查回原始 id（`chat_id` / `user_id` 返回 openid，`msg_id` / `event_id` 返回原串）。
    ///
    /// 需要先 `enable_short_id()`。
    pub fn original_id(&self, short: &str) -> Result<String> {
        self.client.original_id(short)
    }

    /// 撤回消息：自己 2 分钟内发的，或机器人是群管理员时可撤回他人的消息。
    pub async fn delete_msg(&self, chat_id: &str, msg_id: &str) -> Result<()> {
        let target = Target::parse(chat_id)?;
        self.client.delete_message(&target, msg_id).await
    }

    /// 上传后发富媒体消息。
    async fn send_media(&self, to: To, file_type: FileType, source: &str) -> Result<SentMessage> {
        let target = to.target()?;
        let file_info = self.client.upload_file(&target, source, file_type).await?;
        self.client
            .send_message(&target, &bind_reply(&to, OutgoingMessage::media(file_info)))
            .await
    }
}

/// 被动回复时自动把 `msg_id` / `event_id` 写进消息体。
fn bind_reply(to: &To, message: OutgoingMessage) -> OutgoingMessage {
    if let Some(msg_id) = &to.msg_id {
        return message.reply_to(msg_id.clone());
    }
    if let Some(event_id) = &to.event_id {
        return message.reply_event(event_id.clone());
    }
    message
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::event::RawEvent;
    use serde_json::json;

    fn event(t: &str, d: serde_json::Value) -> Event {
        Event::from_raw(RawEvent {
            id: None,
            t: t.to_string(),
            d,
            s: None,
        })
    }

    #[test]
    fn to_from_event() {
        let text = event(
            "C2C_MESSAGE_CREATE",
            json!({ "id": "MSG", "author": { "user_openid": "U1" } }),
        );
        let to = To::from(&text);
        assert_eq!(to.msg_id.as_deref(), Some("MSG"));
        assert!(to.event_id.is_none());

        // 没有 msg_id 的事件不能回空串
        let join = event(
            "GROUP_JOIN_REQUEST",
            json!({ "group_openid": "G1", "member_openid": "M1" }),
        );
        assert!(To::from(&join).msg_id.is_none());

        let interaction = event(
            "INTERACTION_CREATE",
            json!({ "id": "IT", "type": 11, "scene": "c2c", "user_openid": "U1" }),
        );
        let to = To::from(&interaction);
        assert!(to.msg_id.is_none());
        assert!(to.event_id.is_none());
    }
}
