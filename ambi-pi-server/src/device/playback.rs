//! What a strip is doing right now (runtime only, never saved), including
//! the no-video fallback and auto-off timer for capture-following devices.

use serde::Serialize;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlaybackState {
    /// Following a capture source that has video.
    Syncing,
    /// Following a capture source that has no video: showing the device's
    /// `no_video` action (off, another source, or the last ambient source).
    NoVideoFallback,
    /// The fallback ran for `auto_off_after_secs`: dark until video returns.
    AutoOff,
    /// Showing a non-capture source (solid colour or animation).
    Source,
    /// Manual control (pixels set through the API / calibration).
    Manual,
}

pub struct PlaybackMachine {
    state: PlaybackState,
    since: Instant,
}

impl PlaybackMachine {
    pub fn new(now: Instant) -> Self {
        Self {
            state: PlaybackState::Source,
            since: now,
        }
    }

    pub fn state(&self) -> PlaybackState {
        self.state
    }

    pub fn since(&self) -> Instant {
        self.since
    }

    pub fn update(
        &mut self,
        now: Instant,
        manual: bool,
        selected_is_capture: bool,
        signal_live: bool,
        auto_off_after_secs: Option<u32>,
    ) -> PlaybackState {
        use PlaybackState::*;
        let next = if manual {
            Manual
        } else if !selected_is_capture {
            Source
        } else if signal_live {
            Syncing
        } else {
            match self.state {
                NoVideoFallback => match auto_off_after_secs {
                    Some(secs)
                        if now.saturating_duration_since(self.since)
                            >= Duration::from_secs(secs as u64) =>
                    {
                        AutoOff
                    }
                    _ => NoVideoFallback,
                },
                AutoOff => AutoOff,
                Syncing | Source | Manual => NoVideoFallback,
            }
        };
        if next != self.state {
            self.state = next;
            self.since = now;
        }
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PlaybackState::*;

    #[test]
    fn live_fallback_auto_off_live() {
        let t0 = Instant::now();
        let s = |n| t0 + Duration::from_secs(n);
        let mut m = PlaybackMachine::new(t0);
        let auto = Some(600);
        assert_eq!(m.update(s(0), false, true, true, auto), Syncing);
        assert_eq!(m.update(s(10), false, true, false, auto), NoVideoFallback);
        assert_eq!(m.since(), s(10));
        assert_eq!(m.update(s(609), false, true, false, auto), NoVideoFallback);
        assert_eq!(m.update(s(610), false, true, false, auto), AutoOff);
        assert_eq!(m.update(s(5000), false, true, false, auto), AutoOff);
        assert_eq!(m.update(s(5001), false, true, true, auto), Syncing);
        assert_eq!(m.since(), s(5001));
        // A new outage restarts the auto-off timer.
        assert_eq!(m.update(s(5002), false, true, false, auto), NoVideoFallback);
        assert_eq!(m.update(s(5601), false, true, false, auto), NoVideoFallback);
    }

    #[test]
    fn no_auto_off_without_timer_and_manual_or_source_override() {
        let t0 = Instant::now();
        let s = |n| t0 + Duration::from_secs(n);
        let mut m = PlaybackMachine::new(t0);
        assert_eq!(m.update(s(0), false, true, false, None), NoVideoFallback);
        assert_eq!(
            m.update(s(100_000), false, true, false, None),
            NoVideoFallback
        );
        assert_eq!(m.update(s(100_001), true, true, false, None), Manual);
        assert_eq!(m.update(s(100_002), false, false, false, None), Source);
        assert_eq!(m.update(s(100_003), false, true, true, None), Syncing);
    }
}
