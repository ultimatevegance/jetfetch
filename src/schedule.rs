//! Calendar input is local. The queue stores exact instants so a clock or time
//! zone change, sleep or restart never reinterprets the user's chosen time.
use crate::{i18n::t, model::timestamp};
use anyhow::{Result, ensure};
use jiff::{Timestamp, civil::DateTime, tz::TimeZone};
use serde::{Deserialize, Serialize};

pub fn parse(input: &str) -> Result<u64> {
    let at = local_time(input.trim(), TimeZone::system())?;
    ensure!(at > timestamp(), t("schedule_past"));
    Ok(at)
}

fn local_time(input: &str, zone: TimeZone) -> Result<u64> {
    let invalid = || anyhow::anyhow!(t("schedule_invalid"));
    let civil = DateTime::strptime("%Y-%m-%d %H:%M", input).map_err(|_| invalid())?;
    // A nonexistent or repeated wall time during a DST transition needs a
    // different choice. Don't silently shift the job to another hour.
    let time = zone
        .to_ambiguous_zoned(civil)
        .unambiguous()
        .map_err(|_| invalid())?;
    Ok(time.timestamp().as_second().max(0) as u64)
}

pub fn clock(at: u64) -> String {
    i64::try_from(at)
        .ok()
        .and_then(|n| Timestamp::from_second(n).ok())
        .map(|ts| {
            ts.to_zoned(TimeZone::system())
                .strftime("%H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| "—".into())
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
pub struct Retry {
    /// One-based, including the attempt that is about to start or is running.
    pub attempt: u8,
    pub at: u64,
}

impl Retry {
    pub const MAX: u8 = 10;

    pub fn next(previous: Option<Self>, limit: u8, now: u64) -> Option<Self> {
        let count = previous.map_or(0, |retry| retry.attempt);
        if count >= limit.min(Self::MAX) {
            return None;
        }
        let delay = (5u64 << count).min(300);
        Some(Self {
            attempt: count + 1,
            at: now.saturating_add(delay),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_handles_leap_days_and_rejects_ambiguous_times() {
        assert_eq!(
            local_time("2028-02-29 01:00", TimeZone::UTC).unwrap(),
            "2028-02-29T01:00Z"
                .parse::<Timestamp>()
                .unwrap()
                .as_second() as u64
        );
        for bad in ["2027-02-29 01:00", "2028-02-29 24:60", "12:30", ""] {
            assert!(local_time(bad, TimeZone::UTC).is_err(), "{bad}");
        }
        assert!(parse("2000-01-01 08:00").is_err());
        let zone = TimeZone::get("America/New_York").unwrap();
        assert!(local_time("2026-03-08 02:30", zone.clone()).is_err());
        assert!(local_time("2026-11-01 01:30", zone).is_err());
    }

    #[test]
    fn retries_back_off_and_stop() {
        assert!(Retry::next(None, 0, 100).is_none());
        let mut retry = None;
        for (n, wait) in [5, 10, 20, 40, 80, 160, 300, 300, 300, 300]
            .into_iter()
            .enumerate()
        {
            retry = Retry::next(retry, Retry::MAX, 100);
            let plan = retry.unwrap();
            assert_eq!(plan.attempt as usize, n + 1);
            assert_eq!(plan.at, 100 + wait);
        }
        assert!(Retry::next(retry, u8::MAX, 100).is_none());
    }
}
