//! WebSocket 网关：连接、心跳、断线重连、会话恢复、事件分发。

use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::{mpsc, Mutex};
use tokio::task::JoinHandle;
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;

use crate::client::BotClient;
use crate::error::{Error, Result};
use crate::model::event::{Event, RawEvent};
use crate::model::gateway::{GatewayUrl, Hello, Intents, Payload, Ready, op};

/// 事件处理回调，会在独立任务里执行，不阻塞收包。
pub type EventHandler = Arc<dyn Fn(Event) -> BoxFuture<'static, ()> + Send + Sync>;

/// 网关参数。
#[derive(Debug, Clone)]
pub struct GatewayOptions {
    /// 订阅的事件类型
    pub intents: Intents,
    /// 分片：[当前分片序号, 总分片数]，不分片传 [0, 1]
    pub shard: [u32; 2],
}

impl GatewayOptions {
    pub fn new(intents: Intents) -> Self {
        Self {
            intents,
            shard: [0, 1],
        }
    }

    pub fn shard(mut self, index: u32, total: u32) -> Self {
        self.shard = [index, total];
        self
    }
}

/// 一次连接结束后该怎么处理。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reconnect {
    /// 带着 session_id 恢复会话（Resume）
    Resume,
    /// 重新登录（Identify）
    Fresh,
    /// 不可重连（如机器人被封禁）
    Stop,
}

/// QQ 机器人 WebSocket 网关。
pub struct Gateway {
    client: Arc<BotClient>,
    options: GatewayOptions,
}

impl Gateway {
    pub fn new(client: Arc<BotClient>, options: GatewayOptions) -> Self {
        Self { client, options }
    }

