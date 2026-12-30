//! 富媒体上传：本地文件走分片上传并缓存 `file_info`，链接交给平台转存。

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use reqwest::Method;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncSeekExt, SeekFrom};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;

use crate::client::BotClient;
use crate::digest::{FileDigest, digest_file, md5_bytes};
use crate::error::{Error, Result};
use crate::model::media::{FileType, UploadPart, UploadPrepare, UploadedFile};
use crate::model::message::Target;

/// 单个分片最多尝试次数。
const PART_ATTEMPTS: u32 = 3;

impl BotClient {
    /// 上传文件（本地路径或 http(s) 链接），返回可直接写进消息体的 `file_info`。
    ///
    /// 命中缓存就直接复用，不再重复上传。
    pub async fn upload_file(
        &self,
        target: &Target,
        source: impl AsRef<str>,
        file_type: FileType,
    ) -> Result<String> {
        let source = source.as_ref();
        let target = &self.resolve_target(target)?;
        let uploaded = if is_url(source) {
            self.upload_url(target, source, file_type).await?
        } else {
            self.upload_local(target, Path::new(source), file_type)
                .await?
        };
        Ok(uploaded.file_info)
    }

    /// 用链接上传（平台按 url 下载转存）。
    async fn upload_url(
        &self,
        target: &Target,
        url: &str,
        file_type: FileType,
    ) -> Result<UploadedFile> {
        // 链接没法算哈希，按 url 直接命中缓存
        if let Some(cache) = self.file_cache()
            && let Some(uploaded) = cache.lookup(url, "")
        {
            return Ok(uploaded);
        }

        let body = json!({
            "file_type": file_type.as_u8(),
            "url": url,
            "srv_send_msg": false,
        });
        let value = self
            .request(Method::POST, &target.files_path(), Some(&body))
            .await?;
        let uploaded: UploadedFile = serde_json::from_value(value)?;

        if let Some(cache) = self.file_cache() {
            cache.store(url, "", &uploaded)?;
        }
        Ok(uploaded)
    }

    /// 上传本地文件（带缓存复用）。
    async fn upload_local(
        &self,
        target: &Target,
        path: &Path,
        file_type: FileType,
    ) -> Result<UploadedFile> {
        let digest = digest_file(path).await?;
        let key = path.to_string_lossy();

        // 文件内容没变才复用
        if let Some(cache) = self.file_cache()
            && let Some(uploaded) = cache.lookup(&key, &digest.md5)
        {
            return Ok(uploaded);
        }

        let uploaded = self.chunked_upload(target, path, file_type, &digest).await?;

        if let Some(cache) = self.file_cache() {
            cache.store(&key, &digest.md5, &uploaded)?;
        }
        Ok(uploaded)
    }

    /// 完整走一次分片上传：prepare → 上传分片 → 合并。
    async fn chunked_upload(
        &self,
        target: &Target,
        path: &Path,
        file_type: FileType,
        digest: &FileDigest,
    ) -> Result<UploadedFile> {
        let file_name = file_name_of(path);
        let prepare = self
            .upload_prepare(target, file_type, &file_name, digest)
            .await?;
        if prepare.parts.is_empty() {
            return Err(Error::Other("upload_prepare 未返回任何分片".into()));
        }

        self.upload_parts(target, &prepare, path).await?;

        let body = json!({
            "file_type": file_type.as_u8(),
            "upload_id": prepare.upload_id,
            "file_name": file_name,
            "srv_send_msg": false,
        });
        let value = self
            .request(Method::POST, &target.files_path(), Some(&body))
            .await?;
        Ok(serde_json::from_value(value)?)
    }

    /// 第 1 步：申请上传任务。
    async fn upload_prepare(
        &self,
        target: &Target,
        file_type: FileType,
        file_name: &str,
        digest: &FileDigest,
    ) -> Result<UploadPrepare> {
        let body = json!({
            "file_type": file_type.as_u8(),
            // 平台规定 file_size 传字符串
            "file_size": digest.size.to_string(),
            "file_name": file_name,
            "md5": digest.md5,
            "sha1": digest.sha1,
            "md5_10m": digest.md5_10m,
        });
        let value = self
            .request(Method::POST, &target.upload_prepare_path(), Some(&body))
            .await?;
        Ok(serde_json::from_value(value)?)
    }

