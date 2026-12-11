//! Opt-in hysteresis; only changes the time horizon, never the configured byte caps.
use super::ipc::PlaybackStatus;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default)]
pub struct AdaptiveBuffer {
    media: Option<String>,
    ceiling: u16,
    target: u16,
    stable: u8,
    last: Option<Instant>,
}

impl AdaptiveBuffer {
    pub fn sample(
        &mut self,
        now: Instant,
        enabled: bool,
        media: &str,
        ceiling: u16,
        state: &PlaybackStatus,
    ) -> Option<u16> {
        let ceiling = ceiling.clamp(5, 120);
        if !enabled {
            let previous = self.media.take().is_some();
            *self = Self::default();
            return previous.then_some(ceiling);
        }
        if self.media.as_deref() != Some(media) || self.ceiling != ceiling {
            self.media = Some(media.to_owned());
            self.ceiling = ceiling;
            self.target = ceiling;
            self.stable = 0;
            self.last = Some(now);
            return Some(ceiling);
        }
        if state.paused
            || state.seeking
            || state.eof_reached
            || !state.file_loaded
            || state.stall_error
            || state.playback_error.is_some()
        {
            self.stable = 0;
            return None;
        }
        if state.paused_for_cache || state.cache_duration.is_finite() && state.cache_duration < 1.0
        {
            self.stable = 0;
            self.last = Some(now);
            if self.target != ceiling {
                self.target = ceiling;
                return Some(ceiling);
            }
            return None;
        }
        if self
            .last
            .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_secs(5))
        {
            return None;
        }
        self.last = Some(now);
        let bitrate = state.video_bitrate.unwrap_or(0.0) + state.audio_bitrate.unwrap_or(0.0);
        // When the horizon is full MPV intentionally throttles reads, so
        // measured input rate may be low or unavailable despite healthy playback.
        let target = f64::from(self.target);
        let ample_cache = state.cache_duration >= target * 0.9;
        let ample_throughput = bitrate.is_finite()
            && bitrate > 0.0
            && state
                .cache_speed
                .is_some_and(|speed| speed.is_finite() && speed * 8.0 >= bitrate * 1.5);
        let stable = state.cache_duration.is_finite()
            && state.cache_duration >= target * 0.6
            && (ample_cache || ample_throughput)
            && (state.duration <= 0.0 || state.duration - state.time_pos > f64::from(ceiling));
        self.stable = if stable {
            self.stable.saturating_add(1)
        } else {
            0
        };
        let minimum = (ceiling / 2).max(5);
        if self.stable >= 6 && self.target > minimum {
            self.target = minimum;
            self.stable = 0;
            return Some(minimum);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn full_cache_with_throttled_or_absent_rate_is_healthy() {
        let start = Instant::now();
        let mut p = AdaptiveBuffer::default();
        let mut s = PlaybackStatus {
            file_loaded: true,
            cache_duration: 20.0,
            video_bitrate: Some(4_000_000.0),
            duration: 300.0,
            ..Default::default()
        };
        assert_eq!(p.sample(start, true, "a", 20, &s), Some(20));
        for i in 1..=6 {
            s.cache_speed = if i % 2 == 0 { Some(1024.0) } else { None };
            s.time_pos = (i * 5) as f64;
            let result = p.sample(start + Duration::from_secs(i * 5), true, "a", 20, &s);
            assert_eq!(result, if i == 6 { Some(10) } else { None });
        }
        s.cache_duration = 0.5;
        assert_eq!(
            p.sample(start + Duration::from_secs(31), true, "a", 20, &s),
            Some(20)
        );
    }

    #[test]
    fn stable_reduces_only_after_hysteresis_and_stall_restores_ceiling() {
        let mut policy = AdaptiveBuffer::default();
        let start = Instant::now();
        let mut s = PlaybackStatus {
            file_loaded: true,
            cache_duration: 20.0,
            cache_speed: Some(2_000_000.0),
            video_bitrate: Some(4_000_000.0),
            duration: 300.0,
            ..Default::default()
        };
        assert_eq!(policy.sample(start, true, "a", 20, &s), Some(20));
        for i in 1..6 {
            assert_eq!(
                policy.sample(start + Duration::from_secs(i * 5), true, "a", 20, &s),
                None
            );
        }
        assert_eq!(
            policy.sample(start + Duration::from_secs(30), true, "a", 20, &s),
            Some(10)
        );
        s.paused_for_cache = true;
        assert_eq!(
            policy.sample(start + Duration::from_secs(31), true, "a", 20, &s),
            Some(20)
        );
        assert_eq!(
            policy.sample(start + Duration::from_secs(32), true, "b", 10, &s),
            Some(10)
        );
        assert_eq!(
            policy.sample(start + Duration::from_secs(33), false, "b", 10, &s),
            Some(10)
        );
        assert_eq!(
            policy.sample(start + Duration::from_secs(34), false, "b", 10, &s),
            None
        );
    }
}
