//! AccessToken：进程内全局缓存 + 过期自动刷新，不写文件。
//!
//! 平台规则：
//! - 失败时 HTTP 状态码仍是 200，必须看响应体里的 `code` 字段；
//! - `expires_in` 可能是字符串也可能是数字，两种都要兼容；
//! - 有效期内重复获取返回同一个 token，过期前 60 秒才会换发新值。

use std::sync::{LazyLock, RwLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::client::Credentials;
use crate::error::{Error, Result};

const TOKEN_URL: &str = "https://bots.qq.com/app/getAppAccessToken";

/// 提前多久刷新 token。
const REFRESH_MARGIN: Duration = Duration::from_secs(60);

struct CachedToken {
    value: String,
    expires_at: Instant,
}

/// 全局 access_token（进程内共享，不落盘）。
static ACCESS_TOKEN: LazyLock<RwLock<Option<CachedToken>>> = LazyLock::new(|| RwLock::new(None));

/// 取一个可用 token，快过期时自动刷新。
pub async fn access_token(creds: &Credentials, http: &reqwest::Client) -> Result<String> {
    if let Some(token) = cached() {
        return Ok(token);
    }
    fetch(creds, http).await
}

/// 丢弃缓存（接口返回 40011027 时调用）。
pub fn invalidate() {
    write(None);
}

/// 向平台申请新 token。
async fn fetch(creds: &Credentials, http: &reqwest::Client) -> Result<String> {
    let body = json!({
        "appId": creds.app_id,
        "clientSecret": creds.client_secret,
    });
    let resp: Value = http.post(TOKEN_URL).json(&body).send().await?.json().await?;

    // 失败时 HTTP 仍是 200，只能看 code 字段
    if let Some(code) = resp
        .get("code")
        .and_then(Value::as_i64)
        .filter(|code| *code != 0)
    {
        let message = resp
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_string();
        return Err(Error::Api { code, message });
    }

    let token = resp
        .get("access_token")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Auth(format!("响应缺少 access_token: {resp}")))?
        .to_string();
    let expires_in = expires_in_secs(&resp);

    write(Some(CachedToken {
        value: token.clone(),
        expires_at: Instant::now() + Duration::from_secs(expires_in),
    }));
    Ok(token)
}

fn cached() -> Option<String> {
    let guard = ACCESS_TOKEN.read().unwrap_or_else(|e| e.into_inner());
    let cached = guard.as_ref()?;
    if Instant::now() + REFRESH_MARGIN < cached.expires_at {
        Some(cached.value.clone())
    } else {
        None
    }
}

fn write(token: Option<CachedToken>) {
    *ACCESS_TOKEN.write().unwrap_or_else(|e| e.into_inner()) = token;
}

/// `expires_in` 兼容字符串与数字，缺省按 7200 秒。
fn expires_in_secs(resp: &Value) -> u64 {
    match resp.get("expires_in") {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(7200),
        Some(Value::String(s)) => s.parse().unwrap_or(7200),
        _ => 7200,
    }
}
