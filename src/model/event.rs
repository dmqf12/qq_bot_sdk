//! 事件数据模型。

use serde::Deserialize;
use serde_json::Value;

/// 平台推送的原始事件。
#[derive(Debug, Clone, Default, Deserialize)]
pub struct RawEvent {
    /// 事件 id
    #[serde(default)]
    pub id: Option<String>,
    /// 事件类型，如 `GROUP_AT_MESSAGE_CREATE`
    #[serde(default)]
    pub t: String,
    /// 事件体
    #[serde(default)]
    pub d: Value,
    /// 消息序号（仅网关推送）
    #[serde(default)]
    pub s: Option<i64>,
}

/// 事件类型。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EventKind {
    /// 文本消息
    Text,
    /// 文件（富媒体）消息，暂不实现
    File,
    /// 加群请求
    GroupJoinRequest,
    /// 其它事件（保留平台原始事件名）
    Other(String),
}

impl std::fmt::Display for EventKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EventKind::Text => f.write_str("text"),
            EventKind::File => f.write_str("file"),
            EventKind::GroupJoinRequest => f.write_str("group_join_request"),
            EventKind::Other(kind) => f.write_str(kind),
        }
    }
}

/// 统一的事件结构。
#[derive(Debug, Clone)]
pub struct Event {
    /// 会话：`groups/{group_openid}` 或 `users/{user_openid}`
    pub chat_id: String,
    /// 发送者 openid
    pub user_id: String,
    /// 消息 id（被动回复 / 撤回用）
    pub msg_id: String,
    /// 事件 id
    pub event_id: String,
    /// 事件类型
    pub kind: EventKind,
    /// 文本内容
    pub content: String,
    /// 消息附件
    pub attachments: Vec<Attachment>,
}

impl Event {
    /// 事件类型。
    pub fn kind(&self) -> &EventKind {
        &self.kind
    }

    /// 从原始事件构造。
    pub fn from_raw(raw: RawEvent) -> Self {
        let data = &raw.d;
        let text = |key: &str| {
            data.get(key)
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        };
        let attachments = data
            .get("attachments")
            .cloned()
            .and_then(|value| serde_json::from_value::<Vec<Attachment>>(value).ok())
            .unwrap_or_default();

        let (chat_id, user_id) = match raw.t.as_str() {
            "GROUP_AT_MESSAGE_CREATE" | "GROUP_MESSAGE_CREATE" => (
                format!("groups/{}", text("group_openid")),
                author_openid(data, "member_openid"),
            ),
            "C2C_MESSAGE_CREATE" => {
                let user = author_openid(data, "user_openid");
                (format!("users/{user}"), user)
            }
            "GROUP_JOIN_REQUEST" => (
                format!("groups/{}", text("group_openid")),
                text("member_openid"),
            ),
            _ => (String::new(), String::new()),
        };

        let kind = match raw.t.as_str() {
            "GROUP_AT_MESSAGE_CREATE" | "GROUP_MESSAGE_CREATE" | "C2C_MESSAGE_CREATE" => {
                if attachments.is_empty() {
                    EventKind::Text
                } else {
                    EventKind::File
                }
            }
            "GROUP_JOIN_REQUEST" => EventKind::GroupJoinRequest,
            other => EventKind::Other(other.to_string()),
        };

        Self {
            chat_id,
            user_id,
            msg_id: text("id"),
            event_id: raw.id.unwrap_or_default(),
            kind,
            content: text("content"),
            attachments,
        }
    }
}

/// 取 `author` 下的 openid 字段，缺了退回 `author.id`。
fn author_openid(data: &Value, key: &str) -> String {
    data.get("author")
        .and_then(|author| author.get(key).or_else(|| author.get("id")))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

/// 消息附件。
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Attachment {
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub filename: Option<String>,
    /// voice / image/jpeg / video/mp4 / file ...
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default)]
    pub height: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn raw(t: &str, d: Value) -> RawEvent {
        RawEvent {
            id: Some("EVENT_ID".to_string()),
            t: t.to_string(),
            d,
            s: None,
        }
    }

    #[test]
    fn group_at_message() {
        let event = Event::from_raw(raw(
            "GROUP_AT_MESSAGE_CREATE",
            json!({
                "id": "MSG_ID",
                "content": "hi",
                "group_openid": "GROUP_OPENID",
                "author": { "member_openid": "MEMBER_OPENID" },
                "attachments": [{
                    "url": "https://example.com/a.jpg",
                    "filename": "a.jpg",
                    "content_type": "image/jpeg",
                    "size": 12
                }]
            }),
        ));

        assert_eq!(event.chat_id, "groups/GROUP_OPENID");
        assert_eq!(event.user_id, "MEMBER_OPENID");
        assert_eq!(event.msg_id, "MSG_ID");
        assert_eq!(event.event_id, "EVENT_ID");
        assert_eq!(event.content, "hi");
        assert_eq!(event.kind, EventKind::File);
        assert_eq!(event.attachments.len(), 1);
        assert_eq!(event.attachments[0].content_type.as_deref(), Some("image/jpeg"));
    }

    #[test]
    fn c2c_message() {
        let event = Event::from_raw(raw(
            "C2C_MESSAGE_CREATE",
            json!({
                "id": "MSG_ID",
                "content": "ping",
                "author": { "user_openid": "USER_OPENID" }
            }),
        ));

        assert_eq!(event.chat_id, "users/USER_OPENID");
        assert_eq!(event.user_id, "USER_OPENID");
        assert_eq!(event.kind, EventKind::Text);
        assert_eq!(event.content, "ping");
    }

    #[test]
    fn group_join_request() {
        let event = Event::from_raw(raw(
            "GROUP_JOIN_REQUEST",
            json!({ "group_openid": "GROUP_OPENID", "member_openid": "MEMBER_OPENID" }),
        ));

        assert_eq!(event.chat_id, "groups/GROUP_OPENID");
        assert_eq!(event.user_id, "MEMBER_OPENID");
        assert_eq!(event.kind, EventKind::GroupJoinRequest);
    }

    #[test]
    fn unknown_event_keeps_name() {
        let event = Event::from_raw(raw("SOMETHING_NEW", json!({})));
        assert_eq!(event.kind, EventKind::Other("SOMETHING_NEW".to_string()));
        assert!(event.chat_id.is_empty());
    }
}
