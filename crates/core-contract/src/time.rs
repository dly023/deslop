//! Pure-std UTC date formatting and deterministic `YYYY-MM-DD` waiver expiry checks.

use std::time::{SystemTime, UNIX_EPOCH};

/// Result of checking a `YYYY-MM-DD` expiration date against today's UTC date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExpiryCheck {
    /// Expiration date is today or in the future.
    Active,
    /// Expiration date is strictly in the past.
    Expired,
    /// Either date string is not a valid `YYYY-MM-DD` calendar date.
    InvalidDate,
}

pub(crate) fn format_unix_secs_utc(secs: u64) -> String {
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let min = (rem % 3_600) / 60;
    let sec = rem % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}Z")
}

pub(crate) fn unix_secs_to_ymd(secs: u64) -> String {
    let (year, month, day) = civil_from_days(secs / 86_400);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Current UTC timestamp as ISO-8601 `YYYY-MM-DDTHH:MM:SSZ`.
#[must_use]
pub fn now_utc_iso8601() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format_unix_secs_utc(secs)
}

/// Current UTC calendar date as `YYYY-MM-DD`.
#[must_use]
pub fn today_ymd() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    unix_secs_to_ymd(secs)
}

/// Checks whether `expires_on` is a valid `YYYY-MM-DD` date and whether `today_ymd > expires_on`.
#[must_use]
pub fn check_expiry(expires_on: &str, today_ymd: &str) -> ExpiryCheck {
    if !is_valid_ymd(expires_on) || !is_valid_ymd(today_ymd) {
        return ExpiryCheck::InvalidDate;
    }
    if today_ymd > expires_on {
        ExpiryCheck::Expired
    } else {
        ExpiryCheck::Active
    }
}

fn is_valid_ymd(date: &str) -> bool {
    let bytes = date.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    let Ok(year) = date[0..4].parse::<u32>() else {
        return false;
    };
    let Ok(month) = date[5..7].parse::<u32>() else {
        return false;
    };
    let Ok(day) = date[8..10].parse::<u32>() else {
        return false;
    };
    if !(1..=12).contains(&month) || day == 0 {
        return false;
    }
    day <= days_in_month(year, month)
}

const fn days_in_month(year: u32, month: u32) -> u32 {
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Howard Hinnant civil-from-days algorithm adapted for unsigned non-negative epoch days (`>= 1970-01-01`).
const fn civil_from_days(days_since_epoch: u64) -> (u64, u64, u64) {
    let z = days_since_epoch + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    (year, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_formatting_and_expiry_checks() {
        assert_eq!(format_unix_secs_utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_unix_secs_utc(1_735_689_600), "2025-01-01T00:00:00Z");
        assert_eq!(unix_secs_to_ymd(1_735_689_600), "2025-01-01");
        assert_eq!(
            check_expiry("2026-01-01", "2026-01-01"),
            ExpiryCheck::Active
        );
        assert_eq!(
            check_expiry("2026-01-01", "2026-01-02"),
            ExpiryCheck::Expired
        );
        assert_eq!(
            check_expiry("2026-02-30", "2026-01-02"),
            ExpiryCheck::InvalidDate
        );
    }
}
