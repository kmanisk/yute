pub mod api;
pub mod auth;
mod comment_write;
pub mod innertube;
pub mod models;
pub mod parse;
pub mod rss;
pub mod sponsorblock;
pub mod ytdlp;

use async_trait::async_trait;
use models::{
    ChannelTab, ChatBatch, CommentItem, CommentsBatch, FeedPage, SearchFilters, WatchData,
};

#[derive(Debug)]
pub struct MembersOnlyVideo;
impl std::fmt::Display for MembersOnlyVideo {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Members-only video")
    }
}
impl std::error::Error for MembersOnlyVideo {}

#[async_trait]
pub trait Backend: Send + Sync {
    fn is_anonymous(&self) -> bool {
        false
    }
    async fn subscribed_channels(&self, _token: Option<&str>) -> anyhow::Result<FeedPage> {
        anyhow::bail!("Subscribed channels unavailable from this backend")
    }
    async fn remove_from_playlist(&self, _playlist: &str, _video: &str) -> anyhow::Result<()> {
        anyhow::bail!("Playlist removal unavailable")
    }
    async fn remove_from_history(&self, _video: &str) -> anyhow::Result<()> {
        anyhow::bail!("History removal action unavailable; reload History")
    }
    fn can_remove_history(&self, _video: &str) -> bool {
        false
    }
    async fn home(&self, chip_token: Option<&str>) -> anyhow::Result<FeedPage>;
    async fn home_category(&self, _category: models::HomeCategory) -> anyhow::Result<FeedPage> {
        anyhow::bail!("This YouTube section is unavailable from the current backend")
    }
    async fn continue_feed(&self, token: &str) -> anyhow::Result<FeedPage>;
    async fn subscriptions(&self) -> anyhow::Result<FeedPage>;
    async fn history(&self) -> anyhow::Result<FeedPage>;
    async fn watch_later(&self) -> anyhow::Result<FeedPage>;
    async fn playlists(&self) -> anyhow::Result<FeedPage>;
    async fn playlist(&self, id: &str) -> anyhow::Result<FeedPage>;
    async fn playlist_membership(&self, _playlist: &str, _video: &str) -> anyhow::Result<bool> {
        anyhow::bail!("Playlist membership unavailable")
    }
    async fn playlist_destinations(&self, _video: &str) -> anyhow::Result<FeedPage> {
        anyhow::bail!("Playlist destinations unavailable")
    }
    async fn save_to_playlist(&self, _playlist: &str, _video: &str) -> anyhow::Result<()> {
        anyhow::bail!("Saving playlists is unavailable from this backend")
    }
    async fn search(
        &self,
        q: &str,
        filters: &SearchFilters,
        token: Option<&str>,
    ) -> anyhow::Result<FeedPage>;
    async fn search_options(
        &self,
        q: &str,
        options: &crate::search::Options,
        token: Option<&str>,
    ) -> anyhow::Result<FeedPage> {
        if options.params().is_some() {
            anyhow::bail!("Server search filters require the InnerTube backend");
        }
        self.search(q, &SearchFilters::default(), token).await
    }
    async fn suggest(&self, q: &str) -> anyhow::Result<Vec<String>>;
    async fn watch(&self, video_id: &str) -> anyhow::Result<WatchData>;
    /// Lightweight card metadata; never resolves playback or fetches comments/votes.
    async fn video_metadata(&self, _video_id: &str) -> anyhow::Result<models::VideoCard> {
        anyhow::bail!("Card metadata is unavailable from this backend")
    }
    async fn channel(&self, id: &str, tab: ChannelTab) -> anyhow::Result<FeedPage>;
    async fn channel_page(
        &self,
        _id: &str,
        _params: Option<&str>,
    ) -> anyhow::Result<models::ChannelPage> {
        anyhow::bail!("Channel details are unavailable from this backend")
    }
    async fn channel_details(&self, _id: &str) -> anyhow::Result<models::ChannelDetails> {
        anyhow::bail!("Channel header details are unavailable from this backend")
    }

