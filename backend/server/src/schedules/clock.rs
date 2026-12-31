//! Interpret five-field cron in the user's time zone. Only instants cross the database boundary.

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use croner::Cron;

/// Find the first occurrence strictly after the supplied instant.
/// A daily fixed time fires once in a repeated hour, and at the first valid time
/// after a skipped hour. Interval expressions follow each actual matching minute.
pub(super) fn next(
    expression: &str,
    timezone: &str,
    after: DateTime<Utc>,
) -> Result<DateTime<Utc>, &'static str> {
    if expression.len() > 256 || expression.split_whitespace().count() != 5 {
        return Err("Use five cron fields for minute, hour, day, month and weekday.");
    }
    let cron = expression
        .parse::<Cron>()
        .map_err(|_| "Invalid cron expression. Check field values, ranges and steps.")?;
    let zone = timezone
        .parse::<Tz>()
        .map_err(|_| "Use an IANA time zone such as UTC or Asia/Ho_Chi_Minh.")?;
    cron.find_next_occurrence(&after.with_timezone(&zone), false)
        .map(|date| date.with_timezone(&Utc))
        .map_err(|_| "This schedule has no future occurrence.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(iso: &str) -> DateTime<Utc> {
        iso.parse().unwrap()
    }

    #[test]
    fn next_is_exclusive_and_converts_dates_in_the_selected_time_zone() {
        let now = at("2026-12-31T19:00:00Z");
        assert_eq!(
            next("0 2 * * *", "Asia/Ho_Chi_Minh", now),
            Ok(at("2027-01-01T19:00:00Z"))
        );
        assert_eq!(
            next("*/15 0-12 * * MON,FRI", "Asia/Kathmandu", now),
            Ok(at("2026-12-31T19:15:00Z"))
        );
    }

    #[test]
    fn sunday_accepts_zero_or_seven() {
        let start = at("2026-12-31T12:00:00Z");
        for expression in ["0 2 * * 0", "0 2 * * 7"] {
            assert_eq!(
                next(expression, "UTC", start),
                Ok(at("2027-01-03T02:00:00Z"))
            );
        }
    }

    #[test]
    fn fixed_local_time_runs_once_through_dst_transitions() {
        let zone = "America/New_York";
        let fold = at("2026-11-01T05:30:00Z");
        assert_eq!(
            next("30 1 * * *", zone, at("2026-11-01T04:00:00Z")),
            Ok(fold)
        );
        assert_eq!(
            next("30 1 * * *", zone, fold),
            Ok(at("2026-11-02T06:30:00Z"))
        );
        assert_eq!(
            next("30 2 * * *", zone, at("2026-03-08T05:00:00Z")),
            Ok(at("2026-03-08T07:00:00Z"))
        );
    }

    #[test]
    fn invalid_expressions_and_zones_have_no_fallback() {
        let now = at("2026-12-31T19:00:00Z");
        for cron in [
            "",
            "@daily",
            "1 2 3 4",
            "0 * * * * *",
            "60 * * * *",
            "*/0 * * * *",
            "0 2 31 2 *",
        ] {
            assert!(next(cron, "UTC", now).is_err(), "{cron:?}");
        }
        assert!(next("* * * * *", "LocalTime", now).is_err());
    }
}
