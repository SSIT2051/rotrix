//! Calendar, clock and relative-time formatting shared by the routes.
//!
//! The original renderer formats with `Intl`, so the strings here follow what
//! `Intl.DateTimeFormat` and `Intl.RelativeTimeFormat` produce for `en-US`.
//! Other locales fall back to that wording until the CLDR tables are ported.

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

/// Civil date and time from Unix milliseconds.
pub(crate) fn date_time(millis: i64) -> (i64, u32, u32, u32, u32, u32) {
    let seconds = millis.div_euclid(1000);
    let (days, remainder) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (
        year,
        month,
        day,
        (remainder / 3600) as u32,
        ((remainder % 3600) / 60) as u32,
        (remainder % 60) as u32,
    )
}

/// The ISO value the original puts in `datetime`.
pub(crate) fn iso_stamp(millis: i64) -> String {
    let (year, month, day, hour, minute, second) = date_time(millis);
    format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{:03}Z",
        millis.rem_euclid(1000)
    )
}

/// Wall clock in Unix milliseconds, the reference for "today" labels.
pub(crate) fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or_default()
}

/// `8:40:16 PM`, the 12-hour clock `Intl.DateTimeFormat` prints for `en-US`.
pub(crate) fn clock(hour: u32, minute: u32, second: u32) -> String {
    let suffix = if hour < 12 { "AM" } else { "PM" };
    let hour = match hour % 12 {
        0 => 12,
        other => other,
    };
    format!("{hour}:{minute:02}:{second:02} {suffix}")
}

/// `month` as the short English name `Intl` uses.
pub(crate) fn month_name(month: u32) -> &'static str {
    MONTHS[(month - 1) as usize]
}

/// `1/1/2027, 8:41:07 PM`, what `Date#toLocaleString` prints for `en-US`.
pub(crate) fn local_stamp(millis: i64) -> String {
    let (year, month, day, hour, minute, second) = date_time(millis);
    format!("{month}/{day}/{year}, {}", clock(hour, minute, second))
}

/// `Jan 1, 2027, 8:40:16 PM GMT`, the tooltip text a task timestamp carries
/// (`detailed`, which adds the zone as a short offset).
pub(crate) fn detailed_stamp(millis: i64) -> String {
    let (year, month, day, hour, minute, second) = date_time(millis);
    format!(
        "{} {day}, {year}, {} GMT",
        month_name(month),
        clock(hour, minute, second)
    )
}

/// The local calendar day as a day number, so two timestamps can be compared
/// without carrying a timezone.
fn local_day(millis: i64) -> i64 {
    let (year, month, day, _, _, _) = date_time(millis);
    // Days since the Unix epoch for a civil date (`days_from_civil`).
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let yoe = year - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 } as i64;
    let doy = (153 * mp + 2) / 5 + day as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Rounded magnitude and unit, as `formatRelativeTime` picks them.
fn rounded(span: i64) -> (i64, Unit) {
    if span < MINUTE {
        return (0, Unit::Second);
    }
    let minutes = (span as f64 / MINUTE as f64).round() as i64;
    if minutes < 60 {
        return (minutes, Unit::Minute);
    }
    let hours = (span as f64 / HOUR as f64).round() as i64;
    if hours < 24 {
        return (hours, Unit::Hour);
    }
    ((span as f64 / DAY as f64).round() as i64, Unit::Day)
}

#[derive(Clone, Copy)]
enum Unit {
    Second,
    Minute,
    Hour,
    Day,
}

/// `1 min. ago`, `in 2 hr.`, the short relative label the notification rows
/// and dashboard tiles show.
pub(crate) fn relative(millis: i64, now: i64) -> String {
    if millis <= 0 {
        return "—".to_string();
    }
    let delta = millis - now;
    let (magnitude, unit) = rounded(delta.abs());
    let value = if delta < 0 { -magnitude } else { magnitude };
    if let Unit::Day = unit {
        // Intl only uses a word when the local dates agree with the rounded
        // duration: a 24-hour span may cross zero or two midnights.
        if local_day(millis) - local_day(now) == value {
            match value {
                -1 => return "yesterday".to_string(),
                0 => return "today".to_string(),
                1 => return "tomorrow".to_string(),
                _ => {}
            }
        }
        let noun = if value.abs() == 1 { "day" } else { "days" };
        return phrase(value, noun);
    }
    let noun = match unit {
        Unit::Second => "sec.",
        Unit::Minute => "min.",
        Unit::Hour => "hr.",
        Unit::Day => unreachable!(),
    };
    phrase(value, noun)
}

fn phrase(value: i64, noun: &str) -> String {
    if value < 0 {
        format!("{} {noun} ago", -value)
    } else {
        format!("in {value} {noun}")
    }
}
