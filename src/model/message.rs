//! 消息相关的数据模型。

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Result};
use crate::short_id::is_short_code;

/// 发送目标：单聊（user_openid）或群聊（group_openid）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    C2c(String),
    Group(String),
}

impl Target {
    pub fn c2c(user_openid: impl Into<String>) -> Self {
        Self::C2c(user_openid.into())
    }

    pub fn group(group_openid: impl Into<String>) -> Self {
        Self::Group(group_openid.into())
    }

    /// 会话标识：开启短 id 时是 `g{短码}` / `u{短码}`，
    /// 否则是 `groups/{group_openid}` / `users/{user_openid}`。
    pub fn chat_id(&self) -> String {
        match self {
            Self::Group(id) => chat_text('g', "groups", id),
            Self::C2c(id) => chat_text('u', "users", id),
        }
    }

    /// 从 `groups/{openid}`、`users/{openid}`、`g{短码}`、`u{短码}` 解析。
    pub fn parse(chat_id: &str) -> Result<Self> {
        if let Some(id) = chat_id.strip_prefix("groups/") {
            return Ok(Self::Group(id.to_string()));
        }
        if let Some(id) = chat_id.strip_prefix("users/") {
            return Ok(Self::C2c(id.to_string()));
        }
        if let Some(id) = chat_id.strip_prefix('g')
            && is_short_code(id)
        {
            return Ok(Self::Group(id.to_string()));
        }
        if let Some(id) = chat_id.strip_prefix('u')
            && is_short_code(id)
        {
            return Ok(Self::C2c(id.to_string()));
        }
        Err(Error::Other(format!("无法识别的 chat_id: {chat_id}")))
    }

    /// 路径前缀：`/v2/users/{id}` 或 `/v2/groups/{id}`。
    pub fn prefix(&self) -> String {
        match self {
            Self::C2c(id) => format!("/v2/users/{id}"),
            Self::Group(id) => format!("/v2/groups/{id}"),
        }
    }

    /// 发消息路径。
    pub fn messages_path(&self) -> String {
        format!("{}/messages", self.prefix())
    }

    /// 撤回消息路径。
    pub fn message_path(&self, message_id: &str) -> String {
        format!("{}/messages/{message_id}", self.prefix())
    }

    /// 富媒体上传路径。
    pub fn files_path(&self) -> String {
        format!("{}/files", self.prefix())
    }

    /// 分片上传：申请上传路径。
    pub fn upload_prepare_path(&self) -> String {
        format!("{}/upload_prepare", self.prefix())
    }

    /// 分片上传：上报分片完成路径。
    pub fn upload_part_finish_path(&self) -> String {
        format!("{}/upload_part_finish", self.prefix())
    }
}

/// 消息内容：一个 [`OutgoingMessage`] 只能有一种内容。
#[derive(Debug, Clone)]
pub enum Content {
    /// 纯文本（msg_type=0）
    Text(String),
    /// Markdown（msg_type=2）
    Markdown(Markdown),
    /// 富媒体（msg_type=7）
    Media(MediaInfo),
    /// 图文卡片（msg_type=8）
    Card(MessageCard),
    /// "输入中"状态（msg_type=6，仅单聊）
    InputNotify(InputNotify),
}

/// 被动回复引用的对象。
#[derive(Debug, Clone)]
pub enum ReplyTo {
    /// 回复某条消息（`msg_id` 来自事件里的 `d.id`）
    MsgId(String),
    /// 回应某个事件（`event_id` 来自事件最外层的 `id`，仅少量事件支持）
    EventId(String),
}

/// 待发送的消息。
#[derive(Debug, Clone)]
pub struct OutgoingMessage {
    pub content: Content,
    /// 被动回复引用；为 `None` 时是主动消息
    pub reply: Option<ReplyTo>,
    /// 回复序号，同一 `msg_id` 多次回复时用它区分（1 起，默认 1）
    pub msg_seq: Option<u32>,
    pub keyboard: Option<Keyboard>,
    /// 引用回复的 `REFIDX_...`
    pub message_reference: Option<String>,
    /// 互动召回消息（仅单聊，与 reply 互斥）
    pub is_wakeup: Option<bool>,
}

impl OutgoingMessage {
    pub fn new(content: Content) -> Self {
        Self {
            content,
            reply: None,
            msg_seq: None,
            keyboard: None,
            message_reference: None,
            is_wakeup: None,
        }
    }

    /// 纯文本消息。
    pub fn text(text: impl Into<String>) -> Self {
        Self::new(Content::Text(text.into()))
    }

    /// 原生 Markdown 消息。
    pub fn markdown(markdown: impl Into<String>) -> Self {
        Self::new(Content::Markdown(Markdown {
            content: Some(markdown.into()),
            ..Default::default()
        }))
    }

    /// 富媒体消息（`file_info` 来自上传接口）。
    pub fn media(file_info: impl Into<String>) -> Self {
        Self::new(Content::Media(MediaInfo {
            file_info: file_info.into(),
        }))
    }

    /// 图文卡片消息。
    pub fn card(card: MessageCard) -> Self {
        Self::new(Content::Card(card))
    }

    /// 被动回复：回复指定消息。
    pub fn reply_to(mut self, msg_id: impl Into<String>) -> Self {
        self.reply = Some(ReplyTo::MsgId(msg_id.into()));
        self
    }

