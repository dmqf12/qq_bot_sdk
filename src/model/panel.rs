//! 指令面板：把指令和链接注册到机器人单聊 / 群聊的面板里。

use serde::{Deserialize, Serialize};

/// 生效场景。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PanelScope {
    C2c,
    Group,
    Channel,
    Dm,
}

impl PanelScope {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::C2c => "c2c",
            Self::Group => "group",
            Self::Channel => "channel",
            Self::Dm => "dm",
        }
    }

    /// specific 只支持 c2c / group。
    pub fn supports_specific(self) -> bool {
        matches!(self, Self::C2c | Self::Group)
    }
}

/// 面板元素类型。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PanelItemType {
    /// 指令：点了把 `name` 填进聊天输入框
    Command,
    /// 链接：点了浏览器打开 `link`
    Link,
}

/// 面板里的一个指令或链接。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PanelItem {
    /// 名称，最多 14 字符
    pub name: String,
    /// 描述，最多 30 字符
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desc: Option<String>,
    #[serde(rename = "type")]
    pub kind: PanelItemType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub only_admin: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

impl PanelItem {
    /// 指令项，`name` 就是点击后填进输入框的内容。
    pub fn command(name: impl Into<String>, desc: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            desc: Some(desc.into()),
            kind: PanelItemType::Command,
            only_admin: None,
            link: None,
        }
    }

    /// 链接项。
    pub fn link(
        name: impl Into<String>,
        desc: impl Into<String>,
        url: impl Into<String>,
    ) -> Self {
        Self {
            name: name.into(),
            desc: Some(desc.into()),
            kind: PanelItemType::Link,
            only_admin: None,
            link: Some(url.into()),
        }
    }

    /// 仅群 / 频道管理员可点。
    pub fn admin_only(mut self) -> Self {
        self.only_admin = Some(true);
        self
    }
}

/// 面板配置，最多 20 个元素。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Panel {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<PanelItem>,
    /// 开发者备注，不对用户展示
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remark: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
}

impl Panel {
    pub fn new(items: Vec<PanelItem>) -> Self {
        Self {
            items,
            remark: None,
            version: None,
        }
    }

    pub fn remark(mut self, remark: impl Into<String>) -> Self {
        self.remark = Some(remark.into());
        self
    }
}

/// 平台返回的面板记录。
#[derive(Debug, Clone, Deserialize)]
pub struct PanelRecord {
    #[serde(default)]
    pub panel_id: String,
    /// c2c / group / channel / dm
    #[serde(default)]
    pub scope: String,
    /// all / specific
    #[serde(default)]
    pub target_type: String,
    #[serde(default)]
    pub panel: Option<Panel>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub version: Option<u32>,
    #[serde(default)]
    pub user_openids: Vec<String>,
    #[serde(default)]
    pub group_openids: Vec<String>,
}

/// 面板列表的一页。
#[derive(Debug, Clone, Deserialize)]
pub struct PanelPage {
    #[serde(default)]
    pub records: Vec<PanelRecord>,
    #[serde(default)]
    pub next_cursor: String,
    #[serde(default)]
    pub is_end: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_items_serialize() {
        let panel = Panel::new(vec![
            PanelItem::command("/add", "加提醒"),
            PanelItem::link("文档", "看说明", "https://example.com"),
            PanelItem::command("/clear", "清空").admin_only(),
        ])
        .remark("内部备注");
        let value = serde_json::to_value(&panel).unwrap();
        assert_eq!(value["remark"], "内部备注");
        assert_eq!(value["items"][0]["type"], "command");
        assert_eq!(value["items"][0]["name"], "/add");
        assert!(value["items"][0].get("link").is_none());
        assert_eq!(value["items"][1]["type"], "link");
        assert_eq!(value["items"][1]["link"], "https://example.com");
        assert_eq!(value["items"][2]["only_admin"], true);
    }

    #[test]
    fn scope_and_record_parse() {
        assert_eq!(PanelScope::C2c.as_str(), "c2c");
        assert!(PanelScope::C2c.supports_specific());
        assert!(!PanelScope::Channel.supports_specific());

        let page: PanelPage = serde_json::from_str(
            r#"{"records":[{"panel_id":"p1","scope":"group","target_type":"all",
                "panel":{"items":[{"name":"/add","type":"command"}]},"version":3,
                "created_at":"t1","updated_at":"t2"}],"next_cursor":"","is_end":true}"#,
        )
        .unwrap();
        assert!(page.is_end);
        assert_eq!(page.records[0].panel_id, "p1");
        assert_eq!(page.records[0].version, Some(3));
        assert!(page.records[0].user_openids.is_empty());
    }
}
