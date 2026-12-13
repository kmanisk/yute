//! Account-scoped explicit player mutations; no local credential copies.
use super::ipc::PlayerControl;
use crate::backend::Backend;
use std::sync::atomic::{AtomicU64, Ordering};
#[derive(Debug)]
pub enum AccountOutcome {
    Rating(i8),
    Saved { present: bool, changed: bool },
    Subscribed { channel: String, subscribed: bool },
}
impl AccountOutcome {
    pub fn message(&self) -> &'static str {
        match self {
            Self::Rating(1) => "Liked video",
            Self::Rating(-1) => "Disliked video",
            Self::Rating(_) => "Removed rating",
            Self::Saved {
                present: true,
                changed: true,
            } => "Added to Watch Later",
            Self::Saved {
                present: true,
                changed: false,
            } => "Already in Watch Later",
            Self::Saved {
                present: false,
                changed: true,
            } => "Removed from Watch Later",
            Self::Saved {
                present: false,
                changed: false,
            } => "Not in Watch Later",
            Self::Subscribed {
                subscribed: true, ..
            } => "Subscribed",
            Self::Subscribed {
                subscribed: false, ..
            } => "Unsubscribed",
        }
    }
}
pub async fn account_action(
    backend: &dyn Backend,
    scope: &AtomicU64,
    generation: u64,
    id: &str,
    action: PlayerControl,
) -> anyhow::Result<AccountOutcome> {
    use anyhow::{ensure, Context};
    let check = || {
        ensure!(
            scope.load(Ordering::SeqCst) == generation,
            "Account changed"
        );
        Ok::<(), anyhow::Error>(())
    };
    check()?;
    match action {
        PlayerControl::Save | PlayerControl::Remove => {
            let desired = action == PlayerControl::Save;
            let present = backend.playlist_membership("WL", id).await?;
            check()?;
            if present != desired {
                if desired {
                    backend.save_to_playlist("WL", id).await?;
                } else {
                    backend.remove_from_playlist("WL", id).await?;
                }
            }
            Ok(AccountOutcome::Saved {
                present: desired,
                changed: present != desired,
            })
        }
        PlayerControl::Like | PlayerControl::Dislike | PlayerControl::Subscribe => {
            // Fetch current server state before toggling; an unknown state is
            // never interpreted as permission to remove an existing rating.
            let data = backend.watch(id).await?;
            ensure!(data.video.id == id, "Video identity mismatch");
            check()?;
            if action == PlayerControl::Subscribe {
                let channel = data
                    .video
                    .channel_id
                    .as_deref()
                    .and_then(crate::backend::models::youtube_channel_id)
                    .context("No channel identity")?
                    .to_owned();
                let subscribed = !data
                    .is_subscribed
                    .context("Subscription state unavailable")?;
                if subscribed {
                    backend.subscribe_channel(&channel).await?;
                } else {
                    backend.unsubscribe_channel(&channel).await?;
                }
                return Ok(AccountOutcome::Subscribed {
                    channel,
                    subscribed,
                });
            }
            let rating = if action == PlayerControl::Like {
                if data.is_liked == Some(true) {
                    backend.remove_rating(id).await?;
                    0
                } else {
                    ensure!(backend.like_video(id).await?, "Like was not confirmed");
                    1
                }
            } else if data.is_disliked == Some(true) {
                backend.remove_dislike(id).await?;
                0
            } else {
                ensure!(
                    backend.dislike_video(id).await?,
                    "Dislike was not confirmed"
                );
                -1
            };
            Ok(AccountOutcome::Rating(rating))
        }
        _ => anyhow::bail!("Not an account action"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::models::*;
    use anyhow::{bail, Result};
    use async_trait::async_trait;
    use std::sync::Mutex;
    struct ProbeBackend {
        calls: Mutex<Vec<&'static str>>,
        present: Mutex<Option<bool>>,
        data: Mutex<WatchData>,
    }
    impl ProbeBackend {
        fn fixture() -> Self {
            let data:WatchData=serde_json::from_value(serde_json::json!({
          "video":{"id":"Fixture0001","title":"fixture","channel":"fixture","channel_id":null,"verified":false,"duration":null,"views":null,"published":null,"thumb_url":"","progress_pct":null,"live":"None","badges":[],"resume_time_sec":null},
          "description":"","chapters":[],"up_next":[],"chat_token":null,"likes":null,"dislikes":null,"rating":null,"is_liked":false,"is_disliked":false,"is_subscribed":false,"comments_token":null,"comments":[]
        })).unwrap();
            Self {
                calls: Default::default(),
                present: Mutex::new(Some(false)),
                data: Mutex::new(data),
            }
        }
    }
    #[async_trait]
    impl Backend for ProbeBackend {
        async fn home(&self, _: Option<&str>) -> Result<FeedPage> {
            Ok(FeedPage::default())
        }
        async fn continue_feed(&self, _: &str) -> Result<FeedPage> {
            Ok(FeedPage::default())
        }
        async fn subscriptions(&self) -> Result<FeedPage> {
            Ok(FeedPage::default())
        }
        async fn history(&self) -> Result<FeedPage> {
            Ok(FeedPage::default())
        }
        async fn watch_later(&self) -> Result<FeedPage> {
            Ok(FeedPage::default())
        }
        async fn playlists(&self) -> Result<FeedPage> {
            Ok(FeedPage::default())
        }
        async fn playlist(&self, _: &str) -> Result<FeedPage> {
            Ok(FeedPage::default())
        }
        async fn search(&self, _: &str, _: &SearchFilters, _: Option<&str>) -> Result<FeedPage> {
            Ok(FeedPage::default())
        }
        async fn suggest(&self, _: &str) -> Result<Vec<String>> {
            bail!("unused")
        }
        async fn watch(&self, id: &str) -> Result<WatchData> {
            let mut data = self.data.lock().unwrap().clone();
            data.video.id = id.to_owned();
            Ok(data)
        }
        async fn channel(&self, _: &str, _: ChannelTab) -> Result<FeedPage> {
            Ok(FeedPage::default())
        }
        async fn live_chat(&self, _: &str) -> Result<ChatBatch> {
            bail!("unused")
        }
        async fn mark_watched(&self, _: &str) -> Result<()> {
            Ok(())
        }
        async fn account_info(&self) -> Result<(String, String)> {
            Ok(("fixture".into(), String::new()))
        }
        async fn like_video(&self, _: &str) -> Result<bool> {
            self.calls.lock().unwrap().push("like");
            Ok(true)
        }
        async fn dislike_video(&self, _: &str) -> Result<bool> {
            self.calls.lock().unwrap().push("dislike");
            Ok(true)
        }
        async fn remove_rating(&self, _: &str) -> Result<()> {
            self.calls.lock().unwrap().push("clear-like");
            Ok(())
        }
        async fn remove_dislike(&self, _: &str) -> Result<()> {
            self.calls.lock().unwrap().push("clear-dislike");
            Ok(())
        }
        async fn playlist_membership(&self, _: &str, _: &str) -> Result<bool> {
            self.present
                .lock()
                .unwrap()
                .ok_or_else(|| anyhow::anyhow!("Unknown membership"))
        }
        async fn save_to_playlist(&self, _: &str, _: &str) -> Result<()> {
            self.calls.lock().unwrap().push("save");
            Ok(())
        }
        async fn remove_from_playlist(&self, _: &str, _: &str) -> Result<()> {
            self.calls.lock().unwrap().push("remove");
            Ok(())
        }
        async fn subscribe_channel(&self, _: &str) -> Result<()> {
            Ok(())
        }
    }
    #[tokio::test]
    async fn explicit_account_actions_are_confirmed_and_account_scoped() {
        let b = ProbeBackend::fixture();
        let scope = AtomicU64::new(3);
        let id = "Fixture0001";
        assert!(matches!(
            account_action(&b, &scope, 3, id, PlayerControl::Like)
                .await
                .unwrap(),
            AccountOutcome::Rating(1)
        ));
        b.data.lock().unwrap().is_liked = Some(true);
        assert!(matches!(
            account_action(&b, &scope, 3, id, PlayerControl::Like)
                .await
                .unwrap(),
            AccountOutcome::Rating(0)
        ));
        assert!(matches!(
            account_action(&b, &scope, 3, id, PlayerControl::Dislike)
                .await
                .unwrap(),
            AccountOutcome::Rating(-1)
        ));
        b.data.lock().unwrap().is_disliked = Some(true);
        assert!(matches!(
            account_action(&b, &scope, 3, id, PlayerControl::Dislike)
                .await
                .unwrap(),
            AccountOutcome::Rating(0)
        ));
        assert!(matches!(
            account_action(&b, &scope, 3, id, PlayerControl::Save)
                .await
                .unwrap(),
            AccountOutcome::Saved {
                present: true,
                changed: true
            }
        ));
        *b.present.lock().unwrap() = Some(true);
        assert!(matches!(
            account_action(&b, &scope, 3, id, PlayerControl::Save)
                .await
                .unwrap(),
            AccountOutcome::Saved {
                present: true,
                changed: false
            }
        ));
        assert!(matches!(
            account_action(&b, &scope, 3, id, PlayerControl::Remove)
                .await
                .unwrap(),
            AccountOutcome::Saved {
                present: false,
                changed: true
            }
        ));
        *b.present.lock().unwrap() = None;
        assert!(account_action(&b, &scope, 3, id, PlayerControl::Remove)
            .await
            .is_err());
        scope.store(4, Ordering::SeqCst);
        assert!(account_action(&b, &scope, 3, id, PlayerControl::Like)
            .await
            .is_err());
        assert_eq!(
            *b.calls.lock().unwrap(),
            vec![
                "like",
                "clear-like",
                "dislike",
                "clear-dislike",
                "save",
                "remove"
            ]
        );
    }
}
