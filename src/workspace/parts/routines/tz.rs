//! Calendar policy: use the first occurrence in a fold, and the first real instant after a gap.
use jiff::{
    Timestamp, ToSpan,
    civil::DateTime,
    tz::{AmbiguousOffset, TimeZone as Zone},
};

pub struct TimeZone(pub Zone);

impl TimeZone {
    pub fn utc() -> Self {
        Self(Zone::UTC)
    }
    pub fn load(name: Option<&str>) -> Result<Self, String> {
        match name.map(str::trim) {
            None | Some("") => Ok(Self(Zone::system())),
            Some("Z") => Ok(Self::utc()),
            Some(n) => Zone::get(n).or_else(|_| Zone::posix(n)).map(Self).map_err(|_| format!("Unknown time zone: {n}.")),
        }
    }
    pub fn format_utc(t: i64) -> String {
        Timestamp::from_second(t).map(|s| s.strftime("%F %T UTC").to_string()).unwrap_or_default()
    }
    pub fn format_local(&self, t: i64) -> String {
        Timestamp::from_second(t).map(|s| s.to_zoned(self.0.clone()).strftime("%F %T%:z").to_string()).unwrap_or_default()
    }
    pub fn resolve(&self, local: DateTime) -> Option<i64> {
        let a = self.0.to_ambiguous_timestamp(local);
        let first = a.earlier().ok()?;
        Some(
            if matches!(a.offset(), AmbiguousOffset::Gap { .. }) { self.0.following(first).next()?.timestamp() } else { first }.as_second(),
        )
    }
    pub fn windows(&self, now: i64) -> (f64, f64, String, String) {
        let today = self.0.to_datetime(Timestamp::from_second(now).unwrap_or(Timestamp::UNIX_EPOCH)).date();
        let monday = today.checked_sub(today.weekday().to_monday_zero_offset().days()).unwrap_or(today);
        let start = |d: jiff::civil::Date| self.resolve(d.at(0, 0, 0, 0)).unwrap_or(now) as f64;
        (start(today), start(monday), today.to_string(), monday.to_string())
    }
}
