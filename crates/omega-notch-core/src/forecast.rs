//! When a limit runs out if usage keeps its recent pace, and whether that
//! comes before the window resets.
//!
//! A straight line through the last while of official readings, kept in
//! memory only. It says nothing without enough of them, and looks only a few
//! hours ahead: an hour's burst says little about the rest of a week.

use std::collections::HashMap;

use chrono::{DateTime, Duration, Utc};

use crate::protocol::{LimitForecast, ProviderId, ReadingStatus, UsageReading, UsageWindow};

/// The pace is taken over this much time, idle minutes included.
const LOOKBACK_MINS: i64 = 45;
/// Under this much time or climb the pace is a guess: percentages often come
/// rounded to whole points.
const MIN_SPAN_MINS: i64 = 10;
const MIN_RISE: f64 = 3.0;
const HORIZON_HOURS: i64 = 5;
/// Running out this close to the reset is no news.
const MIN_LEAD_MINS: i64 = 10;
/// The alert waits until it is this near and this much is gone.
const ALERT_WITHIN_MINS: i64 = 60;
const ALERT_FROM_PCT: f64 = 50.0;
/// Vendors recompute the reset, so it wobbles without a new window.
const RESET_WOBBLE_MINS: i64 = 5;

type Key = (ProviderId, String);

struct Track {
    resets_at: DateTime<Utc>,
    samples: Vec<(DateTime<Utc>, f64)>,
    alerted: bool,
}

#[derive(Default)]
pub struct Forecasts {
    tracks: HashMap<Key, Track>,
    current: Vec<LimitForecast>,
}

/// What one reading changed.
#[derive(Default)]
pub struct Followed {
    pub changed: bool,
    pub alert: Option<LimitForecast>,
}

impl Forecasts {
    pub fn current(&self) -> Vec<LimitForecast> {
        self.current.clone()
    }

    /// Follows one reading. One without fresh numbers clears its provider's
    /// forecasts but keeps the samples for when it is back.
    pub fn follow(&mut self, reading: &UsageReading) -> Followed {
        let mut next = Vec::new();
        let mut alert: Option<LimitForecast> = None;
        if reading.status == ReadingStatus::Ok {
            for window in &reading.windows {
                let Some((forecast, news)) = self.follow_window(reading, window) else {
                    continue;
                };
                if news
                    && alert
                        .as_ref()
                        .is_none_or(|a| forecast.runs_out_at < a.runs_out_at)
                {
                    alert = Some(forecast.clone());
                }
                next.push(forecast);
            }
        }
        let same = self
            .current
            .iter()
            .filter(|f| f.provider == reading.provider)
            .eq(next.iter());
        if !same {
            self.current.retain(|f| f.provider != reading.provider);
            self.current.extend(next);
        }
        Followed {
            changed: !same,
            alert,
        }
    }

    /// The window's forecast, and whether it is worth an alert now.
    fn follow_window(
        &mut self,
        reading: &UsageReading,
        window: &UsageWindow,
    ) -> Option<(LimitForecast, bool)> {
        let key = (reading.provider.clone(), window.label.clone());
        let Some(resets_at) = window.resets_at else {
            self.tracks.remove(&key);
            return None;
        };
        let now = reading.fetched_at;
        let pct = window.used_pct;
        let track = self.tracks.entry(key).or_insert_with(|| Track {
            resets_at,
            samples: Vec::new(),
            alerted: false,
        });
        let last = track.samples.last().copied();
        if (resets_at - track.resets_at).abs() > Duration::minutes(RESET_WOBBLE_MINS)
            || last.is_some_and(|(_, before)| pct < before - 1.0)
        {
            // A new window, or part of a rolling one freed up.
            let new_window = pct < ALERT_FROM_PCT;
            track.samples.clear();
            track.alerted &= !new_window;
        }
        track.resets_at = resets_at;
        // The same reading again, served from the cache, is no new sample.
        if track.samples.last().is_none_or(|(at, _)| *at < now) {
            track.samples.push((now, pct));
        }
        track
            .samples
            .retain(|(at, _)| now - *at <= Duration::minutes(LOOKBACK_MINS));

        let runs_out_at = runs_out(&track.samples)?;
        if runs_out_at > resets_at - Duration::minutes(MIN_LEAD_MINS)
            || runs_out_at > now + Duration::hours(HORIZON_HOURS)
        {
            return None;
        }
        let news = !track.alerted
            && pct >= ALERT_FROM_PCT
            && runs_out_at <= now + Duration::minutes(ALERT_WITHIN_MINS);
        track.alerted |= news;
        Some((
            LimitForecast {
                provider: reading.provider.clone(),
                display_name: reading.display_name.clone(),
                label: window.label.clone(),
                runs_out_at,
                resets_at,
            },
            news,
        ))
    }
}

