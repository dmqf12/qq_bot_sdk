//! 指令面板接口（注册指令）。

use reqwest::Method;
use serde_json::json;

use crate::client::BotClient;
use crate::error::Result;
use crate::model::panel::{Panel, PanelPage, PanelRecord, PanelScope};

/// 简单的 percent 编码，用于查询参数。
fn encode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

impl BotClient {
    /// 分页列出一个场景下的指令面板。
    pub async fn list_panels(
        &self,
        scope: PanelScope,
        cursor: Option<&str>,
        limit: Option<u32>,
    ) -> Result<PanelPage> {
        let mut path = format!("/v2/panels?scope={}", scope.as_str());
        if let Some(limit) = limit {
            path.push_str(&format!("&limit={limit}"));
        }
        if let Some(cursor) = cursor {
            path.push_str(&format!("&cursor={}", encode(cursor)));
        }
        let value = self.request(Method::GET, &path, None).await?;
        Ok(serde_json::from_value(value)?)
    }

    /// 创建指令面板，返回 `panel_id`。
    ///
    /// `targets` 为空表示对该场景全部生效；非空表示只对这些用户（c2c）
    /// 或群（group）生效，最多 20 个。一个机器人最多 20 个面板。
    pub async fn create_panel(
        &self,
        scope: PanelScope,
        panel: &Panel,
        targets: Vec<String>,
    ) -> Result<String> {
        let specific = !targets.is_empty();
        let mut body = json!({
            "scope": scope.as_str(),
            "target_type": if specific { "specific" } else { "all" },
            "panel": panel,
        });
        if specific {
            let key = if scope == PanelScope::Group {
                "group_openids"
            } else {
                "user_openids"
            };
            body[key] = json!(targets);
        }
        let value = self.request(Method::POST, "/v2/panels", Some(&body)).await?;
        Ok(value["panel_id"].as_str().unwrap_or_default().to_string())
    }

    /// 查询单个面板。
    pub async fn get_panel(&self, panel_id: &str) -> Result<PanelRecord> {
        let value = self
            .request(Method::GET, &format!("/v2/panels/{panel_id}"), None)
            .await?;
        Ok(serde_json::from_value(value)?)
    }

    /// 覆盖面板内容（items / remark），不影响已关联的用户或群。
    pub async fn update_panel(&self, panel_id: &str, panel: &Panel) -> Result<()> {
        self.request(
            Method::PUT,
            &format!("/v2/panels/{panel_id}"),
            Some(&json!({ "panel": panel })),
        )
        .await?;
        Ok(())
    }

    /// 删除面板。
    pub async fn delete_panel(&self, panel_id: &str) -> Result<()> {
        self.request(Method::DELETE, &format!("/v2/panels/{panel_id}"), None)
            .await?;
        Ok(())
    }

    /// 给 specific 面板追加关联对象（全局面板不支持）。
    pub async fn add_panel_targets(
        &self,
        panel_id: &str,
        scope: PanelScope,
        openids: Vec<String>,
    ) -> Result<()> {
        self.update_panel_targets(panel_id, scope, "add", openids)
            .await
    }

    /// 给 specific 面板移除关联对象。
    pub async fn remove_panel_targets(
        &self,
        panel_id: &str,
        scope: PanelScope,
        openids: Vec<String>,
    ) -> Result<()> {
        self.update_panel_targets(panel_id, scope, "del", openids)
            .await
    }

    async fn update_panel_targets(
        &self,
        panel_id: &str,
        scope: PanelScope,
        op: &str,
        openids: Vec<String>,
    ) -> Result<()> {
        let body = if scope == PanelScope::Group {
            json!({ "op": op, "group_openids": openids })
        } else {
            json!({ "op": op, "user_openids": openids })
        };
        self.request(
            Method::PUT,
            &format!("/v2/panels/{panel_id}/target"),
            Some(&body),
        )
        .await?;
        Ok(())
    }
}
