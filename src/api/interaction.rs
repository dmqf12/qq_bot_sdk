//! 互动（按钮回调）接口。

use reqwest::Method;
use serde_json::json;

use crate::client::BotClient;
use crate::error::Result;

/// 互动事件的回应结果码。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InteractionCode {
    /// 成功
    #[default]
    Ok,
    /// 操作失败
    Failed,
    /// 操作频繁
    Busy,
    /// 重复操作
    Duplicate,
    /// 没有权限
    Forbidden,
    /// 仅管理员操作
    AdminOnly,
}

impl InteractionCode {
    /// 接口里的 `code` 取值。
    pub fn code(self) -> u8 {
        match self {
            Self::Ok => 0,
            Self::Failed => 1,
            Self::Busy => 2,
            Self::Duplicate => 3,
            Self::Forbidden => 4,
            Self::AdminOnly => 5,
        }
    }
}

impl BotClient {
    /// 回应互动事件：收到 `INTERACTION_CREATE` 后必须在 3 秒内调用，
    /// 否则用户端一直转圈直到超时；同一个 `interaction_id` 只能回应一次。
    pub async fn respond_interaction(
        &self,
        interaction_id: &str,
        result: InteractionCode,
    ) -> Result<()> {
        let body = json!({ "code": result.code() });
        self.request(
            Method::PUT,
            &format!("/interactions/{interaction_id}"),
            Some(&body),
        )
        .await?;
        Ok(())
    }
}