    async fn live_chat(&self, token: &str) -> anyhow::Result<ChatBatch>;
    async fn mark_watched(&self, id: &str) -> anyhow::Result<()>;
    async fn ping_playback(&self, _id: &str, _cpn: &str) -> anyhow::Result<()> {
        Ok(())
    }
    async fn ping_watchtime(
        &self,
        _id: &str,
        _cpn: &str,
        _st: f64,
        _et: f64,
        _cmt: f64,
        _is_final: bool,
    ) -> anyhow::Result<()> {
        Ok(())
    }
    async fn account_info(&self) -> anyhow::Result<(String, String)> {
        anyhow::bail!("Account info not supported by this backend")
    }
    async fn like_video(&self, _video_id: &str) -> anyhow::Result<bool> {
        anyhow::bail!("Like not supported by this backend")
    }
    async fn dislike_video(&self, _video_id: &str) -> anyhow::Result<bool> {
        anyhow::bail!("Dislike not supported by this backend")
    }
    async fn remove_rating(&self, _video_id: &str) -> anyhow::Result<()> {
        anyhow::bail!("Remove rating not supported by this backend")
    }
    async fn remove_dislike(&self, _video_id: &str) -> anyhow::Result<()> {
        anyhow::bail!("Remove dislike not supported by this backend")
    }
    async fn subscribe_channel(&self, _channel_id: &str) -> anyhow::Result<()> {
        anyhow::bail!("Subscribe not supported by this backend")
    }
    async fn unsubscribe_channel(&self, _channel_id: &str) -> anyhow::Result<()> {
        anyhow::bail!("Unsubscribe not supported by this backend")
    }
    async fn fetch_ryd_votes(&self, _video_id: &str) -> anyhow::Result<(u64, u64, f64)> {
        anyhow::bail!("RYD not supported by this backend")
    }
    async fn comment_action(&self, _action: &str) -> anyhow::Result<()> {
        anyhow::bail!("Comment reactions are unavailable from this client")
    }
    /// Toggle a comment reaction from the comment detail continuation. Current
    /// YouTube TV list rows intentionally omit the mutation token; the focused
    /// detail response contains the authoritative toggle endpoint.
    async fn react_comment(&self, _detail_token: &str, _dislike: bool) -> anyhow::Result<()> {
        anyhow::bail!("Comment reactions are unavailable from this client")
    }
    async fn create_comment(
        &self,
        _video_id: &str,
        _text: &str,
    ) -> anyhow::Result<Option<CommentItem>> {
        anyhow::bail!("Comment posting is unavailable from this client")
    }
    async fn create_reply(
        &self,
        _video_id: &str,
        _parent_id: &str,
        _text: &str,
    ) -> anyhow::Result<Option<CommentItem>> {
        anyhow::bail!("Comment replies are unavailable from this client")
    }
    async fn delete_comment(&self, _video_id: &str, _comment_id: &str) -> anyhow::Result<()> {
        anyhow::bail!("Comment deletion is unavailable from this client")
    }
    async fn fetch_comments(&self, _continuation: &str) -> anyhow::Result<CommentsBatch> {
        anyhow::bail!("Comments not supported by this backend")
    }
}

pub struct BackendChain {
    backends: Vec<Box<dyn Backend>>,
}

impl BackendChain {
    pub fn new(backends: Vec<Box<dyn Backend>>) -> Self {
        Self { backends }
    }
}

