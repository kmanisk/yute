//! Account actions and bounded, on-demand live chat for Yute-owned MPV windows.
use crate::backend::{
    models::{ChatMessage, LiveState, VideoCard, WatchData},
    Backend,
};
use crate::events::AppEvent;
use std::{
    collections::{HashSet, VecDeque},
    sync::Arc,
    time::Duration,
};
use tokio::sync::mpsc::Sender;

pub use yute_core::player::account_actions::{account_action, AccountOutcome};
#[derive(Default)]
pub struct State {
    pub last_seq: u64,
    pub pending: HashSet<String>,
    pub chat: Option<ChatSession>,
    pub chat_serial: u64,
}
pub struct ChatSession {
    pub id: String,
    pub serial: u64,
    pub task: tokio::task::AbortHandle,
}
impl Drop for ChatSession {
    fn drop(&mut self) {
        self.task.abort();
    }
}
impl State {
    pub fn stop_chat(&mut self) -> bool {
        self.chat_serial = self.chat_serial.wrapping_add(1);
        self.chat.take().is_some()
    }
}

// Treat remote text as plain text, never as ASS formatting or control codes.
fn plain(text: &str, limit: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(limit)
        .map(|c| match c {
            '{' => '(',
            '}' => ')',
            '\\' => '/',
            _ => c,
        })
        .collect()
}
fn chat_line(message: &ChatMessage) -> String {
    format!(
        "{}: {}",
        plain(&message.author, 32),
        plain(&message.message, 108)
    )
}
pub fn chat_overlay(lines: &VecDeque<String>) -> String {
    let mut text = String::from("{\\an7\\pos(18,28)\\fs24\\bord2\\shad1\\alpha&H18&\\q2}Live chat");
    for line in lines.iter() {
        text.push_str("\\N");
        text.push_str(line);
    }
    text
}

pub async fn live_chat(
    backend: Arc<dyn Backend>,
    video: VideoCard,
    metadata: Option<WatchData>,
    serial: u64,
    tx: Sender<AppEvent>,
) {
    let id = video.id.clone();
    let result = async {
        let data = match metadata.filter(|d| d.video.id == id && d.chat_token.is_some()) {
            Some(d) => d,
            None => tokio::time::timeout(Duration::from_secs(15), backend.watch(&id)).await??,
        };
        anyhow::ensure!(data.video.id == id, "Video identity mismatch");
        anyhow::ensure!(
            data.video.live == LiveState::Live || video.live == LiveState::Live,
            "Not a live stream"
        );
        let mut token = data
            .chat_token
            .ok_or_else(|| anyhow::anyhow!("Live chat unavailable"))?;
        let mut lines = VecDeque::with_capacity(5);
        let mut seen = VecDeque::<String>::with_capacity(128);
        loop {
            let batch =
                tokio::time::timeout(Duration::from_secs(20), backend.live_chat(&token)).await??;
            let mut changed = false;
            for message in batch.messages.into_iter().take(256) {
                if !message.id.is_empty() && seen.contains(&message.id) {
                    continue;
                }
                if !message.id.is_empty() {
                    if seen.len() == 128 {
                        seen.pop_front();
                    }
                    seen.push_back(message.id.clone());
                }
                if message.message.trim().is_empty() {
                    continue;
                }
                if lines.len() == 5 {
                    lines.pop_front();
                }
                lines.push_back(chat_line(&message));
                changed = true;
            }
            if changed {
                tx.send(AppEvent::PlayerChatFrame(
                    serial,
                    id.clone(),
                    chat_overlay(&lines),
                ))
                .await?;
            }
            let Some(next) = batch.next_token else {
                break;
            };
            token = next;
            tokio::time::sleep(Duration::from_millis(
                batch.poll_interval_ms.clamp(1000, 30000),
            ))
            .await;
        }
        Ok::<(), anyhow::Error>(())
    }
    .await;
    let _ = tx
        .send(AppEvent::PlayerChatEnded(
            serial,
            id,
            result.map_err(|_| anyhow::anyhow!("Live chat unavailable or ended")),
        ))
        .await;
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overlay_is_bounded_plain_text() {
        let message = ChatMessage {
            id: "x".into(),
            author: "{author}".into(),
            author_badges: vec![],
            message: format!("\\N{}\n", "x".repeat(500)),
            timestamp_usec: 0,
        };
        let line = chat_line(&message);
        assert!(line.starts_with("(author): /N"));
        assert!(line.chars().count() < 150);
        assert!(!line.contains('{') && !line.contains('\\') && !line.contains('\n'));
        let mut lines = VecDeque::new();
        lines.push_back(line);
        assert!(chat_overlay(&lines).contains("\\N(author)"));
    }
    #[test]
    fn account_outcome_feedback() {
        assert_eq!(
            AccountOutcome::Saved {
                present: true,
                changed: false
            }
            .message(),
            "Already in Watch Later"
        );
        assert_eq!(AccountOutcome::Rating(-1).message(), "Disliked video");
    }
}
