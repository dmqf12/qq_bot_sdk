//! 本地文件摘要：分片上传要提交 md5 / sha1 / md5_10m，缓存复用要校验 md5。

use std::path::Path;

use md5::{Digest, Md5};
use sha1::Sha1;
use tokio::io::{AsyncReadExt, BufReader};

use crate::error::Result;

/// 秒传判断用的前缀长度：文件前 10002432 字节。
const MD5_10M_LIMIT: u64 = 10_002_432;

/// 读文件块大小。
const CHUNK_SIZE: usize = 64 * 1024;

/// 文件摘要。
#[derive(Debug, Clone)]
pub(crate) struct FileDigest {
    /// 整个文件的 MD5（小写 hex）
    pub md5: String,
    /// 整个文件的 SHA1（小写 hex）
    pub sha1: String,
    /// 前 10002432 字节的 MD5（小写 hex）
    pub md5_10m: String,
    /// 文件大小（字节）
    pub size: u64,
}

/// 流式读取文件，一次算出三个摘要。
pub(crate) async fn digest_file(path: &Path) -> Result<FileDigest> {
    let file = tokio::fs::File::open(path).await?;
    let mut reader = BufReader::new(file);

    let mut md5 = Md5::new();
    let mut sha1 = Sha1::new();
    let mut md5_10m = Md5::new();
    let mut size = 0u64;
    let mut buf = vec![0u8; CHUNK_SIZE];

    loop {
        let read = reader.read(&mut buf).await?;
        if read == 0 {
            break;
        }
        let chunk = &buf[..read];
        md5.update(chunk);
        sha1.update(chunk);
        if size < MD5_10M_LIMIT {
            let take = (MD5_10M_LIMIT - size).min(read as u64) as usize;
            md5_10m.update(&chunk[..take]);
        }
        size += read as u64;
    }

    Ok(FileDigest {
        md5: hex::encode(md5.finalize()),
        sha1: hex::encode(sha1.finalize()),
        md5_10m: hex::encode(md5_10m.finalize()),
        size,
    })
}

/// 计算一段字节的 MD5（小写 hex）。
pub(crate) fn md5_bytes(bytes: &[u8]) -> String {
    hex::encode(Md5::digest(bytes))
}
