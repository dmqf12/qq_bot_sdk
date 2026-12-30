# qq_bot_sdk

QQ 开放平台机器人 API v2 的 Rust SDK。收消息、发消息、带按钮的卡片，一个 `Bot` 全包。

```toml
[dependencies]
qq_bot_sdk = { path = "../qq_bot_sdk" }
```

## 快速上手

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

- `Bot::new(appid, secret)` → `on_event(回调)` → `run()`，`run()` 断线自动重连，直到进程退出
- 回调在独立任务里跑，不会阻塞收包；`Bot` 可以 clone 到别处发消息
- 凭证写在代码里，不从文件或环境变量读

## 事件

`Event` 是统一结构，群聊 / 单聊 / 加群请求 / 互动都归到同一份。

| 字段 | 说明 |
| --- | --- |
| `kind` | `Text` / `File`（暂不实现）/ `GroupJoinRequest` / `Interaction` / `Other(事件名)` |
| `chat_id` | `groups/{group_openid}` 或 `users/{user_openid}`；开启短 id 时是 `g{短码}` / `u{短码}` |
| `user_id` | 群聊是 `member_openid`，单聊是 `user_openid` |
| `msg_id` | 消息 id，被动回复 / 撤回用 |
| `event_id` | 事件 id，回应事件用 |
| `content` | 文本内容 |
| `attachments` | 附件（链接、文件名、类型、尺寸） |
| `interaction` | 互动数据，仅互动事件有值 |

## 发送

第一个参数是发送目标：给 `&Event` 是被动回复（60 分钟内有效，单聊 4 次 / 群聊 5 次），
给 `chat_id` 字符串是主动消息（受频次与夜间禁发限制）。开启短 id 时两种都可以传短码。

```rust
bot.send_text(&event, "你好").await?;
bot.send_text("groups/XXX", "公告").await?;
bot.send_markdown(&event, "## 标题\n内容").await?;
bot.send_picture(&event, "files/a.jpg").await?;     // 本地路径或 http(s) 链接
bot.send_voice(&event, "files/a.silk").await?;
bot.send_file(&event, "https://example.com/a.pdf").await?;
bot.delete_msg("groups/XXX", "msg_id").await?;     // 撤回
```

需要更多控制时用 `OutgoingMessage`：

```rust
use qq_bot_sdk::OutgoingMessage;

bot.send(&event, OutgoingMessage::markdown("## 标题").seq(2)).await?;
bot.send(&event, OutgoingMessage::input_notify(1, 60)).await?;        // 输入中，仅单聊
bot.send(&event, OutgoingMessage::markdown("x").wakeup(true)).await?; // 互动召回，仅单聊
```

- **同一个 `msg_id` 多次回复必须换 `msg_seq`**，SDK 默认给随机值，也可以用 `.seq(n)` 指定
- 图文卡片是纯展示的，没有按钮：`OutgoingMessage::card(MessageCard::tuwen(title, description, url, pic_url))`，
  `url` / `pic_url` 必须 https，标题 1–50 字、描述 1–200 字。要按钮就用下面的键盘

## 按钮键盘

键盘挂在文本或 Markdown 消息上，用 `OutgoingMessage::keyboard`。

```rust
use qq_bot_sdk::{Button, ButtonAction, ButtonStyle, Keyboard, OutgoingMessage};

let msg = OutgoingMessage::markdown("## 监控面板")
    .keyboard(Keyboard::rows(vec![
        vec![
            // 回调按钮：点了推 INTERACTION_CREATE，data 原样带回
            Button::with_action("list", "刷新", ButtonAction::callback("list").everyone())
                .style(ButtonStyle::Primary),
            // 指令按钮：点了往输入框插 "@机器人 /add "
            Button::with_action("add", "设提醒", ButtonAction::command("/add ").everyone()),
        ],
        vec![
            Button::callback("clear", "清空", "clear").style(ButtonStyle::Warning),
            Button::link("doc", "文档", "https://bot.q.qq.com/wiki/"),
        ],
    ]));
bot.send(&event, msg).await?;
```

- 三种按钮：`Button::callback(id, 文字, data)` 回调、`Button::command(id, 文字, data)` 指令、
  `Button::link(id, 文字, url)` 跳转；要组合权限等行为时用 `Button::with_action(id, 文字, ButtonAction::…)`
- 权限：`ButtonAction::everyone()` / `admin_only()` / `only_users([openid, ...])`。
  **不写 `permission` 平台会提示无权限，建议显式声明**
- 其它：`.style(ButtonStyle::{Grey, Line, Warning, Primary})`、`.clicked_label("已处理")`、
  `.group("g1")`（同组点了一个其它变灰）
- 平台模板键盘：`Keyboard::template("1070001")`
- 按钮文字最多 10 个字，同一键盘内 `id` 不能重复

## 互动事件

用户点回调按钮或快捷菜单，平台推 `INTERACTION_CREATE`。收到后 **3 秒内** 必须回应，否则用户端一直转圈；
同一个 `interaction_id` 只能回应一次。

```rust
use qq_bot_sdk::{EventKind, Intents, InteractionCode};

Bot::new("你的 appid", "你的 secret")
    .intents(Intents::GROUP_AND_C2C_EVENT | Intents::INTERACTION)  // 订阅互动事件
    .on_event(|event, bot| async move {
        if event.kind != EventKind::Interaction {
            return;
        }
        let _ = bot.respond_interaction(&event, InteractionCode::Ok).await;

        if let Some(i) = &event.interaction {
            match i.button_data.as_str() {
                "list" => { let _ = bot.send_markdown(&event, "## 列表").await; }
                other => { let _ = bot.send_text(&event, format!("点了 {other}")).await; }
            }
        }
    })
    .run()
    .await?;
```

