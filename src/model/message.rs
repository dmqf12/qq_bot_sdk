//! 消息相关的数据模型。

use serde::{Deserialize, Serialize};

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

    /// "输入中"状态（仅单聊）。
    pub fn input_notify(input_type: u8, input_second: u32) -> Self {
        Self::new(Content::InputNotify(InputNotify {
            input_type,
            input_second,
        }))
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

    /// 指定回复序号（默认随机）。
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
            Some(ReplyTo::MsgId(id)) => {
                body.msg_id = Some(id.clone());
                // 同一个 msg_id 多次回复靠 msg_seq 区分，默认随机
                if body.msg_seq.is_none() {
                    body.msg_seq = Some(fastrand::u32(1..=1_000_000));
                }
            }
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

/// 按钮键盘：平台模板（`id`）或自定义布局（`content`）。
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Keyboard {
    /// 平台模板键盘。
    Template { id: String },
    /// 自定义键盘。
    Custom { content: KeyboardContent },
}

impl Keyboard {
    /// 平台模板键盘。
    pub fn template(id: impl Into<String>) -> Self {
        Self::Template { id: id.into() }
    }

    /// 自定义键盘：按行给按钮，从上到下、从左到右。
    pub fn rows(rows: Vec<Vec<Button>>) -> Self {
        Self::Custom {
            content: KeyboardContent {
                rows: rows
                    .into_iter()
                    .map(|buttons| KeyboardRow { buttons })
                    .collect(),
            },
        }
    }

    /// 自定义键盘：只有一行按钮。
    pub fn row(buttons: Vec<Button>) -> Self {
        Self::rows(vec![buttons])
    }
}

/// 自定义键盘布局。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyboardContent {
    pub rows: Vec<KeyboardRow>,
}

/// 一行按钮。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeyboardRow {
    pub buttons: Vec<Button>,
}

/// 键盘按钮。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Button {
    /// 按钮 id，同一键盘内唯一。
    pub id: String,
    /// 按钮外观。
    pub render_data: RenderData,
    /// 点击行为。
    pub action: ButtonAction,
    /// 同一分组内点了一个，其它按钮变灰（仅回调按钮有效）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
}

impl Button {
    /// 回调按钮：点击后平台推 `INTERACTION_CREATE` 事件，`data` 原样带回。
    pub fn callback(
        id: impl Into<String>,
        label: impl Into<String>,
        data: impl Into<String>,
    ) -> Self {
        Self::new(id, label, ButtonAction::callback(data))
    }

    /// 指令按钮：点击后在输入框插入 `@机器人 <data>`，用户再发送。
    pub fn command(
        id: impl Into<String>,
        label: impl Into<String>,
        data: impl Into<String>,
    ) -> Self {
        Self::new(id, label, ButtonAction::command(data))
    }

    /// 跳转按钮：点击打开 `http(s)` 链接。
    pub fn link(id: impl Into<String>, label: impl Into<String>, url: impl Into<String>) -> Self {
        Self::new(id, label, ButtonAction::link(url))
    }

    /// 点击后的按钮文字，不设则不变。
    pub fn clicked_label(mut self, label: impl Into<String>) -> Self {
        self.render_data.visited_label = Some(label.into());
        self
    }

    /// 按钮样式。
    pub fn style(mut self, style: ButtonStyle) -> Self {
        self.render_data.style = style;
        self
    }

    /// 同组按钮互斥变灰（仅回调按钮有效）。
    pub fn group(mut self, group_id: impl Into<String>) -> Self {
        self.group_id = Some(group_id.into());
        self
    }

    /// 自定义点击行为（权限、直接发送等）。
    pub fn with_action(
        id: impl Into<String>,
        label: impl Into<String>,
        action: ButtonAction,
    ) -> Self {
        Self::new(id, label, action)
    }

    fn new(id: impl Into<String>, label: impl Into<String>, action: ButtonAction) -> Self {
        Self {
            id: id.into(),
            render_data: RenderData {
                label: label.into(),
                visited_label: None,
                style: ButtonStyle::Grey,
            },
            action,
            group_id: None,
        }
    }
}

/// 按钮外观。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RenderData {
    /// 按钮文字，最多 10 个字。
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visited_label: Option<String>,
    pub style: ButtonStyle,
}

/// 按钮样式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonStyle {
    /// 灰色线框
    Grey,
    /// 蓝色线框
    Line,
    /// 白底红字
    Warning,
    /// 蓝底白字
    Primary,
}

impl ButtonStyle {
    /// 平台取值。
    pub fn code(self) -> u8 {
        match self {
            Self::Grey => 0,
            Self::Line => 1,
            Self::Warning => 3,
            Self::Primary => 4,
        }
    }
}

impl Serialize for ButtonStyle {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_u8(self.code())
    }
}

impl<'de> Deserialize<'de> for ButtonStyle {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        Ok(match u8::deserialize(deserializer)? {
            1 => Self::Line,
            3 => Self::Warning,
            4 => Self::Primary,
            _ => Self::Grey,
        })
    }
}