#[async_trait]
impl Backend for BackendChain {
    fn is_anonymous(&self) -> bool {
        self.backends.first().is_none_or(|b| b.is_anonymous())
    }
    async fn subscribed_channels(&self, token: Option<&str>) -> anyhow::Result<FeedPage> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No OAuth backend"))?
            .subscribed_channels(token)
            .await
    }
    async fn remove_from_playlist(&self, p: &str, v: &str) -> anyhow::Result<()> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No OAuth backend"))?
            .remove_from_playlist(p, v)
            .await
    }
    async fn remove_from_history(&self, v: &str) -> anyhow::Result<()> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No OAuth backend"))?
            .remove_from_history(v)
            .await
    }
    fn can_remove_history(&self, v: &str) -> bool {
        self.backends
            .first()
            .is_some_and(|b| b.can_remove_history(v))
    }
    async fn home(&self, chip_token: Option<&str>) -> anyhow::Result<FeedPage> {
        let mut last_err = anyhow::anyhow!("No backends configured");
        let mut empty_res = None;
        for b in &self.backends {
            match b.home(chip_token).await {
                Ok(res) if !res.items.is_empty() => return Ok(res),
                Ok(res) => empty_res = Some(res),
                Err(e) if e.is::<crate::accounts::AccountCancelled>() => return Err(e),
                Err(e) => last_err = e,
            }
        }
        empty_res.map(Ok).unwrap_or(Err(last_err))
    }

    async fn home_category(&self, category: models::HomeCategory) -> anyhow::Result<FeedPage> {
        let mut error = anyhow::anyhow!("This YouTube section is unavailable");
        for backend in &self.backends {
            match backend.home_category(category).await {
                Ok(page) if !page.items.is_empty() => return Ok(page),
                Err(e) if e.is::<crate::accounts::AccountCancelled>() => return Err(e),
                Err(e) => error = e,
                _ => {}
            }
        }
        Err(error)
    }

    async fn continue_feed(&self, token: &str) -> anyhow::Result<FeedPage> {
        if let Some(token) = token.strip_prefix("yute:channels:") {
            return self.subscribed_channels(Some(token)).await;
        }
        if token.starts_with("yute:account:") {
            return self
                .backends
                .first()
                .ok_or_else(|| anyhow::anyhow!("No backend"))?
                .continue_feed(token)
                .await;
        }
        let mut last_err = anyhow::anyhow!("No backends configured");
        for b in &self.backends {
            match b.continue_feed(token).await {
                Ok(res) => return Ok(res),
                Err(e) if e.is::<crate::accounts::AccountCancelled>() => return Err(e),
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    async fn subscriptions(&self) -> anyhow::Result<FeedPage> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No backend"))?
            .subscriptions()
            .await
    }

    async fn history(&self) -> anyhow::Result<FeedPage> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No backend"))?
            .history()
            .await
    }

    async fn watch_later(&self) -> anyhow::Result<FeedPage> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No backend"))?
            .watch_later()
            .await
    }

    async fn playlist_membership(&self, playlist: &str, video: &str) -> anyhow::Result<bool> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No backend"))?
            .playlist_membership(playlist, video)
            .await
    }
    async fn playlist_destinations(&self, video: &str) -> anyhow::Result<FeedPage> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No backend"))?
            .playlist_destinations(video)
            .await
    }
    async fn save_to_playlist(&self, playlist: &str, video: &str) -> anyhow::Result<()> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No backend"))?
            .save_to_playlist(playlist, video)
            .await
    }
    async fn playlists(&self) -> anyhow::Result<FeedPage> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No backend"))?
            .playlists()
            .await
    }

    async fn playlist(&self, id: &str) -> anyhow::Result<FeedPage> {
        if !self.is_anonymous() || matches!(id, "LL" | "WL" | "VLLL" | "VLWL") {
            return self
                .backends
                .first()
                .ok_or_else(|| anyhow::anyhow!("No backend"))?
                .playlist(id)
                .await;
        }
        let mut last_err = anyhow::anyhow!("No backends configured");
        let mut empty_res = None;
        for b in &self.backends {
            match b.playlist(id).await {
                Ok(res) if !res.items.is_empty() => return Ok(res),
                Ok(res) => empty_res = Some(res),
                Err(e) if e.is::<crate::accounts::AccountCancelled>() => return Err(e),
                Err(e) => last_err = e,
            }
        }
        empty_res.map(Ok).unwrap_or(Err(last_err))
    }

    async fn search(
        &self,
        q: &str,
        filters: &SearchFilters,
        token: Option<&str>,
    ) -> anyhow::Result<FeedPage> {
        let mut last_err = anyhow::anyhow!("No backends configured");
        let mut empty_res = None;
        for b in &self.backends {
            match b.search(q, filters, token).await {
                Ok(res) if !res.items.is_empty() => return Ok(res),
                Ok(res) => empty_res = Some(res),
                Err(e) if e.is::<crate::accounts::AccountCancelled>() => return Err(e),
                Err(e) => last_err = e,
            }
        }
        empty_res.map(Ok).unwrap_or(Err(last_err))
    }

    async fn search_options(
        &self,
        q: &str,
        options: &crate::search::Options,
        token: Option<&str>,
    ) -> anyhow::Result<FeedPage> {
        let mut error = anyhow::anyhow!("No search backend configured");
        for backend in &self.backends {
            match backend.search_options(q, options, token).await {
                Ok(page) => return Ok(page),
                Err(e) => error = e,
            }
        }
        Err(error)
    }

    async fn suggest(&self, q: &str) -> anyhow::Result<Vec<String>> {
        for b in &self.backends {
            if let Ok(res) = b.suggest(q).await {
                return Ok(res);
            }
        }
        Ok(Vec::new())
    }

    async fn video_metadata(&self, video_id: &str) -> anyhow::Result<models::VideoCard> {
        for backend in &self.backends {
            if let Ok(video) = backend.video_metadata(video_id).await {
                return Ok(video);
            }
        }
        anyhow::bail!("Card metadata is unavailable")
    }

    async fn watch(&self, video_id: &str) -> anyhow::Result<WatchData> {
        let mut last_err = anyhow::anyhow!("No backends configured");
        for b in &self.backends {
            match b.watch(video_id).await {
                Ok(res) => return Ok(res),
                Err(e) if e.is::<crate::accounts::AccountCancelled>() => return Err(e),
                Err(e) if e.is::<MembersOnlyVideo>() => return Err(e),
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    async fn channel(&self, id: &str, tab: ChannelTab) -> anyhow::Result<FeedPage> {
        let mut last_err = anyhow::anyhow!("No backends configured");
        for b in &self.backends {
            match b.channel(id, tab).await {
                Ok(res) => return Ok(res),
                Err(e) if e.is::<crate::accounts::AccountCancelled>() => return Err(e),
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    async fn channel_page(
        &self,
        id: &str,
        params: Option<&str>,
    ) -> anyhow::Result<models::ChannelPage> {
        let mut error = anyhow::anyhow!("No channel backend configured");
        for backend in &self.backends {
            match backend.channel_page(id, params).await {
                Ok(page) => return Ok(page),
                Err(e) if e.is::<crate::accounts::AccountCancelled>() => return Err(e),
                Err(e) => error = e,
            }
        }
        Err(error)
    }

    async fn channel_details(&self, id: &str) -> anyhow::Result<models::ChannelDetails> {
        let mut error = anyhow::anyhow!("No channel header backend configured");
        for backend in &self.backends {
            match backend.channel_details(id).await {
                Ok(details) => return Ok(details),
                Err(e) if e.is::<crate::accounts::AccountCancelled>() => return Err(e),
                Err(e) => error = e,
            }
        }
        Err(error)
    }

    async fn live_chat(&self, token: &str) -> anyhow::Result<ChatBatch> {
        let mut last_err = anyhow::anyhow!("No backends configured");
        for b in &self.backends {
            match b.live_chat(token).await {
                Ok(res) => return Ok(res),
                Err(e) if e.is::<crate::accounts::AccountCancelled>() => return Err(e),
                Err(e) => last_err = e,
            }
        }
        Err(last_err)
    }

    async fn mark_watched(&self, id: &str) -> anyhow::Result<()> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No OAuth backend configured"))?
            .mark_watched(id)
            .await
    }

    async fn ping_playback(&self, id: &str, cpn: &str) -> anyhow::Result<()> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No OAuth backend configured"))?
            .ping_playback(id, cpn)
            .await
    }

    async fn ping_watchtime(
        &self,
        id: &str,
        cpn: &str,
        st: f64,
        et: f64,
        cmt: f64,
        is_final: bool,
    ) -> anyhow::Result<()> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No OAuth backend configured"))?
            .ping_watchtime(id, cpn, st, et, cmt, is_final)
            .await
    }

    async fn account_info(&self) -> anyhow::Result<(String, String)> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No OAuth backend configured"))?
            .account_info()
            .await
    }

    async fn like_video(&self, video_id: &str) -> anyhow::Result<bool> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No OAuth backend configured"))?
            .like_video(video_id)
            .await
    }

    async fn dislike_video(&self, video_id: &str) -> anyhow::Result<bool> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No OAuth backend configured"))?
            .dislike_video(video_id)
            .await
    }

    async fn remove_rating(&self, video_id: &str) -> anyhow::Result<()> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No OAuth backend configured"))?
            .remove_rating(video_id)
            .await
    }
    async fn remove_dislike(&self, video_id: &str) -> anyhow::Result<()> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No OAuth backend configured"))?
            .remove_dislike(video_id)
            .await
    }

    async fn subscribe_channel(&self, channel_id: &str) -> anyhow::Result<()> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No OAuth backend configured"))?
            .subscribe_channel(channel_id)
            .await
    }

    async fn unsubscribe_channel(&self, channel_id: &str) -> anyhow::Result<()> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No OAuth backend configured"))?
            .unsubscribe_channel(channel_id)
            .await
    }

    async fn fetch_ryd_votes(&self, video_id: &str) -> anyhow::Result<(u64, u64, f64)> {
        for b in &self.backends {
            if let Ok(res) = b.fetch_ryd_votes(video_id).await {
                return Ok(res);
            }
        }
        anyhow::bail!("Failed to fetch RYD votes")
    }

    async fn comment_action(&self, action: &str) -> anyhow::Result<()> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No OAuth backend configured"))?
            .comment_action(action)
            .await
    }

    async fn react_comment(&self, detail_token: &str, dislike: bool) -> anyhow::Result<()> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No OAuth backend configured"))?
            .react_comment(detail_token, dislike)
            .await
    }

    async fn create_comment(
        &self,
        video_id: &str,
        text: &str,
    ) -> anyhow::Result<Option<CommentItem>> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No OAuth backend configured"))?
            .create_comment(video_id, text)
            .await
    }

    async fn create_reply(
        &self,
        video_id: &str,
        parent_id: &str,
        text: &str,
    ) -> anyhow::Result<Option<CommentItem>> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No OAuth backend configured"))?
            .create_reply(video_id, parent_id, text)
            .await
    }

    async fn delete_comment(&self, video_id: &str, comment_id: &str) -> anyhow::Result<()> {
        self.backends
            .first()
            .ok_or_else(|| anyhow::anyhow!("No OAuth backend configured"))?
            .delete_comment(video_id, comment_id)
            .await
    }

    async fn fetch_comments(&self, continuation: &str) -> anyhow::Result<CommentsBatch> {
        for b in &self.backends {
            if let Ok(res) = b.fetch_comments(continuation).await {
                return Ok(res);
            }
        }
        anyhow::bail!("Failed to fetch comments")
    }
}
