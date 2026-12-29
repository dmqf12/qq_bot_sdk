//! 富媒体数据模型与分片上传相关结构。

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// 富媒体类型（`file_type`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FileType {
    /// 图片（png/jpg）
    Image = 1,
    /// 视频（mp4）
    Video = 2,
    /// 语音（silk，群聊还支持 mp3/wav）
    Voice = 3,
    /// 普通文件
    File = 4,
}

impl FileType {
    pub fn as_u8(self) -> u8 {
        self as u8
    }
}

/// 上传接口的返回，原样存进缓存。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadedFile {
    #[serde(default)]
    pub file_uuid: String,
    /// 透传给消息体的 `media.file_info`
    #[serde(default)]
    pub file_info: String,
    /// 有效期（秒），0 表示长期
    #[serde(default)]
    pub ttl: Option<u64>,
}

/// `upload_prepare` 的响应：上传任务信息。
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct UploadPrepare {
    pub upload_id: String,
    /// 服务端下发的分块大小（字节），不要硬编码
    #[serde(default, deserialize_with = "de_opt_u64")]
    pub block_size: Option<u64>,
    #[serde(default)]
    pub parts: Vec<UploadPart>,
    #[serde(default)]
    pub upload_config: Option<UploadConfig>,
}

impl UploadPrepare {
    /// 并发数（默认 1），不超过服务端下发的值。
    pub fn concurrency(&self) -> usize {
        self.upload_config
            .as_ref()
            .map(|config| config.concurrency)
            .unwrap_or(1)
            .max(1)
    }

    /// 分片失败后的重试间隔。
    pub fn retry_delay(&self) -> std::time::Duration {
        let secs = self
            .upload_config
            .as_ref()
            .map(|config| config.retry_delay)
            .unwrap_or(1)
            .max(1);
        std::time::Duration::from_secs(secs)
    }
}

/// 单个分片。
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct UploadPart {
    /// 分片序号，从 0 起
    pub index: u32,
    /// 预签名上传地址
    pub presigned_url: String,
    /// 该分片大小（字节）
    #[serde(default, deserialize_with = "de_opt_u64")]
    pub block_size: Option<u64>,
}

/// 分片上传配置。
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct UploadConfig {
    /// 并发数
    #[serde(default = "default_concurrency")]
    pub concurrency: usize,
    /// 重试间隔（秒）
    #[serde(default = "default_retry_delay")]
    pub retry_delay: u64,
}

fn default_concurrency() -> usize {
    1
}

fn default_retry_delay() -> u64 {
    1
}

/// 平台这两种字段既可能下发数字也可能下发字符串，统一按 u64 解析。
fn de_opt_u64<'de, D>(deserializer: D) -> Result<Option<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    match Option::<Value>::deserialize(deserializer)? {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => number
            .as_u64()
            .map(Some)
            .ok_or_else(|| serde::de::Error::custom("期望非负整数")),
        Some(Value::String(text)) => text
            .parse::<u64>()
            .map(Some)
            .map_err(|_| serde::de::Error::custom(format!("无法解析为整数: {text}"))),
        Some(other) => Err(serde::de::Error::custom(format!("期望数字或字符串: {other}"))),
    }
}
