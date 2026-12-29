//! `file_info` 缓存。
//!
//! 同一个文件 / 链接重复发送时没必要重新上传。缓存落盘成 JSON：
//!
//! ```json
//! {
//!   "/path/a.jpg": {
//!     "md5": "...",
//!     "file_info": { "file_uuid": "...", "file_info": "CBSF5CGT...", "ttl": 3600 }
//!   }
//! }
//! ```
//!
//! 本地文件复用前重新算 md5 比对，内容变了就重新上传并覆盖条目；链接按 key 直接命中。
//! 键不带会话：同一个文件 / 链接在任何会话里都复用同一份 `file_info`。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::model::media::UploadedFile;

/// 一条缓存记录。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CacheEntry {
    /// 本地文件的 MD5；链接条目为空
    #[serde(default)]
    pub md5: String,
    /// 上传接口的原始返回
    pub file_info: UploadedFile,
}

/// `file_info` 缓存。
#[derive(Debug)]
pub struct FileCache {
    path: PathBuf,
    entries: Mutex<HashMap<String, CacheEntry>>,
}

impl FileCache {
    /// 打开缓存文件（不存在就当作空缓存）。
    pub fn open(path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        let entries = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();

        Ok(Self {
            path,
            entries: Mutex::new(entries),
        })
    }

    /// 取缓存。
    ///
    /// `md5` 为空表示按 key 直接命中（链接）；否则要求 md5 一致才复用。
    pub(crate) fn lookup(&self, key: &str, md5: &str) -> Option<UploadedFile> {
        let entries = self.entries.lock().ok()?;
        let entry = entries.get(key)?;
        if !md5.is_empty() && entry.md5 != md5 {
            return None;
        }
        Some(entry.file_info.clone())
    }

    /// 上传成功后写入缓存并落盘。
    pub(crate) fn store(&self, key: &str, md5: &str, uploaded: &UploadedFile) -> Result<()> {
        let entry = CacheEntry {
            md5: md5.to_string(),
            file_info: uploaded.clone(),
        };
        self.entries
            .lock()
            .map_err(|_| Error::Other("缓存锁已损坏".into()))?
            .insert(key.to_string(), entry);
        self.save()
    }

    /// 写回磁盘。
    fn save(&self) -> Result<()> {
        let entries = self
            .entries
            .lock()
            .map_err(|_| Error::Other("缓存锁已损坏".into()))?;
        let text = serde_json::to_string_pretty(&*entries)?;
        if let Some(parent) = self.path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&self.path, text)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(tag: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("qqbot_cache_{tag}.json"));
        let _ = std::fs::remove_file(&path);
        path
    }

    fn uploaded() -> UploadedFile {
        UploadedFile {
            file_uuid: "uuid".to_string(),
            file_info: "INFO".to_string(),
            ttl: Some(3600),
        }
    }

    #[test]
    fn local_file_hits_only_when_md5_matches() {
        let path = temp_file("md5");
        let cache = FileCache::open(&path).unwrap();

        cache.store("/a.jpg", "abc", &uploaded()).unwrap();
        assert_eq!(cache.lookup("/a.jpg", "abc").unwrap().file_info, "INFO");
        // 内容变了不复用
        assert!(cache.lookup("/a.jpg", "changed").is_none());

        // 落盘后重新打开仍能命中
        let reopened = FileCache::open(&path).unwrap();
        assert_eq!(reopened.lookup("/a.jpg", "abc").unwrap().file_uuid, "uuid");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn url_hits_by_key() {
        let path = temp_file("url");
        let cache = FileCache::open(&path).unwrap();

        cache.store("https://example.com/a.jpg", "", &uploaded()).unwrap();
        assert_eq!(
            cache.lookup("https://example.com/a.jpg", "").unwrap().file_info,
            "INFO"
        );
        assert!(cache.lookup("https://example.com/b.jpg", "").is_none());
        let _ = std::fs::remove_file(&path);
    }
}
