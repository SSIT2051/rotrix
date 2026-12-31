//! Port of Motrix `src/core/speed-limit/effective-limits.ts`.
//!
//! A cap of 0 means "unlimited"; [`min_cap`] returns the smallest non-zero
//! value, or 0 when every value is unlimited.

use crate::settings::{SpeedLimitProfile, SpeedLimitSchedule, SpeedLimitSettings};

pub fn min_cap(values: &[u64]) -> u64 {
    let mut min = 0u64;
    for &v in values {
        if v == 0 {
            continue;
        }
        if min == 0 || v < min {
            min = v;
        }
    }
    min
}

/// `toMinutes` on `HH:MM`. Invalid input yields 0, matching JS `Number('x')`.
fn to_minutes(hhmm: &str) -> u32 {
    let mut parts = hhmm.split(':');
    let h: u32 = parts.next().unwrap_or("").parse().unwrap_or(0);
    let m: u32 = parts.next().unwrap_or("").parse().unwrap_or(0);
    h * 60 + m
}

#[derive(Debug, Clone, Copy)]
pub struct LocalTime {
    /// 0 = Sunday, matching JS `Date.getDay()`.
    pub weekday: u8,
    pub hour: u32,
    pub minute: u32,
}

impl LocalTime {
    fn cur_minutes(self) -> u32 {
        self.hour * 60 + self.minute
    }
}