/// When the line through the first and last samples reaches 100%.
fn runs_out(samples: &[(DateTime<Utc>, f64)]) -> Option<DateTime<Utc>> {
    let (from, start) = *samples.first()?;
    let (to, end) = *samples.last()?;
    let span = to - from;
    let rise = end - start;
    if span < Duration::minutes(MIN_SPAN_MINS) || rise < MIN_RISE || end >= 100.0 {
        return None;
    }
    let left = (100.0 - end) / rise * span.num_seconds() as f64;
    // A whole minute: it is an estimate, and this keeps it from flickering.
    let at = to + Duration::try_seconds(left as i64)?;
    DateTime::from_timestamp(at.timestamp() / 60 * 60, 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::Fidelity;

    fn start() -> DateTime<Utc> {
        DateTime::from_timestamp(1_800_000_000, 0).unwrap()
    }

    fn reading(min: i64, pct: f64, resets_min: i64) -> UsageReading {
        UsageReading {
            provider: ProviderId::ClaudeCode,
            display_name: "Claude Code".into(),
            fidelity: Fidelity::Official,
            status: ReadingStatus::Ok,
            windows: vec![UsageWindow {
                label: "Current session".into(),
                used_pct: pct,
                resets_at: Some(start() + Duration::minutes(resets_min)),
            }],
            fetched_at: start() + Duration::minutes(min),
            message: None,
        }
    }

    /// Minutes from the start until it runs out, after these (minute, pct).
    fn after(points: &[(i64, f64)], resets_min: i64) -> Option<i64> {
        let mut forecasts = Forecasts::default();
        for (min, pct) in points {
            forecasts.follow(&reading(*min, *pct, resets_min));
        }
        let current = forecasts.current();
        current
            .first()
            .map(|f| (f.runs_out_at - start()).num_minutes())
    }

    #[test]
    fn a_steady_climb_is_carried_on_to_the_limit() {
        // 1 point a minute: 40 left at minute 20.
        assert_eq!(after(&[(0, 40.0), (10, 50.0), (20, 60.0)], 200), Some(60));
    }

    #[test]
    fn it_says_nothing_without_enough_to_go_on() {
        assert_eq!(after(&[(0, 60.0)], 200), None);
        assert_eq!(after(&[(0, 40.0), (5, 60.0)], 200), None);
        assert_eq!(after(&[(0, 60.0), (20, 62.0)], 900), None);
        assert_eq!(after(&[(0, 80.0), (20, 100.0)], 200), None);
    }

    #[test]
    fn only_running_out_before_the_reset_and_soon_counts() {
        assert_eq!(after(&[(0, 40.0), (20, 60.0)], 65), None);
        // 10 h away in a weekly window.
        assert_eq!(after(&[(0, 10.0), (30, 14.5)], 9000), None);
    }

    #[test]
    fn a_pause_slows_the_pace_and_then_clears_it() {
        let busy = [(0, 40.0), (20, 60.0)];
        let paused = [(0, 40.0), (20, 60.0), (40, 60.0)];
        assert!(after(&paused, 400) > after(&busy, 400));
        assert_eq!(after(&[(0, 40.0), (20, 60.0), (66, 60.0)], 400), None);
    }

    #[test]
    fn a_new_window_starts_over() {
        assert_eq!(after(&[(0, 40.0), (20, 60.0), (21, 2.0)], 400), None);
    }

    #[test]
    fn the_alert_comes_once_per_window_when_it_is_near() {
        let mut forecasts = Forecasts::default();
        let mut alerts =
            |min, pct, resets| forecasts.follow(&reading(min, pct, resets)).alert.is_some();
        assert!(!alerts(0, 20.0, 300));
        // Runs out in 70 min, and under half is gone.
        assert!(!alerts(20, 40.0, 300));
        assert!(alerts(40, 60.0, 300));
        assert!(!alerts(45, 65.0, 300));
        // The next window.
        assert!(!alerts(301, 1.0, 600));
        assert!(alerts(331, 60.0, 600));
    }

    #[test]
    fn an_old_reading_clears_the_forecast_and_a_repeat_changes_nothing() {
        let mut forecasts = Forecasts::default();
        forecasts.follow(&reading(0, 40.0, 300));
        assert!(forecasts.follow(&reading(20, 60.0, 300)).changed);
        assert!(!forecasts.follow(&reading(20, 60.0, 300)).changed);
        let mut stale = reading(20, 60.0, 300);
        stale.status = ReadingStatus::Stale;
        assert!(forecasts.follow(&stale).changed);
        assert!(forecasts.current().is_empty());
    }
}
