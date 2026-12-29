//! 短 id：把长 openid / msg_id / event_id 压成定长短码，映射存在 `qqid/` 下。
//!
//! - `chat_id` / `user_id`：`sha1` 末 8 位 + 前缀 → `g1a2b3c4` / `u1a2b3c4`（撞了就加长一位）
//! - `msg_id` / `event_id`：`sha1` 末 10 位，各保留最近 1000 条
//!
//! 哈希不可逆，所以要落盘 `短码 → 真实 id` 的反向映射，发送 / 撤回时才能还原。
//! 写盘攒批：攒满 50 条或距上次写超过 1 秒才写一次，进程退出时会刷一次。

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde::de::DeserializeOwned;
use sha1::{Digest, Sha1};

use crate::client::BotClient;
use crate::error::{Error, Result};
use crate::model::event::Event;
use crate::model::message::{OutgoingMessage, ReplyTo, Target};

/// 短码目录（默认）。
pub const SHORT_ID_DIR: &str = "qqid";

const SHORT_FILE: &str = "short_id.json";
const MSG_FILE: &str = "msg_id.json";
const EVENT_FILE: &str = "event_id.json";

/// `chat_id` / `user_id` 短码长度（冲突时加长）。
const CHAT_LEN: usize = 8;
/// `msg_id` / `event_id` 短码长度。
const RECENT_LEN: usize = 10;
/// `msg_id` / `event_id` 各保留最近多少条。
const RECENT_CAP: usize = 1000;
/// 攒满多少条写一次盘。
const FLUSH_EVERY: usize = 50;
/// 距上次写盘多久写一次。
const FLUSH_INTERVAL: Duration = Duration::from_secs(1);

/// 最近 id 列表（旧的在前，超过上限就丢最旧的）。
#[derive(Debug, Default)]
struct Recent {
    pairs: VecDeque<(String, String)>,
    index: HashMap<String, String>,
}

impl Recent {
    fn insert(&mut self, short: String, real: String) -> bool {
        if self.index.get(&short) == Some(&real) {
            return false;
        }
        self.index.insert(short.clone(), real.clone());
        self.pairs.push_back((short, real));
        while self.pairs.len() > RECENT_CAP {
            if let Some((old_short, old_real)) = self.pairs.pop_front()
                && self.index.get(&old_short) == Some(&old_real)
            {
                self.index.remove(&old_short);
            }
        }
        true
    }

    fn get(&self, short: &str) -> Option<&String> {
        self.index.get(short)
    }
}

/// 短 id 映射表。
#[derive(Debug)]
pub struct ShortId {
    dir: PathBuf,
    /// `chat_id` / `user_id`：短码 → 真实 openid
    chat: Mutex<HashMap<String, String>>,
    msg: Mutex<Recent>,
    event: Mutex<Recent>,
    pending: AtomicUsize,
    last_flush: Mutex<Instant>,
    /// 串行化写盘，避免两个线程同时写同一个临时文件
    flush_lock: Mutex<()>,
}

