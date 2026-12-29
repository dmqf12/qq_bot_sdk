//! 统一错误类型。

use thiserror::Error;

/// SDK 的全部错误。
#[derive(Debug, Error)]
pub enum Error {
    #[error("HTTP 请求失败: {0}")]
    Http(#[from] reqwest::Error),

    #[error("WebSocket 错误: {0}")]
    Ws(#[from] tokio_tungstenite::tungstenite::Error),

    #[error("JSON 解析失败: {0}")]
    Json(#[from] serde_json::Error),

    #[error("IO 错误: {0}")]
    Io(#[from] std::io::Error),

    /// 平台返回的业务错误（`code` / `err_code`），展示时只给 `message`。
    #[error("{message}")]
    Api { code: i64, message: String },

    /// 凭证 / 鉴权信息缺失或无效。
    #[error("鉴权失败: {0}")]
    Auth(String),

    /// 其它错误。
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    /// 平台文档明确允许重试的错误：
    /// - `50000000..60000000`：服务端内部错误
    /// - `40011027`：access_token 失效
    ///
    /// 其它错误一律不重试（文档规定无限重试会被平台处罚）。
    pub fn is_retryable(&self) -> bool {
        match self {
            Error::Api { code, .. } => *code == 40011027 || (50_000_000..60_000_000).contains(code),
            _ => false,
        }
    }

    pub fn api_code(&self) -> Option<i64> {
        match self {
            Error::Api { code, .. } => Some(*code),
            _ => None,
        }
    }
}