pub fn within_window(now: LocalTime, schedule: &SpeedLimitSchedule) -> bool {
    if !schedule.days.is_empty() && !schedule.days.contains(&now.weekday) {
        return false;
    }
    let cur = now.cur_minutes();
    let from = to_minutes(&schedule.from);
    let to = to_minutes(&schedule.to);
    if from == to {
        return false;
    }
    if from < to {
        cur >= from && cur < to
    } else {
        cur >= from || cur < to
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LimitContext {
    pub now: LocalTime,
    pub video_app_running: bool,
}

pub fn compute_effective_limits(s: &SpeedLimitSettings, ctx: LimitContext) -> SpeedLimitProfile {
    if s.turtle == "off" {
        return s.base.clone();
    }
    let low_speed = SpeedLimitProfile {
        download: if s.alt.download > 0 {
            s.alt.download
        } else {
            s.base.download
        },
        upload: if s.alt.upload > 0 {
            s.alt.upload
        } else {
            s.base.upload
        },
    };
    if s.turtle == "on" {
        return low_speed;
    }
    let auto = &s.auto;
    let alt_active = (auto.schedule.enabled && within_window(ctx.now, &auto.schedule))
        || (auto.video_app.enabled && ctx.video_app_running);
    let selected = if alt_active { &low_speed } else { &s.base };
    let mut downs = vec![selected.download];
    let mut ups = vec![selected.upload];
    if auto.adaptive.enabled {
        downs.push(
            (auto.adaptive.link_down as u128 * auto.adaptive.headroom_percent as u128 / 100) as u64,
        );
        ups.push(
            (auto.adaptive.link_up as u128 * auto.adaptive.headroom_percent as u128 / 100) as u64,
        );
    }
    SpeedLimitProfile {
        download: min_cap(&downs),
        upload: min_cap(&ups),
    }
}

/// Wall-clock helper: local weekday and time without pulling a timezone
/// database. Uses the process's local offset via `chrono::Local`.
pub fn local_now() -> LocalTime {
    use chrono::{Datelike, Local, Timelike};
    let now = Local::now();
    LocalTime {
        weekday: now.weekday().num_days_from_sunday() as u8,
        hour: now.hour(),
        minute: now.minute(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::SpeedLimitSettings;

    fn at(weekday: u8, hour: u32, minute: u32) -> LocalTime {
        LocalTime {
            weekday,
            hour,
            minute,
        }
    }

    #[test]
    fn min_cap_ignores_unlimited() {
        assert_eq!(min_cap(&[0, 0]), 0);
        assert_eq!(min_cap(&[0, 500, 300]), 300);
        assert_eq!(min_cap(&[]), 0);
    }

    #[test]
    fn window_handles_same_day_and_midnight_wrap() {
        let mut schedule = SpeedLimitSchedule {
            enabled: true,
            from: "09:00".into(),
            to: "17:00".into(),
            days: vec![],
        };
        assert!(within_window(at(3, 12, 0), &schedule));
        assert!(!within_window(at(3, 8, 59), &schedule));
        assert!(!within_window(at(3, 17, 0), &schedule));

        schedule.from = "23:00".into();
        schedule.to = "07:00".into();
        assert!(within_window(at(3, 23, 30), &schedule));
        assert!(within_window(at(3, 2, 0), &schedule));
        assert!(!within_window(at(3, 12, 0), &schedule));

        schedule.from = "07:00".into();
        schedule.to = "07:00".into();
        assert!(!within_window(at(3, 7, 0), &schedule));
    }

    #[test]
    fn day_filter_applies() {
        let schedule = SpeedLimitSchedule {
            enabled: true,
            from: "00:00".into(),
            to: "23:59".into(),
            days: vec![1, 2],
        };
        assert!(within_window(at(1, 10, 0), &schedule));
        assert!(!within_window(at(0, 10, 0), &schedule));
    }

    #[test]
    fn turtle_profiles() {
        let mut s = SpeedLimitSettings {
            base: SpeedLimitProfile {
                download: 0,
                upload: 0,
            },
            alt: SpeedLimitProfile {
                download: 512 * 1024,
                upload: 64 * 1024,
            },
            turtle: "off".into(),
            ..Default::default()
        };
        assert_eq!(
            compute_effective_limits(
                &s,
                LimitContext {
                    now: at(3, 12, 0),
                    video_app_running: false
                }
            )
            .download,
            0
        );

        s.turtle = "on".into();
        let limits = compute_effective_limits(
            &s,
            LimitContext {
                now: at(3, 12, 0),
                video_app_running: false,
            },
        );
        assert_eq!(limits.download, 512 * 1024);
        assert_eq!(limits.upload, 64 * 1024);

        // Empty low-speed fields inherit the standard limit, even when the
        // standard limit is higher (0 = unlimited wins as "inherit").
        s.turtle = "on".into();
        s.base = SpeedLimitProfile {
            download: 9_000,
            upload: 700,
        };
        s.alt = SpeedLimitProfile {
            download: 0,
            upload: 0,
        };
        let limits = compute_effective_limits(
            &s,
            LimitContext {
                now: at(3, 12, 0),
                video_app_running: false,
            },
        );
        assert_eq!(limits.download, 9_000);
        assert_eq!(limits.upload, 700);
    }

    #[test]
    fn auto_selects_schedule_and_adaptive_caps() {
        let mut s = SpeedLimitSettings {
            turtle: "auto".into(),
            ..Default::default()
        };
        s.base = SpeedLimitProfile {
            download: 1_000_000,
            upload: 100_000,
        };
        s.alt = SpeedLimitProfile {
            download: 200_000,
            upload: 20_000,
        };
        s.auto.schedule.enabled = true;
        s.auto.schedule.from = "22:00".into();
        s.auto.schedule.to = "06:00".into();
        s.auto.adaptive.enabled = true;
        s.auto.adaptive.link_down = 500_000;
        s.auto.adaptive.link_up = 50_000;
        s.auto.adaptive.headroom_percent = 80;

        // Outside the window: base 1_000_000 vs adaptive 400_000 -> 400_000
        let day = compute_effective_limits(
            &s,
            LimitContext {
                now: at(3, 12, 0),
                video_app_running: false,
            },
        );
        assert_eq!(day.download, 400_000);
        assert_eq!(day.upload, 40_000);

        // Inside the window: alt 200_000 vs adaptive 400_000 -> 200_000
        let night = compute_effective_limits(
            &s,
            LimitContext {
                now: at(3, 23, 0),
                video_app_running: false,
            },
        );
        assert_eq!(night.download, 200_000);
        assert_eq!(night.upload, 20_000);
    }
}