impl ShortId {
    /// 打开短 id 目录（不存在就新建），把已有映射读进内存。
    pub fn open(dir: impl Into<PathBuf>) -> Result<Self> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir)?;

        let chat: HashMap<String, String> = read_json(&dir.join(SHORT_FILE))?;
        let msg = read_recent(&dir.join(MSG_FILE))?;
        let event = read_recent(&dir.join(EVENT_FILE))?;

        Ok(Self {
            dir,
            chat: Mutex::new(chat),
            msg: Mutex::new(msg),
            event: Mutex::new(event),
            pending: AtomicUsize::new(0),
            last_flush: Mutex::new(Instant::now()),
            flush_lock: Mutex::new(()),
        })
    }

    /// `chat_id` → 短码：`groups/xxx` 变 `gxxxxxxx`，`users/xxx` 变 `uxxxxxxx`。
    pub fn chat(&self, chat_id: &str) -> Option<String> {
        let (prefix, real) = match chat_id.split_once('/') {
            Some(("groups", id)) => ('g', id),
            Some(("users", id)) => ('u', id),
            _ => return None,
        };
        Some(self.chat_code(prefix, real))
    }

    /// `user_id` → 短码：`u` + 8 位。
    pub fn user(&self, openid: &str) -> String {
        self.chat_code('u', openid)
    }

    /// `msg_id` → 短码：10 位。
    pub fn msg(&self, real: &str) -> String {
        let short = tail(&sha1_hex(real), RECENT_LEN);
        let changed = lock(&self.msg).insert(short.clone(), real.to_string());
        if changed {
            self.mark_dirty();
        }
        short
    }

    /// `event_id` → 短码：10 位。
    pub fn event(&self, real: &str) -> String {
        let short = tail(&sha1_hex(real), RECENT_LEN);
        let changed = lock(&self.event).insert(short.clone(), real.to_string());
        if changed {
            self.mark_dirty();
        }
        short
    }

    /// 短 `chat_id`（`gxxxxxxx` / `uxxxxxxx`）还原成真实 openid。
    pub fn decode_chat(&self, short: &str) -> Result<String> {
        lock(&self.chat)
            .get(short)
            .cloned()
            .ok_or_else(|| Error::Other(format!("短 id 未登记: {short}")))
    }

    /// 短 `msg_id` 还原成真实 msg_id。
    pub fn decode_msg(&self, short: &str) -> Result<String> {
        lock(&self.msg)
            .get(short)
            .cloned()
            .ok_or_else(|| Error::Other(format!("短 id 未登记: {short}")))
    }

    /// 短 `event_id` 还原成真实 event_id。
    pub fn decode_event(&self, short: &str) -> Result<String> {
        lock(&self.event)
            .get(short)
            .cloned()
            .ok_or_else(|| Error::Other(format!("短 id 未登记: {short}")))
    }

    /// 短码查回原始 id：`g/u` 开头的查 chat_id / user_id，10 位 hex 的先查 msg_id 再查 event_id。
    pub fn original(&self, short: &str) -> Result<String> {
        if let Some(code) = short.strip_prefix(['g', 'u'])
            && is_short_code(code)
        {
            return self.decode_chat(short);
        }
        if is_short_code(short) {
            return self
                .decode_msg(short)
                .or_else(|_| self.decode_event(short))
                .map_err(|_| Error::Other(format!("短 id 未登记: {short}")));
        }
        Err(Error::Other(format!("不是短 id: {short}")))
    }

    /// 立即把所有映射写盘。
    pub fn flush(&self) -> Result<()> {
        let _guard = lock(&self.flush_lock);
        write_json(&self.dir.join(SHORT_FILE), &*lock(&self.chat))?;
        write_json(&self.dir.join(MSG_FILE), &lock(&self.msg).pairs)?;
        write_json(&self.dir.join(EVENT_FILE), &lock(&self.event).pairs)?;
        self.pending.store(0, Ordering::Relaxed);
        *lock(&self.last_flush) = Instant::now();
        Ok(())
    }

    /// 发送目标里的 openid：短码就查表还原，否则当真实 id 直接用。
    fn resolve_chat(&self, prefix: char, id: &str) -> Result<String> {
        if is_short_code(id) {
            self.decode_chat(&format!("{prefix}{id}"))
        } else {
            Ok(id.to_string())
        }
    }

    /// `chat_id` / `user_id` 的短码：前缀 + sha1 末 8 位，撞了加长一位。
    fn chat_code(&self, prefix: char, real: &str) -> String {
        let digest = sha1_hex(real);
        let mut map = lock(&self.chat);

        for len in CHAT_LEN..=digest.len() {
            let short = format!("{prefix}{}", &digest[digest.len() - len..]);
            match map.get(&short) {
                // 撞码：换更长的
                Some(existing) if existing != real => continue,
                // 已登记
                Some(_) => return short,
                None => {
                    map.insert(short.clone(), real.to_string());
                    drop(map);
                    self.mark_dirty();
                    return short;
                }
            }
        }
        // sha1 全用上还撞，理论上不会发生
        format!("{prefix}{digest}")
    }

    /// 变更计数：攒够条数或过了间隔就写盘。
    fn mark_dirty(&self) {
        let pending = self.pending.fetch_add(1, Ordering::Relaxed) + 1;
        let due = pending >= FLUSH_EVERY || lock(&self.last_flush).elapsed() >= FLUSH_INTERVAL;
        if due && let Err(e) = self.flush() {
            eprintln!("[qq_bot_sdk] 写短 id 映射失败: {e}");
        }
    }
}

impl Drop for ShortId {
    fn drop(&mut self) {
        if self.pending.load(Ordering::Relaxed) > 0
            && let Err(e) = self.flush()
        {
            eprintln!("[qq_bot_sdk] 写短 id 映射失败: {e}");
        }
    }
}

impl BotClient {
    /// 短 id 映射表，未开启时为 `None`。
    pub(crate) fn short_id(&self) -> Option<&ShortId> {
        self.short_id.as_deref()
    }

    /// 事件里的 id 换成短码（未开启短 id 时原样不动）。
    pub(crate) fn shorten_event(&self, event: &mut Event) {
        let Some(short) = self.short_id() else {
            return;
        };
        if let Some(chat_id) = short.chat(&event.chat_id) {
            event.chat_id = chat_id;
        }
        if !event.user_id.is_empty() {
            event.user_id = short.user(&event.user_id);
        }
        if !event.msg_id.is_empty() {
            event.msg_id = short.msg(&event.msg_id);
        }
        if !event.event_id.is_empty() {
            event.event_id = short.event(&event.event_id);
        }
    }

    /// 发送目标里的短 id 还原成真实 openid。
    pub(crate) fn resolve_target(&self, target: &Target) -> Result<Target> {
        let Some(short) = self.short_id() else {
            return Ok(target.clone());
        };
        Ok(match target {
            Target::Group(id) => Target::Group(short.resolve_chat('g', id)?),
            Target::C2c(id) => Target::C2c(short.resolve_chat('u', id)?),
        })
    }

    /// 撤回用的短 `msg_id` 还原成真实 msg_id。
    pub(crate) fn resolve_msg_id(&self, msg_id: &str) -> Result<String> {
        match self.short_id() {
            Some(short) if is_short_code(msg_id) => short.decode_msg(msg_id),
            _ => Ok(msg_id.to_string()),
        }
    }

