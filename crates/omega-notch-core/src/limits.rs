//! Usage limit alerts: one when a provider's tightest window passes 80%, one
//! when it reaches 100%.
//!
//! Each provider keeps the highest threshold already announced. It comes back
//! down, and so can be announced again, only once usage falls 10 points below
//! it: a window that resets, or a rolling one that frees up. Usage hovering
//! around a threshold announces it once. The first reading of a run sets the
//! starting point without an alert, so restarting the engine at 85% says
//! nothing new.
//!
//! A limit that ran out is also announced once it is back: when the tightest
//! window has room again, so the tool can be used. That one does count from
//! the first reading, so a limit that ran out before a restart is not lost.

use std::collections::HashMap;

use crate::protocol::{LimitAlert, ProviderId, ReadingStatus, UsageReading};

/// The thresholds, lowest first.
pub const THRESHOLDS: [u8; 2] = [80, 100];

/// How far below an announced threshold usage must fall before it can be
/// announced again.
const REARM_POINTS: f64 = 10.0;

/// What one reading has to announce.
#[derive(Debug, PartialEq)]
pub enum LimitChange {
    Reached(LimitAlert),
    /// A limit that had run out has room again.
    Back(LimitAlert),
}

#[derive(Default)]
pub struct LimitWatch {
    announced: HashMap<ProviderId, u8>,
    /// The window that ran out, by name, until there is room again.
    spent: HashMap<ProviderId, String>,
}

impl LimitWatch {
    /// Follows one reading; returns what it has to announce, if anything.
    /// Readings without fresh numbers (stale, failed, signed out) are
    /// skipped and leave the state as it was.
    pub fn check(&mut self, reading: &UsageReading) -> Option<LimitChange> {
        if reading.status != ReadingStatus::Ok {
            return None;
        }
        let window = reading.tightest_window()?;
        let pct = window.used_pct;
        let reached = level(pct);
        let alert = |label: &str, threshold| LimitAlert {
            provider: reading.provider.clone(),
            display_name: reading.display_name.clone(),
            label: label.to_string(),
            used_pct: pct,
            threshold,
            resets_at: window.resets_at,
        };

        let mut back = None;
        if pct >= 100.0 {
            self.spent
                .insert(reading.provider.clone(), window.label.clone());
        } else if pct < 100.0 - REARM_POINTS {
            back = self
                .spent
                .remove(&reading.provider)
                .map(|label| LimitChange::Back(alert(&label, 100)));
        }

        let Some(announced) = self.announced.get_mut(&reading.provider) else {
            self.announced.insert(reading.provider.clone(), reached);
            return back;
        };
        while *announced > 0 && pct < f64::from(*announced) - REARM_POINTS {
            *announced = below(*announced);
        }
        if reached <= *announced {
            return back;
        }
        *announced = reached;
        Some(LimitChange::Reached(alert(&window.label, reached)))
    }
}

/// The highest threshold `pct` has reached, or 0.
fn level(pct: f64) -> u8 {
    THRESHOLDS
        .iter()
        .rev()
        .copied()
        .find(|t| pct >= f64::from(*t))
        .unwrap_or(0)
}

