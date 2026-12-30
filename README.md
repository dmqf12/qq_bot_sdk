# qq_bot_sdk

QQ 开放平台机器人 API v2 的 Rust SDK。

## 用法

```rust
use qq_bot_sdk::Bot;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    Bot::new("你的 appid", "你的 secret")
        .on_event(|event, bot| async move {
            if event.content == "ping" {
                let _ = bot.send_text(&event, "pong").await;
            }
        })
        .run()
        .await?;
    Ok(())
}
```

凭证也可以从配置文件读（`{"qqbot_appid": "xxx", "qqbot_secret": "xxx"}`）：

```rust
use qq_bot_sdk::{Bot, Credentials};

let creds = Credentials::from_file("config/bot.json")?;
Bot::with_credentials(creds)
```

## 事件

`Event` 是统一结构，群聊 / 单聊 / 加群请求都归到同一份：

| 字段 | 说明 |
| --- | --- |
| `chat_id` | `groups/{group_openid}` 或 `users/{user_openid}`；开启短 id 时是 `g{短码}` / `u{短码}` |
| `user_id` | 发送者 openid |
| `msg_id` | 消息 id，被动回复 / 撤回用 |
| `event_id` | 事件 id |
| `kind` | `Text` / `File`（暂不实现）/ `GroupJoinRequest` / `Other` |
| `content` | 文本内容 |
| `attachments` | 消息附件（链接、文件名、类型、尺寸） |

## 发送

第一个参数是**发送目标**：给 `&Event` 就是被动回复（自动带上 `msg_id`，60 分钟内有效），
给 `chat_id` 字符串就是主动消息（开启短 id 时两种都可以传短码）。

```rust
bot.send_text(&event, "你好").await?;               // 被动回复
bot.send_text("groups/XXX", "公告").await?;          // 主动消息
bot.send_markdown(&event, "# 标题\n正文").await?;
bot.send_picture(&event, "files/a.jpg").await?;      // 本地路径或 http(s) 链接
bot.send_voice(&event, "files/a.silk").await?;
bot.send_file(&event, "https://example.com/a.pdf").await?;
bot.delete_msg("groups/XXX", "msg_id").await?;       // 撤回（2 分钟内或机器人为管理员）
bot.send(&event, OutgoingMessage::markdown("# hi")).await?;  // 任意消息
```

## 短 id（可选）

```rust
Bot::new("你的 appid", "你的 secret")
    .enable_short_id()?          // 映射目录默认 qqid/，可用 enable_short_id_in(dir) 换
    .on_event(|event, bot| async move {
        // event.chat_id 形如 g1a2b3c4，event.user_id 形如 u9f8e7d6c
        let _ = bot.send_text(&event, "pong").await;
    })
    .run()
    .await?;
```

开启后事件的 id 全部是短码，发送 / 撤回也直接用短码，SDK 内部自动还原成真实 id：

- `chat_id` / `user_id`：`sha1` 末 8 位 + 前缀 → `g1a2b3c4` / `u1a2b3c4`（撞码时自动加长一位）
- `msg_id` / `event_id`：`sha1` 末 10 位

映射落盘在 `qqid/`：

| 文件 | 内容 |
| --- | --- |
| `short_id.json` | `{ "g1a2b3c4": "真实 openid", ... }` |
| `msg_id.json` | `[["a1b2c3d4e5", "真实 msg_id"], ...]`，只留最近 1000 条 |
| `event_id.json` | 同上 |

查回原始 id：

```rust
bot.original_id("g1a2b3c4").unwrap();   // → 真实 openid
bot.original_id("a1b2c3d4e5").unwrap(); // → 真实 msg_id / event_id
```

写盘攒批：攒满 50 条或距上次超过 1 秒才写一次，进程退出时再刷一次。哈希不可逆，`qqid/` 丢了旧短码就还原不回去（会报「短 id 未登记」）。

## 富媒体上传与缓存

- 本地文件走分片上传：`upload_prepare` → 并发 PUT 分片 + `upload_part_finish` → 合并，块大小、并发数、重试间隔全部用平台下发的值。
- 链接直接交给平台转存（`POST /files` 传 `url`）。
- 上传结果缓存到 `config/file_info.json`（可用 `Bot::with_file_cache` 换路径），同一文件 / 链接重复发送不再重传：

```json
{
  "/path/a.jpg": {
    "md5": "1b2c...",
    "file_info": { "file_uuid": "B3F2E8E2-...", "file_info": "CBSF5CGT...", "ttl": 3600 }
  },
  "https://example.com/a.jpg": {
    "md5": "",
    "file_info": { "file_uuid": "...", "file_info": "...", "ttl": 0 }
  }
}
```

复用前会重新计算本地文件 md5，内容变了就重传并覆盖条目；链接按 url 直接命中。

## 其它

- AccessToken 进程内全局缓存，过期前 60 秒自动刷新，不落盘。
- 请求按平台规则重试：`50000000..60000000`（服务端错误）与 `40011027`（token 失效），其它错误不重试。
- 网关断线自动重连：心跳保活、可恢复时带 `session_id` + `seq` 走 Resume，会话失效才重新 Identify；被封禁 / 下架等不可重连场景直接报错退出。
