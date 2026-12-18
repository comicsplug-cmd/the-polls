//! Time helpers. All persisted timestamps are Unix seconds (i64 UTC); display
//! formatting uses West Africa Time (UTC+1, no DST).

use chrono::{DateTime, FixedOffset, TimeZone, Utc};

pub const WAT_OFFSET_SECONDS: i32 = 3600;

/// Current Unix time in seconds.
pub fn now_unix() -> i64 {
    Utc::now().timestamp()
}

/// Parse an RFC 3339 timestamp into Unix seconds.
pub fn parse_rfc3339(value: &str) -> Option<i64> {
    DateTime::parse_from_rfc3339(value)
        .ok()
        .map(|dt| dt.timestamp())
}

/// Parse a `YYYY-MM-DD` calendar date into a Unix timestamp at 00:00 WAT.
pub fn parse_date_wat(value: &str) -> Option<i64> {
    let naive = chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d").ok()?;
    let offset = FixedOffset::east_opt(WAT_OFFSET_SECONDS)?;
    offset
        .from_local_datetime(&naive.and_hms_opt(0, 0, 0)?)
        .single()
        .map(|dt| dt.timestamp())
}

fn wat(ts: i64) -> Option<DateTime<FixedOffset>> {
    let offset = FixedOffset::east_opt(WAT_OFFSET_SECONDS)?;
    Utc.timestamp_opt(ts, 0)
        .single()
        .map(|dt| dt.with_timezone(&offset))
}

/// "4 January 2027"
pub fn format_date_long(ts: i64) -> String {
    wat(ts)
        .map(|dt| dt.format("%-d %B %Y").to_string())
        .unwrap_or_else(|| "—".into())
}

/// "4 Jan 2027"
pub fn format_date_medium(ts: i64) -> String {
    wat(ts)
        .map(|dt| dt.format("%-d %b %Y").to_string())
        .unwrap_or_else(|| "—".into())
}

/// "4 Jan"
pub fn format_date_short(ts: i64) -> String {
    wat(ts)
        .map(|dt| dt.format("%-d %b").to_string())
        .unwrap_or_else(|| "—".into())
}

/// "4 Jan 2027, 23:59 WAT"
pub fn format_datetime_wat(ts: i64) -> String {
    wat(ts)
        .map(|dt| dt.format("%-d %b %Y, %H:%M WAT").to_string())
        .unwrap_or_else(|| "—".into())
}

/// Format a `YYYY-MM-DD` calendar date for display ("16 January 2027").
pub fn format_calendar_date(value: &str) -> String {
    match chrono::NaiveDate::parse_from_str(value, "%Y-%m-%d") {
        Ok(date) => date.format("%-d %B %Y").to_string(),
        Err(_) => value.to_owned(),
    }
}

/// Two-digit year prefix used in public ballot codes, from the poll close time.
pub fn year_two_digits(ts: i64) -> String {
    wat(ts)
        .map(|dt| dt.format("%y").to_string())
        .unwrap_or_else(|| "26".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_rfc3339_with_offset() {
        assert_eq!(
            parse_rfc3339("2026-12-26T00:00:00+01:00"),
            Some(1_798_239_600)
        );
        assert_eq!(parse_rfc3339("not a date"), None);
    }

    #[test]
    fn formats_in_west_africa_time() {
        let ts = parse_rfc3339("2027-01-04T23:59:59+01:00").unwrap();
        assert_eq!(format_date_long(ts), "4 January 2027");
        assert_eq!(format_date_short(ts), "4 Jan");
        assert_eq!(format_datetime_wat(ts), "4 Jan 2027, 23:59 WAT");
    }

    #[test]
    fn parses_calendar_dates() {
        assert_eq!(format_calendar_date("2027-01-16"), "16 January 2027");
        assert_eq!(format_calendar_date("bad"), "bad");
    }

    #[test]
    fn derives_ballot_code_year_from_close_time() {
        let ts = parse_rfc3339("2027-01-04T23:59:59+01:00").unwrap();
        assert_eq!(year_two_digits(ts), "27");
    }
}
