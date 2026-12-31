//! Natural schedules and five-field cron share one wall-clock iterator.
use super::tz::TimeZone;
use jiff::Timestamp;
use serde::Serialize;

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Schedule {
    Interval { seconds: i64 },
    Calendar { minutes: Vec<i8>, hours: Vec<i8>, days: Option<Vec<i8>>, months: Vec<i8>, weekdays: Option<Vec<i8>> },
}
const BAD: &str = "Use a schedule like every 15m, every weekday at 9, on the 1st, or five cron fields.";

fn field(s: &str, min: i8, max: i8, names: &str) -> Option<Vec<i8>> {
    let value = |s: &str| {
        s.parse::<i8>().ok().or_else(|| {
            let alias = match s {
                "thur" => "thu",
                "sept" => "sep",
                s => s.trim_end_matches('s'),
            };
            names.split_whitespace().position(|v| alias == v || alias == &v[..3]).map(|i| min + i as i8)
        })
    };
    let mut out = Vec::new();
    for part in s.split(',') {
        let (range, step) = part.split_once('/').unwrap_or((part, "1"));
        let step = step.parse::<u8>().ok()?;
        let (a, b) = if range == "*" {
            (min, max)
        } else if let Some((a, b)) = range.split_once('-') {
            (value(a)?, value(b)?)
        } else {
            let a = value(range)?;
            (a, if part.contains('/') { max } else { a })
        };
        if a < min || b > max || a > b || step == 0 {
            return None;
        }
        out.extend((a..=b).step_by(step as usize).map(|v| if max == 7 { v % 7 } else { v }));
    }
    out.sort_unstable();
    out.dedup();
    Some(out)
}

fn time(s: &str) -> Option<(i8, i8)> {
    match s {
        "noon" => return Some((12, 0)),
        "midnight" => return Some((0, 0)),
        _ => (),
    }
    let suffix = s.ends_with("pm") || s.ends_with("am");
    let body = if suffix { s[..s.len() - 2].trim() } else { s };
    let (h, m) = body.split_once(':').unwrap_or((body, "0"));
    let (mut h, m) = (h.parse::<i8>().ok()?, m.parse::<i8>().ok()?);
    if suffix {
        if !(1..=12).contains(&h) {
            return None;
        }
        h = h % 12 + if s.ends_with("pm") { 12 } else { 0 };
    }
    ((0..24).contains(&h) && (0..60).contains(&m)).then_some((h, m))
}

impl Schedule {
    pub fn parse(s: &str) -> Result<Self, String> {
        Self::read(&s.trim().to_ascii_lowercase()).ok_or_else(|| BAD.into())
    }