    /// 第 2 步：并发上传所有分片，每片「PUT 预签名地址 + upload_part_finish」。
    async fn upload_parts(
        &self,
        target: &Target,
        prepare: &UploadPrepare,
        file_path: &Path,
    ) -> Result<()> {
        let semaphore = Arc::new(Semaphore::new(prepare.concurrency()));
        let retry_delay = prepare.retry_delay();
        let mut tasks: JoinSet<Result<()>> = JoinSet::new();

        for job in split_parts(prepare) {
            let client = self.clone();
            let target = target.clone();
            let upload_id = prepare.upload_id.clone();
            let file_path = file_path.to_path_buf();
            let permits = Arc::clone(&semaphore);

            tasks.spawn(async move {
                let _permit = permits
                    .acquire_owned()
                    .await
                    .map_err(|_| Error::Other("分片并发控制已关闭".into()))?;
                client
                    .upload_part_with_retry(&target, &upload_id, &file_path, &job, retry_delay)
                    .await
            });
        }

        while let Some(outcome) = tasks.join_next().await {
            outcome.map_err(|e| Error::Other(format!("分片任务异常: {e}")))??;
        }
        Ok(())
    }

    /// 上传单个分片：读片段 → PUT 预签名地址 → 上报成功。
    async fn upload_part_with_retry(
        &self,
        target: &Target,
        upload_id: &str,
        file_path: &Path,
        job: &PartJob,
        retry_delay: Duration,
    ) -> Result<()> {
        let bytes = read_range(file_path, job.offset, job.len).await?;
        let md5 = md5_bytes(&bytes);

        let mut attempt = 1;
        loop {
            match self
                .try_upload_part(target, upload_id, job, &md5, &bytes)
                .await
            {
                Ok(()) => return Ok(()),
                Err(err) if is_part_retryable(&err) && attempt < PART_ATTEMPTS => {
                    attempt += 1;
                    tokio::time::sleep(retry_delay).await;
                }
                Err(err) => return Err(err),
            }
        }
    }

    /// 一次分片尝试：PUT 到预签名地址，再用 upload_part_finish 上报。
    async fn try_upload_part(
        &self,
        target: &Target,
        upload_id: &str,
        job: &PartJob,
        md5: &str,
        bytes: &[u8],
    ) -> Result<()> {
        let resp = self
            .http()
            .put(&job.part.presigned_url)
            .body(bytes.to_vec())
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            let text = resp.text().await.unwrap_or_default();
            return Err(Error::Api {
                code: i64::from(status.as_u16()),
                message: format!("分片 {} 上传失败: {text}", job.part.index),
            });
        }

        let body = json!({
            "upload_id": upload_id,
            "part_index": job.part.index,
            // 平台规定 block_size 传字符串
            "block_size": job.len.to_string(),
            "md5": md5,
        });
        self.request(Method::POST, &target.upload_part_finish_path(), Some(&body))
            .await?;
        Ok(())
    }
}

/// 一个待上传的分片：文件区间 + 平台下发的分片信息。
struct PartJob {
    offset: u64,
    len: u64,
    part: UploadPart,
}

/// 按 index 顺序把分片换算成文件区间。
fn split_parts(prepare: &UploadPrepare) -> Vec<PartJob> {
    let mut parts = prepare.parts.clone();
    parts.sort_by_key(|part| part.index);

    let default_block = prepare.block_size.unwrap_or(0);
    let mut jobs = Vec::with_capacity(parts.len());
    let mut offset = 0u64;
    for part in parts {
        let len = part.block_size.unwrap_or(default_block);
        jobs.push(PartJob {
            offset,
            len,
            part,
        });
        offset += len;
    }
    jobs
}

/// 读文件的 [offset, offset + len) 区间。
async fn read_range(path: &Path, offset: u64, len: u64) -> Result<Vec<u8>> {
    let mut file = tokio::fs::File::open(path).await?;
    file.seek(SeekFrom::Start(offset)).await?;
    let mut buf = vec![0u8; len as usize];
    file.read_exact(&mut buf).await?;
    Ok(buf)
}

/// 文件名（带扩展名）。
fn file_name_of(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "file".to_string())
}

/// 是否为 http(s) 链接。
fn is_url(source: &str) -> bool {
    source.starts_with("http://") || source.starts_with("https://")
}

/// 分片层面允许重试的错误：网络错误 + 平台明确写「请重试」的几个码。
fn is_part_retryable(err: &Error) -> bool {
    if err.is_retryable() {
        return true;
    }
    match err {
        Error::Api { code, .. } => {
            matches!(code, 40093001 | 850026 | 850027 | 429) || (500..600).contains(code)
        }
        Error::Http(_) => true,
        _ => false,
    }
}