/// The threshold under `threshold`, or 0.
fn below(threshold: u8) -> u8 {
    THRESHOLDS
        .iter()
        .rev()
        .copied()
        .find(|t| *t < threshold)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Fidelity, UsageWindow};
    use chrono::Utc;

    fn reading(pct: f64) -> UsageReading {
        reading_as(ProviderId::ClaudeCode, pct, ReadingStatus::Ok)
    }

    fn reading_as(provider: ProviderId, pct: f64, status: ReadingStatus) -> UsageReading {
        UsageReading {
            provider,
            display_name: "Claude Code".into(),
            fidelity: Fidelity::Official,
            status,
            windows: vec![UsageWindow {
                label: "Current session".into(),
                used_pct: pct,
                resets_at: None,
            }],
            fetched_at: Utc::now(),
            message: None,
        }
    }

    fn thresholds(watch: &mut LimitWatch, pcts: &[f64]) -> Vec<u8> {
        pcts.iter()
            .filter_map(|pct| match watch.check(&reading(*pct)) {
                Some(LimitChange::Reached(alert)) => Some(alert.threshold),
                _ => None,
            })
            .collect()
    }

    fn reached(change: Option<LimitChange>) -> LimitAlert {
        match change {
            Some(LimitChange::Reached(alert)) => alert,
            other => panic!("expected a threshold, got {other:?}"),
        }
    }

    /// The readings, by position, that announce a limit is back.
    fn backs(watch: &mut LimitWatch, pcts: &[f64]) -> Vec<usize> {
        (0..pcts.len())
            .filter(|i| matches!(watch.check(&reading(pcts[*i])), Some(LimitChange::Back(_))))
            .collect()
    }

    #[test]
    fn a_limit_that_ran_out_says_once_that_it_is_back() {
        let mut watch = LimitWatch::default();
        assert_eq!(
            backs(&mut watch, &[60.0, 100.0, 100.0, 2.0, 5.0, 100.0, 0.0]),
            vec![3, 6]
        );
        // Never ran out, or only just dipped under: nothing to say.
        assert!(backs(&mut LimitWatch::default(), &[95.0, 0.0]).is_empty());
        assert_eq!(
            backs(&mut LimitWatch::default(), &[100.0, 97.0, 100.0, 89.0]),
            vec![3]
        );
    }

    #[test]
    fn back_names_the_limit_that_ran_out_and_waits_for_every_window() {
        let two = |session: f64, week: f64| {
            let mut both = reading(session);
            both.windows.push(UsageWindow {
                label: "Weekly limit".into(),
                used_pct: week,
                resets_at: None,
            });
            both
        };
        let mut watch = LimitWatch::default();
        assert!(watch.check(&two(100.0, 60.0)).is_none());
        // The session resets, but the week has run out by then.
        assert!(!matches!(
            watch.check(&two(0.0, 100.0)),
            Some(LimitChange::Back(_))
        ));
        let Some(LimitChange::Back(alert)) = watch.check(&two(0.0, 1.0)) else {
            panic!("the week is back");
        };
        assert_eq!(alert.label, "Weekly limit");
        assert_eq!(alert.used_pct, 1.0);
    }

    #[test]
    fn announces_each_threshold_once_as_usage_climbs() {
        let mut watch = LimitWatch::default();
        assert_eq!(
            thresholds(&mut watch, &[40.0, 79.9, 80.0, 85.0, 99.0, 100.0, 100.0]),
            vec![80, 100]
        );
    }

    #[test]
    fn a_jump_past_both_announces_only_the_top_one() {
        let mut watch = LimitWatch::default();
        assert_eq!(thresholds(&mut watch, &[50.0, 100.0, 90.0]), vec![100]);
    }

    #[test]
    fn starting_above_a_threshold_says_nothing() {
        let mut watch = LimitWatch::default();
        assert_eq!(thresholds(&mut watch, &[85.0, 88.0, 100.0]), vec![100]);
    }

    #[test]
    fn hovering_around_a_threshold_announces_it_once() {
        let mut watch = LimitWatch::default();
        assert_eq!(
            thresholds(&mut watch, &[70.0, 80.5, 79.5, 80.2, 75.0, 81.0]),
            vec![80]
        );
    }

    #[test]
    fn a_new_window_announces_again() {
        let mut watch = LimitWatch::default();
        assert_eq!(
            thresholds(&mut watch, &[60.0, 100.0, 3.0, 82.0, 100.0]),
            vec![100, 80, 100]
        );
        // Freed up only to 85%: 100% can come again, 80% cannot.
        let mut rolling = LimitWatch::default();
        assert_eq!(
            thresholds(&mut rolling, &[60.0, 100.0, 85.0, 100.0]),
            vec![100, 100]
        );
    }

    #[test]
    fn stale_readings_and_other_providers_are_their_own() {
        let mut watch = LimitWatch::default();
        watch.check(&reading(50.0));
        let stale = reading_as(ProviderId::ClaudeCode, 95.0, ReadingStatus::Stale);
        assert!(watch.check(&stale).is_none());
        assert!(watch
            .check(&reading_as(ProviderId::Codex, 90.0, ReadingStatus::Ok))
            .is_none());
        let alert = reached(watch.check(&reading(95.0)));
        assert_eq!(alert.threshold, 80);
        assert_eq!(alert.label, "Current session");
        assert_eq!(alert.used_pct, 95.0);
    }

    #[test]
    fn tightest_window_drives_the_alert() {
        let mut watch = LimitWatch::default();
        let low = UsageReading {
            provider: ProviderId::ClaudeCode,
            display_name: "Claude Code".into(),
            fidelity: Fidelity::Official,
            status: ReadingStatus::Ok,
            windows: vec![
                UsageWindow {
                    label: "Current session".into(),
                    used_pct: 0.0,
                    resets_at: None,
                },
                UsageWindow {
                    label: "Weekly limit".into(),
                    used_pct: 50.0,
                    resets_at: None,
                },
            ],
            fetched_at: Utc::now(),
            message: None,
        };
        assert!(watch.check(&low).is_none());

        let high = UsageReading {
            windows: vec![
                UsageWindow {
                    label: "Current session".into(),
                    used_pct: 0.0,
                    resets_at: None,
                },
                UsageWindow {
                    label: "Weekly limit".into(),
                    used_pct: 97.0,
                    resets_at: None,
                },
            ],
            ..low.clone()
        };
        let alert = reached(watch.check(&high));
        assert_eq!(alert.threshold, 80);
        assert_eq!(alert.label, "Weekly limit");
        assert_eq!(alert.used_pct, 97.0);
    }
}
