//! Dates as a manifest writes them: `YYYY-MM-DD`.
//!
//! This module reads the clock for the date of today. Nothing else in the
//! command needs the calendar, so the conversion is done here.

use std::time::{SystemTime, UNIX_EPOCH};

/// The number of seconds of a day.
const DAY_SECONDS: u64 = 86_400;

/// Returns the date of today in UTC from the clock of the system.
pub(crate) fn today() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    from_days(seconds / DAY_SECONDS)
}

/// Returns the date of a number of days after 1970-01-01 in the Gregorian
/// calendar.
fn from_days(days: u64) -> String {
    // The count starts on 0000-03-01, so that a leap day is the last day
    // of a year of the count. 146,097 days are 400 years.
    let shifted = days.saturating_add(719_468);
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    // The month of the count: 0 is March and 11 is February.
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Checks a date that was given as `YYYY-MM-DD` and returns it.
pub(crate) fn parse(text: &str) -> Result<String, String> {
    let reason = || String::from("expected a date as YYYY-MM-DD, such as 2026-12-23");
    let bytes = text.as_bytes();
    let shaped = bytes.len() == 10
        && bytes.iter().enumerate().all(|(place, byte)| {
            if place == 4 || place == 7 {
                *byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        });
    if !shaped {
        return Err(reason());
    }
    let number = |range: std::ops::Range<usize>| -> Result<u32, String> {
        text.get(range)
            .and_then(|digits| digits.parse().ok())
            .ok_or_else(reason)
    };
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let leap = year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if leap => 29,
        2 => 28,
        _ => return Err(reason()),
    };
    if day == 0 || day > days {
        return Err(reason());
    }
    Ok(text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_turned_into_dates() {
        let cases = [
            (0, "1970-01-01"),
            (30, "1970-01-31"),
            (31, "1970-02-01"),
            (58, "1970-02-28"),
            (59, "1970-03-01"),
            (364, "1970-12-31"),
            (365, "1971-01-01"),
            // 1972 is a leap year.
            (789, "1972-02-29"),
            (790, "1972-03-01"),
            // 2000 is a leap year, although it is a multiple of 100.
            (10_957, "2000-01-01"),
            (11_016, "2000-02-29"),
            (11_017, "2000-03-01"),
            (19_782, "2024-02-29"),
            (20_810, "2026-12-23"),
            // 2100 is not a leap year.
            (47_540, "2100-02-28"),
            (47_541, "2100-03-01"),
        ];
        for (days, date) in cases {
            assert_eq!(from_days(days), date, "{days}");
        }
    }

    #[test]
    fn every_day_follows_the_day_before() {
        // Each date is accepted by the check of dates, and the dates of
        // 200 years are all different and in order.
        let mut last = String::new();
        for days in 0..73_050 {
            let date = from_days(days);
            assert_eq!(parse(&date).as_ref(), Ok(&date));
            assert!(date > last, "{date} after {last}");
            last = date;
        }
        assert_eq!(last, "2170-01-01");
    }

    #[test]
    fn today_is_a_date() {
        let date = today();
        assert_eq!(parse(&date).as_ref(), Ok(&date));
        assert!(date.as_str() >= "2024-01-01", "{date}");
    }

    #[test]
    fn invalid_dates_are_rejected() {
        for text in [
            "",
            "2026",
            "2026-12",
            "26-12-23",
            "2026-1-01",
            "2026/12/23",
            "2026-12-23 ",
            "2026-00-10",
            "2026-13-01",
            "2026-12-00",
            "2026-12-32",
            "2026-04-31",
            "2026-02-29",
            "2100-02-29",
            "2026-12-2x",
            "+026-12-23",
        ] {
            assert!(parse(text).is_err(), "{text}");
        }
        for text in ["2024-02-29", "2000-02-29", "2026-12-31", "0001-01-01"] {
            assert_eq!(parse(text), Ok(text.to_owned()), "{text}");
        }
    }
}
