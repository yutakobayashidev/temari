use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds since the Unix epoch.
pub fn now_secs() -> i64 {
    secs(SystemTime::now())
}

pub fn secs(t: SystemTime) -> i64 {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    }
}

/// Formats seconds since the epoch as a UTC calendar date, `YYYY-MM-DD`.
pub fn date(secs: i64) -> String {
    // Civil-from-days, Howard Hinnant's algorithm.
    let z = secs.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Formats seconds since the epoch as a UTC date and time, `YYYY-MM-DD HH:MM UTC`.
pub fn date_time(secs: i64) -> String {
    let t = secs.rem_euclid(86_400);
    format!("{} {:02}:{:02} UTC", date(secs), t / 3_600, t % 3_600 / 60)
}

#[cfg(test)]
mod tests {
    use super::{date, date_time};

    #[test]
    fn formats_dates() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(951_782_400), "2000-02-29");
        assert_eq!(date(1_795_824_000), "2026-11-28");
    }

    #[test]
    fn formats_date_times() {
        assert_eq!(date_time(0), "1970-01-01 00:00 UTC");
        assert_eq!(
            date_time(1_795_824_000 + 13 * 3_600 + 5 * 60 + 59),
            "2026-11-28 13:05 UTC"
        );
        assert_eq!(date_time(-60), "1969-12-31 23:59 UTC");
    }
}