/// 按钮点击行为的类型取值。
pub mod action_type {
    /// 跳转链接，`data` 是链接。
    pub const LINK: u8 = 0;
    /// 回调后台，推互动事件。
    pub const CALLBACK: u8 = 1;
    /// 指令，点击后往输入框插 `@机器人 data`。
    pub const COMMAND: u8 = 2;
}

/// 按钮点击行为。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ButtonAction {
    #[serde(rename = "type")]
    pub kind: u8,
    /// 链接（type=0）或回调数据（type=1、2）。
    pub data: String,
    /// 可点权限，不传则所有人可点。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permission: Option<Permission>,
    /// 客户端版本过低时的提示。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsupport_tips: Option<String>,
    /// 指令按钮：点击后直接发送 `data`（仅单聊）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enter: Option<bool>,
    /// 指令按钮：发送时引用本条消息（仅单聊）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply: Option<bool>,
}

impl ButtonAction {
    /// 跳转链接的点击行为。
    pub fn link(url: impl Into<String>) -> Self {
        Self::new(action_type::LINK, url)
    }

    /// 回调后台的点击行为，`data` 会原样带回互动事件。
    pub fn callback(data: impl Into<String>) -> Self {
        Self::new(action_type::CALLBACK, data)
    }

    /// 指令按钮的点击行为，点击后往输入框插 `@机器人 data`。
    pub fn command(data: impl Into<String>) -> Self {
        Self::new(action_type::COMMAND, data)
    }

    fn new(kind: u8, data: impl Into<String>) -> Self {
        Self {
            kind,
            data: data.into(),
            permission: None,
            unsupport_tips: None,
            enter: None,
            reply: None,
        }
    }

    /// 仅指定用户可点。
    pub fn only_users(mut self, user_ids: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.permission = Some(Permission {
            kind: 0,
            specify_user_ids: user_ids.into_iter().map(Into::into).collect(),
            specify_role_ids: Vec::new(),
        });
        self
    }

    /// 仅管理员可点。
    pub fn admin_only(mut self) -> Self {
        self.permission = Some(Permission {
            kind: 1,
            specify_user_ids: Vec::new(),
            specify_role_ids: Vec::new(),
        });
        self
    }

    /// 所有人可点（默认）。
    pub fn everyone(mut self) -> Self {
        self.permission = Some(Permission {
            kind: 2,
            specify_user_ids: Vec::new(),
            specify_role_ids: Vec::new(),
        });
        self
    }

    /// 指令按钮：点击后直接发送（仅单聊）。
    pub fn enter(mut self, on: bool) -> Self {
        self.enter = Some(on);
        self
    }

    /// 指令按钮：发送时引用本条消息（仅单聊）。
    pub fn reply(mut self, on: bool) -> Self {
        self.reply = Some(on);
        self
    }
}

/// 按钮可点权限。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Permission {
    /// 0 指定用户 / 1 管理员 / 2 所有人
    #[serde(rename = "type")]
    pub kind: u8,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub specify_user_ids: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub specify_role_ids: Vec<String>,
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
    use serde_json::json;

    #[test]
    fn keyboard_rows_serialize() {
        let keyboard = Keyboard::rows(vec![
            vec![
                Button::callback("b1", "监控列表", "list").style(ButtonStyle::Primary),
                Button::command("b2", "设提醒", "/add "),
            ],
            vec![
                Button::with_action(
                    "b3",
                    "清空",
                    ButtonAction::callback("clear").admin_only(),
                )
                .group("g1"),
            ],
        ]);

        let value = serde_json::to_value(&keyboard).unwrap();
        assert_eq!(
            value,
            json!({
                "content": {
                    "rows": [
                        { "buttons": [
                            {
                                "id": "b1",
                                "render_data": { "label": "监控列表", "style": 4 },
                                "action": { "type": 1, "data": "list" }
                            },
                            {
                                "id": "b2",
                                "render_data": { "label": "设提醒", "style": 0 },
                                "action": { "type": 2, "data": "/add " }
                            }
                        ]},
                        { "buttons": [
                            {
                                "id": "b3",
                                "render_data": { "label": "清空", "style": 0 },
                                "action": { "type": 1, "data": "clear", "permission": { "type": 1 } },
                                "group_id": "g1"
                            }
                        ]}
                    ]
                }
            })
        );
    }

    #[test]
    fn reply_gets_random_seq() {
        let active = OutgoingMessage::text("hi").to_body();
        assert!(active.msg_seq.is_none());

        let reply = OutgoingMessage::text("hi").reply_to("MSG").to_body();
        assert!(reply.msg_seq.is_some());

        let fixed = OutgoingMessage::text("hi").reply_to("MSG").seq(3).to_body();
        assert_eq!(fixed.msg_seq, Some(3));
    }

    #[test]
    fn template_keyboard_serialize() {
        let value = serde_json::to_value(Keyboard::template("1070001")).unwrap();
        assert_eq!(value, json!({ "id": "1070001" }));
    }
}
