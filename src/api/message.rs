//! 消息接口。

use reqwest::Method;

use crate::client::BotClient;
use crate::error::Result;
use crate::model::message::{OutgoingMessage, SentMessage, Target};

impl BotClient {
    /// 发送消息（单聊 / 群聊）。
    ///
    /// 带上 `.reply_to(msg_id)` 是被动回复（60 分钟内有效，单聊 4 次 / 群聊 5 次）；
    /// 不带则是主动消息（受频次与夜间禁发限制）。
    pub async fn send_message(
        &self,
        target: &Target,
        message: &OutgoingMessage,
    ) -> Result<SentMessage> {
        let target = self.resolve_target(target)?;
        let message = self.resolve_reply(message)?;
        let body = serde_json::to_value(message.to_body())?;
        let value = self
            .request(Method::POST, &target.messages_path(), Some(&body))
            .await?;

        let mut sent: SentMessage = serde_json::from_value(value)?;
        sent.id = self.shorten_msg_id(&sent.id);
        Ok(sent)
    }

    /// 撤回消息（仅限自己发的、2 分钟内的消息）。
    pub async fn delete_message(&self, target: &Target, message_id: &str) -> Result<()> {
        let target = self.resolve_target(target)?;
        let message_id = self.resolve_msg_id(message_id)?;
        self.request(Method::DELETE, &target.message_path(&message_id), None)
            .await?;
        Ok(())
    }
}