    /// 用短码查原始 id（未开启短 id 直接报错）。
    pub(crate) fn original_id(&self, short: &str) -> Result<String> {
        match self.short_id() {
            Some(short_id) => short_id.original(short),
            None => Err(Error::Other("未启用短 id".into())),
        }
    }

    /// 被动回复里的短 `msg_id` / `event_id` 换成真实 id。
    pub(crate) fn resolve_reply(&self, message: &OutgoingMessage) -> Result<OutgoingMessage> {
        let Some(short) = self.short_id() else {
            return Ok(message.clone());
        };
        let reply = match &message.reply {
            Some(ReplyTo::MsgId(msg_id)) if is_short_code(msg_id) => {
                ReplyTo::MsgId(short.decode_msg(msg_id)?)
            }
            Some(ReplyTo::EventId(event_id)) if is_short_code(event_id) => {
                ReplyTo::EventId(short.decode_event(event_id)?)
            }
            _ => return Ok(message.clone()),
        };

        let mut message = message.clone();
        message.reply = Some(reply);
        Ok(message)
    }

    /// 平台返回的 `msg_id` 换成短码（未开启短 id 时原样返回）。
    pub(crate) fn shorten_msg_id(&self, msg_id: &str) -> String {
        match self.short_id() {
            Some(short) if !msg_id.is_empty() => short.msg(msg_id),
            _ => msg_id.to_string(),
        }
    }
}

/// 短码是 8~10 位小写十六进制（真实 openid 是 32 位大写，不会混）。
pub(crate) fn is_short_code(id: &str) -> bool {
    (CHAT_LEN..=RECENT_LEN).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// sha1 的小写 hex。
fn sha1_hex(text: &str) -> String {
    hex::encode(Sha1::digest(text.as_bytes()))
}

/// 取 hex 的最后 `len` 位。
fn tail(hex: &str, len: usize) -> String {
    hex[hex.len() - len.min(hex.len())..].to_string()
}

fn read_recent(path: &Path) -> Result<Recent> {
    let pairs: Vec<(String, String)> = read_json(path)?;
    let mut recent = Recent::default();
    for (short, real) in pairs {
        recent.insert(short, real);
    }
    Ok(recent)
}

fn read_json<T: DeserializeOwned + Default>(path: &Path) -> Result<T> {
    match std::fs::read_to_string(path) {
        Ok(text) if !text.trim().is_empty() => Ok(serde_json::from_str(&text)?),
        _ => Ok(T::default()),
    }
}

fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(value)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_temp(tag: &str) -> (ShortId, PathBuf) {
        let dir = std::env::temp_dir().join(format!("qqbot_short_id_{tag}"));
        let _ = std::fs::remove_dir_all(&dir);
        (ShortId::open(&dir).unwrap(), dir)
    }

    #[test]
    fn chat_and_user_round_trip() {
        let (short, dir) = open_temp("chat");
        let openid = "E3A1B2C4D5E6F7A8B9C0D1E2F3A4B5C6";

        let group = short.chat(&format!("groups/{openid}")).unwrap();
        assert!(group.starts_with('g'));
        assert_eq!(group.len(), 1 + CHAT_LEN);
        // 同一个 id 两次结果一致
        assert_eq!(short.chat(&format!("groups/{openid}")).unwrap(), group);
        // 群和单聊前缀不同
        assert!(short.chat(&format!("users/{openid}")).unwrap().starts_with('u'));

        short.flush().unwrap();
        let reopened = ShortId::open(&dir).unwrap();
        assert_eq!(reopened.decode_chat(&group).unwrap(), openid);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn original_lookup() {
        let (short, dir) = open_temp("original");
        let openid = "E3A1B2C4D5E6F7A8B9C0D1E2F3A4B5C6";

        let group = short.chat(&format!("groups/{openid}")).unwrap();
        let user = short.user(openid);
        let msg = short.msg("ROBOT1.0_msg");
        let event = short.event("ROBOT1.0_event");

        assert_eq!(short.original(&group).unwrap(), openid);
        assert_eq!(short.original(&user).unwrap(), openid);
        assert_eq!(short.original(&msg).unwrap(), "ROBOT1.0_msg");
        assert_eq!(short.original(&event).unwrap(), "ROBOT1.0_event");
        assert!(short.original("not-a-short-id").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn recent_keeps_last_1000() {
        let (short, dir) = open_temp("recent");

        let oldest = short.msg("MSG0");
        for i in 1..RECENT_CAP {
            short.msg(&format!("MSG{i}"));
        }
        // 还没超上限，最旧的仍可还原
        assert_eq!(short.decode_msg(&oldest).unwrap(), "MSG0");

        let newest = short.msg(&format!("MSG{RECENT_CAP}"));
        // 超上限，最旧的被挤掉，最新的还在
        assert!(short.decode_msg(&oldest).is_err());
        assert_eq!(short.decode_msg(&newest).unwrap(), format!("MSG{RECENT_CAP}"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