- `event.interaction`：`id`（回应用）、`kind`（11 按钮回调 / 12 快捷菜单 / 13 消息反馈 / 14 清空会话）、
  `button_id`、`button_data`；`needs_response()` 判断是否需要回应（只有 11、12 需要）
- `InteractionCode`：`Ok` / `Failed` / `Busy` / `Duplicate` / `Forbidden` / `AdminOnly`
- `chat_id` / `user_id` 按 `scene` 自动解析；`bot.send(&event, …)` 会自动按 `event_id` 回
- 只订阅了 `GROUP_AND_C2C_EVENT` 收不到互动事件，记得把 `Intents::INTERACTION` 加上

## 指令面板（注册指令）

把指令注册到机器人单聊 / 群聊面板里，用户点一下就把指令填进输入框。一个机器人最多 20 个面板，
每个面板最多 20 个元素。

```rust
use qq_bot_sdk::{PanelItem, PanelScope};

// 对所有群生效，返回 panel_id（记下来，后面改 / 删都用它）
let panel_id = bot
    .register_commands(
        PanelScope::Group,
        vec![
            PanelItem::command("/add", "添加价格提醒"),
            PanelItem::command("/list", "查看提醒列表"),
            PanelItem::command("/clear", "清空提醒").admin_only(), // 仅管理员可点
            PanelItem::link("文档", "查看使用说明", "https://example.com"),
        ],
    )
    .await?;

// 覆盖已有面板的内容
bot.update_commands(&panel_id, vec![PanelItem::command("/add", "添加价格提醒")]).await?;
```

`name` 最多 14 字符，`desc` 最多 30 字符，`PanelScope`：`C2c` / `Group` / `Channel` / `Dm`。

细分接口都在 `BotClient` 上：

| 方法 | 说明 |
| --- | --- |
| `list_panels(scope, cursor, limit)` | 分页列面板（`limit` 默认 20，最大 50） |
| `create_panel(scope, &panel, targets)` | `targets` 为空 = 全体生效；非空 = 只对这些用户 / 群生效（≤20） |
| `get_panel(panel_id)` | 查单个面板（含关联 openid） |
| `update_panel(panel_id, &panel)` | 覆盖 `items` / `remark`，不影响已关联对象 |
| `delete_panel(panel_id)` | 删除面板 |
| `add_panel_targets` / `remove_panel_targets` | 给 specific 面板增删关联对象（全局面板不支持） |

`Panel::new(items).remark("内部备注")` 可加不对用户展示的备注。

## 富媒体上传与缓存

- 本地文件走分片上传：`upload_prepare` → 并发 PUT 分片 + `upload_part_finish` → 合并，
  块大小、并发数、重试间隔全用平台下发的值，分片失败重试 3 次
- 链接交给平台转存（`POST /files` 传 `url`）
- 上传结果缓存到 `file_info.json`（`Bot::with_file_cache` 可换路径），重复发同一个文件 / 链接不再重传：

```json
{
  "/path/a.jpg": {
    "md5": "1b2c...",
    "stored_at": 1735689600,
    "file_info": { "file_uuid": "B3F2E8E2-...", "file_info": "CBSF5CGT...", "ttl": 3600 }
  }
}
```

- 本地文件复用前重算 md5，内容变了就重传；链接按 url 直接命中
- 平台给了 `ttl` 的条目过期后失效，下次重新上传；`ttl` 为 0 表示长期有效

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

开启后事件的 id 全是短码，发送 / 撤回直接用短码，SDK 内部还原真实 id：

- `chat_id` / `user_id`：`sha1` 末 8 位加前缀 → `g1a2b3c4` / `u1a2b3c4`（撞码自动加长）
- `msg_id` / `event_id`：`sha1` 末 10 位，各保留最近 1000 条

| 文件（`qqid/`） | 内容 |
| --- | --- |
| `short_id.json` | `{ "g1a2b3c4": "真实 openid", ... }` |
| `msg_id.json` | `[["a1b2c3d4e5", "真实 msg_id"], ...]` |
| `event_id.json` | 同上 |

```rust
bot.original_id("g1a2b3c4").unwrap();   // → 真实 openid
bot.original_id("a1b2c3d4e5").unwrap(); // → 真实 msg_id / event_id
```

写盘攒批：攒满 50 条或间隔超过 1 秒写一次，进程退出再刷一次。哈希不可逆，`qqid/` 丢了就还原不回去（会报「短 id 未登记」）。

## 其它

- AccessToken 进程内全局缓存，过期前 60 秒刷新，不落盘
- 请求重试只覆盖平台明确允许的两类：`50000000..60000000`（服务端错误）和 `40011027`（token 失效），最多 3 次指数退避
- HTTP 超时：单次请求 60 秒，建连 10 秒
- 网关断线自动重连：心跳保活，可恢复时带 `session_id` + `seq` 走 Resume，会话失效才重新 Identify；
  被封禁 / 下架等场景直接报错退出
- 错误类型 `Error`：`Api { code, message }`（平台业务错误）、`Http`、`Ws`、`Json`、`Io`、`Auth`、`Other`

## 模块

| 模块 | 内容 |
| --- | --- |
| `bot` | `Bot` 入口、`To` 发送目标 |
| `api` | `message` 收发 / 撤回、`media` 富媒体上传、`interaction` 互动回应、`panel` 指令面板 |
| `model` | `event` 事件、`message` 消息与键盘、`media` 上传结构、`panel` 指令面板、`gateway` 网关协议 |
| `client` | `BotClient` 与 `Credentials`（鉴权、错误解析、重试） |
| `token` | AccessToken 缓存 |
| `gateway` | WebSocket 网关 |
| `cache` | `file_info` 缓存 |
| `short_id` | 短 id 映射 |