    fn read(s: &str) -> Option<Self> {
        let (head, when) = s.rsplit_once(" at ").unwrap_or((s, "9"));
        if head == s {
            let interval = match s {
                "every second" => Some(1),
                "every minute" => Some(60),
                "every hour" | "hourly" | "@hourly" => Some(3600),
                _ => s.strip_prefix("every ").and_then(|tail| {
                    let (n, unit) = tail.split_at(tail.find(|c: char| !c.is_ascii_digit())?);
                    let scale = match unit.trim() {
                        "s" | "sec" | "secs" | "second" | "seconds" => 1,
                        "m" | "min" | "mins" | "minute" | "minutes" => 60,
                        "h" | "hr" | "hrs" | "hour" | "hours" => 3600,
                        "d" | "day" | "days" => 86400,
                        "w" | "wk" | "wks" | "week" | "weeks" => 604800,
                        _ => return None,
                    };
                    n.parse::<i64>().ok()?.checked_mul(scale)
                }),
            };
            if let Some(seconds) = interval {
                return (seconds > 0 && seconds <= Timestamp::MAX.as_second()).then_some(Self::Interval { seconds });
            }
        }
        let (h, m) = time(when.trim())?;
        let cal = format!("{m} {h} * *");
        let spec = match head.trim() {
            "@daily" | "@midnight" => "0 0 * * *".into(),
            "daily" | "every day" => format!("{cal} *"),
            "every weekday" | "weekdays" | "every workday" | "workdays" | "every business day" => format!("{cal} 1-5"),
            "every weekend" | "weekends" => format!("{cal} 0,6"),
            "@weekly" | "weekly" => format!("{cal} 1"),
            "@monthly" | "monthly" | "every month" => format!("{m} {h} 1 * *"),
            head => {
                let list = |s: &str| s.replace(" and ", ",").replace("the ", "").replace(' ', "");
                if let Some(dom) = ["on the ", "monthly on the ", "every month on the "].iter().find_map(|p| head.strip_prefix(p)) {
                    let days =
                        list(dom).split(',').map(|d| d.trim_end_matches(|c: char| c.is_ascii_alphabetic())).collect::<Vec<_>>().join(",");
                    format!("{m} {h} {days} * *")
                } else if let Some(days) = head.strip_prefix("weekly on ").or_else(|| head.strip_prefix("every ")) {
                    format!("{cal} {}", list(days))
                } else {
                    s.into()
                }
            }
        };
        let parts: Vec<_> = spec.split_whitespace().collect();
        let [m, h, d, month, w] = parts.as_slice() else { return None };
        Some(Self::Calendar {
            minutes: field(m, 0, 59, "")?,
            hours: field(h, 0, 23, "")?,
            days: if *d == "*" { None } else { Some(field(d, 1, 31, "")?) },
            months: field(month, 1, 12, "january february march april may june july august september october november december")?,
            weekdays: if *w == "*" { None } else { Some(field(w, 0, 7, "sunday monday tuesday wednesday thursday friday saturday")?) },
        })
    }

    pub fn next_after(&self, tz: &TimeZone, after: i64) -> Option<i64> {
        let start = tz.0.to_datetime(Timestamp::from_second(after).ok()?);
        let (minutes, hours, days, months, weekdays) = match self {
            Self::Interval { seconds } => return Timestamp::from_second(after.checked_add(*seconds)?).ok().map(|t| t.as_second()),
            Self::Calendar { minutes, hours, days, months, weekdays } => (minutes, hours, days, months, weekdays),
        };
        let mut date = start.date();
        // Eight years covers even a leap day across a skipped leap century.
        while date.year() <= start.year() + 8 {
            let dom = days.as_ref().is_some_and(|v| v.contains(&date.day()));
            let dow = weekdays.as_ref().is_some_and(|v| v.contains(&date.weekday().to_sunday_zero_offset()));
            if months.contains(&date.month()) && (dom || dow || days.is_none() && weekdays.is_none()) {
                for &h in hours {
                    if date == start.date() && h < start.hour() {
                        continue;
                    }
                    for &m in minutes {
                        let local = date.at(h, m, 0, 0);
                        if local > start
                            && let Some(t) = tz.resolve(local)
                            && t > after
                        {
                            return Some(t);
                        }
                    }
                }
            }
            date = date.tomorrow().ok()?;
        }
        None
    }
    pub fn next_n(&self, tz: &TimeZone, after: i64, n: usize) -> Vec<i64> {
        std::iter::successors(Some(after), |&t| self.next_after(tz, t)).skip(1).take(n).collect()
    }
    pub fn coalesce(&self, tz: &TimeZone, first: i64, now: i64) -> (usize, i64, Option<i64>) {
        if now < first {
            return (0, first, Some(first));
        }
        if let Self::Interval { seconds, .. } = self {
            let extra = (now - first) / seconds;
            let last = first + extra * seconds;
            return (1 + extra as usize, last, self.next_after(tz, last));
        }
        let mut last = first;
        for n in 1..10000 {
            match self.next_after(tz, last) {
                Some(t) if t <= now => last = t,
                next => return (n, last, next),
            }
        }
        (10000, now, self.next_after(tz, now))
    }
}