    /// 被动回复：回应指定事件。
    pub fn reply_event(mut self, event_id: impl Into<String>) -> Self {
        self.reply = Some(ReplyTo::EventId(event_id.into()));
        self
    }

    /// 设置回复序号。
    pub fn seq(mut self, seq: u32) -> Self {
        self.msg_seq = Some(seq);
        self
    }

    /// 附加按钮键盘。
    pub fn keyboard(mut self, keyboard: Keyboard) -> Self {
        self.keyboard = Some(keyboard);
        self
    }

    /// 引用一条消息。
    pub fn reference(mut self, ref_idx: impl Into<String>) -> Self {
        self.message_reference = Some(ref_idx.into());
        self
    }

    /// 互动召回消息（仅单聊，与被动回复互斥）。
    pub fn wakeup(mut self, on: bool) -> Self {
        self.is_wakeup = Some(on);
        self
    }

    /// 转为接口请求体。
    pub(crate) fn to_body(&self) -> SendBody {
        let mut body = SendBody {
            msg_type: 0,
            content: None,
            markdown: None,
            keyboard: self.keyboard.clone(),
            msg_id: None,
            event_id: None,
            msg_seq: self.msg_seq,
            media: None,
            message_reference: self
                .message_reference
                .as_ref()
                .map(|id| MessageReference {
                    message_id: id.clone(),
                }),
            is_wakeup: self.is_wakeup,
            card: None,
            input_notify: None,
        };

        match &self.content {
            Content::Text(text) => {
                body.msg_type = 0;
                body.content = Some(text.clone());
            }
            Content::Markdown(markdown) => {
                body.msg_type = 2;
                body.markdown = Some(markdown.clone());
            }
            Content::Media(media) => {
                body.msg_type = 7;
                body.media = Some(media.clone());
            }
            Content::Card(card) => {
                body.msg_type = 8;
                body.card = Some(card.clone());
            }
            Content::InputNotify(notify) => {
                body.msg_type = 6;
                body.input_notify = Some(notify.clone());
            }
        }

        match &self.reply {
            Some(ReplyTo::MsgId(id)) => body.msg_id = Some(id.clone()),
            Some(ReplyTo::EventId(id)) => body.event_id = Some(id.clone()),
            None => {}
        }

        body
    }
}

/// 实际发给平台的请求体。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct SendBody {
    pub msg_type: u8,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub markdown: Option<Markdown>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keyboard: Option<Keyboard>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub msg_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub msg_seq: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media: Option<MediaInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_reference: Option<MessageReference>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_wakeup: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<MessageCard>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input_notify: Option<InputNotify>,
}

/// Markdown 消息体。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Markdown {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_template_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub params: Option<Vec<MarkdownParam>>,
}

/// Markdown 模板参数。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MarkdownParam {
    pub key: String,
    pub values: Vec<String>,
}

/// 富媒体引用。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaInfo {
    pub file_info: String,
}

/// 引用回复。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageReference {
    pub message_id: String,
}

/// 图文卡片。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageCard {
    #[serde(rename = "type")]
    pub kind: String,
    pub content: CardContent,
}

impl MessageCard {
    /// 图文模板卡片（type = "tuwen"）。
    pub fn tuwen(
        title: impl Into<String>,
        description: impl Into<String>,
        url: impl Into<String>,
        pic_url: impl Into<String>,
    ) -> Self {
        Self {
            kind: "tuwen".to_string(),
            content: CardContent {
                title: title.into(),
                description: description.into(),
                url: url.into(),
                pic_url: pic_url.into(),
            },
        }
    }
}

/// 图文卡片内容。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CardContent {
    pub title: String,
    pub description: String,
    pub url: String,
    pub pic_url: String,
}

/// "输入中"状态。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InputNotify {
    pub input_type: u8,
    pub input_second: u32,
}

/// 按钮键盘。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Keyboard {
    /// 平台模板键盘。
    Template { id: String },
    /// 自定义键盘，结构较深，暂用原始 JSON 承接。
    Custom { content: Value },
}

/// 发送消息的响应。
#[derive(Debug, Clone, Deserialize)]
pub struct SentMessage {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub timestamp: Option<String>,
    #[serde(default)]
    pub ext_info: Option<ExtInfo>,
}

/// 发送响应里的扩展信息。
#[derive(Debug, Clone, Deserialize)]
pub struct ExtInfo {
    #[serde(default)]
    pub ref_idx: Option<String>,
}

/// 会话标识：短码用单字母前缀，真实 openid 用完整前缀。
fn chat_text(prefix: char, long: &str, id: &str) -> String {
    if is_short_code(id) {
        format!("{prefix}{id}")
    } else {
        format!("{long}/{id}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_short_and_long_chat_id() {
        let short = Target::parse("g1a2b3c4d").unwrap();
        assert_eq!(short, Target::Group("1a2b3c4d".to_string()));
        assert_eq!(short.chat_id(), "g1a2b3c4d");
        assert_eq!(Target::parse("u1a2b3c4d").unwrap().chat_id(), "u1a2b3c4d");

        let long = Target::parse("groups/E3A1B2C4").unwrap();
        assert_eq!(long, Target::Group("E3A1B2C4".to_string()));
        assert_eq!(long.chat_id(), "groups/E3A1B2C4");
    }
}
