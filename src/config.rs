//! 机器人凭证与配置文件。
//!
//! 配置文件格式：
//! ```json
//! { "qqbot_appid": "xxx", "qqbot_secret": "xxx" }
//! ```

use std::path::Path;

use serde_json::Value;

use crate::error::{Error, Result};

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

    /// 从配置文件读取 `qqbot_appid` / `qqbot_secret`。
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)?;
        let value: Value = serde_json::from_str(&text)?;

        let app_id = field(&value, "qqbot_appid", path)?;
        let client_secret = field(&value, "qqbot_secret", path)?;

        Ok(Self {
            app_id,
            client_secret,
        })
    }
}

fn field(value: &Value, key: &str, path: &Path) -> Result<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| Error::Auth(format!("{} 缺少 {key}", path.display())))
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
