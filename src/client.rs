//! API 客户端：统一鉴权、错误解析与重试。

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use reqwest::Method;
use serde_json::Value;

use crate::cache::FileCache;
use crate::error::{Error, Result};
use crate::short_id::ShortId;
use crate::token;

/// 平台 API 基地址。
const API_BASE: &str = "https://api.bot.qq.com";

/// 默认的 `file_info` 缓存文件。
const CACHE_PATH: &str = "file_info.json";

/// 允许重试的错误最多重试几次。
const MAX_RETRIES: u32 = 3;

/// 单次请求超时。
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// 建连超时。
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// 机器人在 QQ 开放平台的凭证。
#[derive(Clone)]
pub struct Credentials {
    pub app_id: String,
    pub client_secret: String,
}

impl Credentials {
    pub fn new(app_id: impl Into<String>, client_secret: impl Into<String>) -> Self {
        Self {
            app_id: app_id.into(),
            client_secret: client_secret.into(),
        }
    }
}

/// 打印时不暴露 secret。
impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("app_id", &self.app_id)
            .field("client_secret", &"***")
            .finish()
    }
}

/// QQ 机器人 API 客户端。
#[derive(Debug, Clone)]
pub struct BotClient {
    http: reqwest::Client,
    creds: Credentials,
    file_cache: Option<Arc<FileCache>>,
    pub(crate) short_id: Option<Arc<ShortId>>,
}

impl BotClient {
    /// 用 appid / secret 创建客户端，自动启用 `file_info.json` 缓存。
    pub fn new(creds: Credentials) -> Self {
        let file_cache = match FileCache::open(CACHE_PATH) {
            Ok(cache) => Some(Arc::new(cache)),
            Err(e) => {
                eprintln!("[qq_bot_sdk] 打开文件缓存失败: {e}");
                None
            }
        };
        let http = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .build()
            .unwrap_or_else(|e| {
                eprintln!("[qq_bot_sdk] 创建 HTTP 客户端失败: {e}");
                reqwest::Client::new()
            });
        Self {
            http,
            creds,
            file_cache,
            short_id: None,
        }
    }

    /// 改用其它缓存路径。
    pub fn with_file_cache(mut self, path: impl Into<PathBuf>) -> Result<Self> {
        self.file_cache = Some(Arc::new(FileCache::open(path)?));
        Ok(self)
    }

    /// 启用短 id：打开短码目录，已有映射读进内存。
    pub fn with_short_id(mut self, dir: impl Into<PathBuf>) -> Result<Self> {
        self.short_id = Some(Arc::new(ShortId::open(dir)?));
        Ok(self)
    }

    /// 发起请求，自动附带 `Authorization: QQBot <token>` 并按平台规则重试。
    ///
    /// 只重试两类错误：`50000000..60000000`（服务端错误）与 `40011027`（token 失效）。
    pub async fn request(&self, method: Method, path: &str, body: Option<&Value>) -> Result<Value> {
        let mut attempt = 0;
        loop {
            match self.request_once(method.clone(), path, body).await {
                Ok(value) => return Ok(value),
                Err(err) if err.is_retryable() && attempt < MAX_RETRIES => {
                    if err.api_code() == Some(40011027) {
                        token::invalidate();
                    }
                    tokio::time::sleep(retry_delay(attempt)).await;
                    attempt += 1;
                }
                Err(err) => return Err(err),
            }
        }
    }

    /// 取一个可用的 access_token。
    pub(crate) async fn access_token(&self) -> Result<String> {
        token::access_token(&self.creds, &self.http).await
    }

    pub(crate) fn http(&self) -> &reqwest::Client {
        &self.http
    }

    pub(crate) fn file_cache(&self) -> Option<&FileCache> {
        self.file_cache.as_deref()
    }

    async fn request_once(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value> {
        let token = self.access_token().await?;
        let url = format!("{API_BASE}{path}");

        let mut req = self
            .http
            .request(method, &url)
            .header("Authorization", format!("QQBot {token}"));
        if let Some(body) = body {
            req = req.json(body);
        }

        let resp = req.send().await?;
        let status = resp.status();
        let text = resp.text().await?;

        // 204 等成功响应可能没有 body
        let value: Value = if text.trim().is_empty() {
            Value::Null
        } else {
            serde_json::from_str(&text)
                .map_err(|_| Error::Other(format!("非 JSON 响应 (HTTP {status}): {text}")))?
        };

        if let Some(err) = api_error(&value) {
            return Err(err);
        }
        if !status.is_success() {
            return Err(Error::Api {
                code: status.as_u16() as i64,
                message: text,
            });
        }
        Ok(value)
    }
}

/// 从响应体里提取业务错误：优先 `code`（业务码，如 850027），再退回 `err_code`；0 表示成功。
fn api_error(value: &Value) -> Option<Error> {
    let code = ["code", "err_code"]
        .iter()
        .find_map(|key| value.get(*key).and_then(Value::as_i64).filter(|code| *code != 0))?;
    let message = value
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_string();
    Some(Error::Api { code, message })
}

/// 指数退避：1s、2s、4s，附随机抖动。
fn retry_delay(attempt: u32) -> Duration {
    let base_ms = 1000u64 << attempt.min(3);
    let jitter_ms = fastrand::u64(0..300);
    Duration::from_millis(base_ms + jitter_ms)
}
