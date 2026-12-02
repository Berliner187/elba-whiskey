//! Calendar date and time of a Unix timestamp, for showing when a password was replaced.
#![allow(unsafe_code)]

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DateTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
}

impl DateTime {
    /// `2026-12-02 14:05`
    pub fn format(&self) -> String {
        format!("{:04}-{:02}-{:02} {:02}:{:02}", self.year, self.month, self.day, self.hour, self.minute)
    }
}

/// UTC, by the civil-from-days algorithm (no tables, no OS calls).
pub fn utc(secs: i64) -> DateTime {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = (yoe + era * 400 + if month <= 2 { 1 } else { 0 }) as i32;
    DateTime { year, month, day, hour: (rem / 3600) as u32, minute: (rem % 3600 / 60) as u32 }
}

/// The machine's local time zone (unix); UTC where that is not available.
pub fn local(secs: i64) -> DateTime {
    #[cfg(unix)]
    {
        let t: libc::time_t = secs as libc::time_t;
        // SAFETY: `tm` is plain data that `localtime_r` fills in; `t` outlives the call; the
        // re-entrant variant takes the output buffer from us, so no shared static is used.
        let tm = unsafe {
            let mut tm: libc::tm = std::mem::zeroed();
            if libc::localtime_r(&t, &mut tm).is_null() {
                return utc(secs);
            }
            tm
        };
        DateTime {
            year: tm.tm_year + 1900,
            month: (tm.tm_mon + 1) as u32,
            day: tm.tm_mday as u32,
            hour: tm.tm_hour as u32,
            minute: tm.tm_min as u32,
        }
    }
    #[cfg(not(unix))]
    {
        utc(secs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_known_moments() {
        assert_eq!(utc(0).format(), "1970-01-01 00:00");
        assert_eq!(utc(1_796_209_500).format(), "2026-12-02 11:05");
        assert_eq!(utc(951_782_400).format(), "2000-02-29 00:00", "leap day");
        assert_eq!(utc(-1).format(), "1969-12-31 23:59");
        assert_eq!(utc(4_107_542_399).format(), "2100-02-28 23:59", "2100 is not a leap year");
    }

    #[test]
    fn local_is_within_a_day_of_utc() {
        let u = utc(1_796_209_500);
        let l = local(1_796_209_500);
        assert!(l.format().len() == 16);
        assert!((l.day as i32 - u.day as i32).abs() <= 1 && l.year == u.year);
    }
}