    /// 启动主循环：断线自动重连、可恢复时自动 Resume，直到进程退出。
    pub async fn run(self, handler: EventHandler) -> Result<()> {
        let session = Arc::new(Mutex::new(Session::default()));

        loop {
            let action = match self.run_once(&session, &handler).await {
                Ok(action) => action,
                Err(e) => {
                    eprintln!("[qq_bot_sdk] 网关连接异常: {e}");
                    Reconnect::Resume
                }
            };

            match action {
                Reconnect::Stop => {
                    return Err(Error::Other("网关不可重连（机器人被下架或封禁）".into()));
                }
                Reconnect::Fresh => session.lock().await.reset(),
                Reconnect::Resume => {}
            }

            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    /// 建立一次连接并跑到它断开为止。
    async fn run_once(
        &self,
        session: &Arc<Mutex<Session>>,
        handler: &EventHandler,
    ) -> Result<Reconnect> {
        let url = self.gateway_url().await?;
        let (ws, _) = connect_async(url.as_str()).await?;
        let (mut sink, mut stream) = ws.split();

        // 1. 等 Hello，拿心跳间隔
        let hello = wait_hello(&mut stream).await?;

        // 2. 发 Identify 或 Resume
        let (identify_or_resume, is_resume) = self.handshake(session).await?;
        let handshake = serde_json::to_string(&identify_or_resume)?;
        sink.send(Message::Text(handshake.into())).await?;
        if !is_resume {
            // 全新登录，清掉上一轮的序号
            session.lock().await.last_seq = None;
        }

        // 3. 心跳：通过 channel 统一往 sink 写，避免长锁
        let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Message>();
        let writer: JoinHandle<()> = tokio::spawn(async move {
            while let Some(msg) = out_rx.recv().await {
                if sink.send(msg).await.is_err() {
                    break;
                }
            }
        });
        let heartbeat = spawn_heartbeat(hello.heartbeat_interval, out_tx.clone(), session.clone());

        // 4. 收包循环
        let read_timeout = Duration::from_millis(hello.heartbeat_interval.max(1000) * 2 + 30_000);
        let outcome = self
            .read_loop(&mut stream, session, handler, &read_timeout)
            .await;

        heartbeat.abort();
        drop(out_tx);
        writer.abort();

        outcome
    }

    /// 拉取网关地址（`GET /gateway`）。
    async fn gateway_url(&self) -> Result<String> {
        let value = self.client.request(reqwest::Method::GET, "/gateway", None).await?;
        let url: GatewayUrl = serde_json::from_value(value)?;
        Ok(url.url)
    }

    /// 组装 Identify 或 Resume 报文。
    async fn handshake(&self, session: &Arc<Mutex<Session>>) -> Result<(Payload, bool)> {
        let token = format!("QQBot {}", self.client.access_token().await?);
        let guard = session.lock().await;

        match (&guard.session_id, guard.last_seq) {
            (Some(session_id), Some(seq)) => Ok((
                Payload::new(
                    op::RESUME,
                    json!({ "token": token, "session_id": session_id, "seq": seq }),
                ),
                true,
            )),
            _ => Ok((
                Payload::new(
                    op::IDENTIFY,
                    json!({
                        "token": token,
                        "intents": self.options.intents.bits(),
                        "shard": self.options.shard,
                        "properties": {
                            "$os": std::env::consts::OS,
                            "$browser": "qq_bot_sdk",
                            "$device": "qq_bot_sdk",
                        },
                    }),
                ),
                false,
            )),
        }
    }

    /// 收包循环：处理心跳回执、重连指令、事件分发。
    async fn read_loop(
        &self,
        stream: &mut (impl StreamExt<Item = std::result::Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin),
        session: &Arc<Mutex<Session>>,
        handler: &EventHandler,
        read_timeout: &Duration,
    ) -> Result<Reconnect> {
        loop {
            let message = match tokio::time::timeout(*read_timeout, stream.next()).await {
                Ok(Some(Ok(message))) => message,
                Ok(Some(Err(e))) => return Err(Error::Ws(e)),
                Ok(None) => return Ok(Reconnect::Resume),
                Err(_) => {
                    eprintln!("[qq_bot_sdk] 心跳超时，准备重连");
                    return Ok(Reconnect::Resume);
                }
            };

            match message {
                Message::Text(text) => {
                    let payload: Payload = match serde_json::from_str(&text) {
                        Ok(payload) => payload,
                        Err(_) => continue,
                    };
                    if let Some(seq) = payload.s {
                        session.lock().await.last_seq = Some(seq);
                    }
                    match payload.op {
                        Some(op::DISPATCH) => {
                            if let Some(action) =
                                self.handle_dispatch(&payload, session, handler).await
                            {
                                return Ok(action);
                            }
                        }
                        Some(op::HEARTBEAT_ACK) => {}
                        Some(op::RECONNECT) => return Ok(Reconnect::Resume),
                        Some(op::INVALID_SESSION) => return Ok(Reconnect::Fresh),
                        _ => {}
                    }
                }
                Message::Close(frame) => return Ok(close_action(frame)),
                _ => {}
            }
        }
    }

    /// 处理 op=0 的事件推送。
    async fn handle_dispatch(
        &self,
        payload: &Payload,
        session: &Arc<Mutex<Session>>,
        handler: &EventHandler,
    ) -> Option<Reconnect> {
        let kind = payload.t.as_deref().unwrap_or_default();

        if kind == "READY" {
            if let Some(d) = &payload.d
                && let Ok(ready) = serde_json::from_value::<Ready>(d.clone())
            {
                let mut guard = session.lock().await;
                guard.session_id = Some(ready.session_id);
                eprintln!("[qq_bot_sdk] 登录成功");
            }
            return None;
        }
        if kind == "RESUMED" {
            eprintln!("[qq_bot_sdk] 会话恢复成功");
            return None;
        }

        let data: Value = payload.d.clone().unwrap_or(Value::Null);
        let raw = RawEvent {
            id: payload.id.clone(),
            t: kind.to_string(),
            d: data,
            s: payload.s,
        };
        let mut event = Event::from_raw(raw);
        self.client.shorten_event(&mut event);
        let handler = Arc::clone(handler);
        tokio::spawn(async move { handler(event).await });
        None
    }
}

/// 网关会话状态。
#[derive(Debug, Default)]
struct Session {
    session_id: Option<String>,
    last_seq: Option<i64>,
}

impl Session {
    fn reset(&mut self) {
        self.session_id = None;
        self.last_seq = None;
    }
}

/// 等 Hello 首包。
async fn wait_hello(
    stream: &mut (impl StreamExt<Item = std::result::Result<Message, tokio_tungstenite::tungstenite::Error>> + Unpin),
) -> Result<Hello> {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(30), stream.next())
            .await
            .map_err(|_| Error::Other("等待 Hello 超时".into()))?
            .ok_or_else(|| Error::Other("连接在 Hello 之前关闭".into()))??;

        let Message::Text(text) = message else {
            continue;
        };
        let payload: Payload = serde_json::from_str(&text)?;
        if payload.op == Some(op::HELLO) {
            let d = payload.d.unwrap_or(Value::Null);
            return Ok(serde_json::from_value::<Hello>(d)?);
        }
    }
}

/// 心跳任务：每隔 heartbeat_interval 发一次 op=1。
fn spawn_heartbeat(
    interval_ms: u64,
    out: mpsc::UnboundedSender<Message>,
    session: Arc<Mutex<Session>>,
) -> JoinHandle<()> {
    let interval = Duration::from_millis(interval_ms.max(1000));
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(interval);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            ticker.tick().await;
            let seq = session.lock().await.last_seq;
            let heartbeat = Payload::new(op::HEARTBEAT, json!(seq));
            let Ok(text) = serde_json::to_string(&heartbeat) else {
                continue;
            };
            if out.send(Message::Text(text.into())).is_err() {
                break;
            }
        }
    })
}

/// 根据关闭码决定重连策略。
fn close_action(frame: Option<CloseFrame>) -> Reconnect {
    let Some(frame) = frame else {
        return Reconnect::Resume;
    };
    let code = u16::from(frame.code);
    match code {
        // 会话过期 / 发太快 / 服务端内部错误：可 Resume
        4008 | 4009 | 4900..=4913 => Reconnect::Resume,
        // 会话无效 / 序号错误 / 其它需重新登录的场景
        4006 | 4007 => Reconnect::Fresh,
        // 不可重连：参数错误、无权限、已下架、已封禁
        4001 | 4002 | 4010 | 4011 | 4012 | 4013 | 4014 | 4914 | 4915 => Reconnect::Stop,
        _ => Reconnect::Fresh,
    }
}
