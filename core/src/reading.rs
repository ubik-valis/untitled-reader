//! Reading time, goals and the reading rhythm (a kind streak). See `docs/READING-GOALS.md`.
//!
//! Everything lives in the sync session's key-value store, so it reaches the person's other
//! devices through their own storage and nowhere else:
//!
//! - `time/<device>/<yyyy-mm-dd>/<book>` = `seconds h21:900 h22:600` (`<book>` is the same key as
//!   in `pos/<book>` and may contain `/`): seconds read on that day,
//!   with seconds per hour of the day. Only that device writes the key, so it never conflicts;
//!   totals are always summed again. `time/manual/...` holds time added by hand. No session
//!   start or end times are kept: daily totals are enough and say less about someone's day.
//! - `goal/time` = `day 20` or `week 60` (minutes), `goal/days` = `4` (reading days a week),
//!   `goal/books` = `2026 24`, `goal/rhythm` = `days` or `weeks` (absent: no rhythm),
//!   `goal/rest-days` = `sat sun`, `goal/paused` = `2026-12-20 2027-01-06` (inclusive).
//! - `setting/reading-time` = `off` records nothing at all; `setting/stats-hidden` = `1` hides
//!   goals, rhythm and statistics; `setting/day-start` = `4` (hour) lets late-night reading
//!   count for the evening before.
//! - `status/<book>` = `finished 2026-11-02` counts towards the books goal.
//!
//! Rules (owner decision 2026-12-14): all goals are off until the person turns them on. One
//! missed day never resets anything: rest days never count as missed, two pause days a month are
//! used by themselves, a paused period counts as nothing, and a missed week is forgiven once a
//! quarter. Total reading days never go down. No message ever mentions a missed day.

use std::collections::BTreeMap;

use crate::json::quote;
use crate::sync::session::Session;

/// Free pause days a calendar month in the daily rhythm.
pub const PAUSE_DAYS_PER_MONTH: u32 = 2;
/// A day counts as a reading day from this many seconds on.
pub const READING_DAY_SECONDS: u64 = 60;
/// One call never records more than this (a stuck timer must not invent hours).
const MAX_RECORD_SECONDS: u64 = 3600;
/// How far back the summary looks.
const HISTORY_DAYS: i64 = 366 * 3;

/// Days since 1970-01-01 for a `yyyy-mm-dd` date.
pub fn day_number(date: &str) -> Option<i64> {
    let b = date.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let y: i64 = date[0..4].parse().ok()?;
    let m: i64 = date[5..7].parse().ok()?;
    let d: i64 = date[8..10].parse().ok()?;
    if !(1..=12).contains(&m) || d < 1 || d > days_in_month(y, m) {
        return None;
    }
    // Howard Hinnant's days_from_civil.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    Some(era * 146_097 + doe - 719_468)
}

/// The `yyyy-mm-dd` date for a day number.
pub fn date_of(day: i64) -> String {
    let (y, m, d) = civil(day);
    format!("{y:04}-{m:02}-{d:02}")
}

fn civil(day: i64) -> (i64, i64, i64) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn days_in_month(y: i64, m: i64) -> i64 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// 0 = Monday … 6 = Sunday.
fn weekday(day: i64) -> i64 {
    (day + 3).rem_euclid(7)
}

/// The Monday of the week `day` is in.
fn week_start(day: i64) -> i64 {
    day - weekday(day)
}

const WEEKDAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// The reading day for a local date and hour: before `setting/day-start` it still counts as the
/// day before.
pub fn reading_day(values: &BTreeMap<String, String>, local_date: &str, local_hour: u32) -> Option<String> {
    let start = values.get("setting/day-start").and_then(|v| v.trim().parse::<u32>().ok()).filter(|h| *h < 12).unwrap_or(4);
    let day = day_number(local_date)?;
    Some(date_of(if local_hour < start { day - 1 } else { day }))
}

/// Parses `seconds h21:900 …`.
fn parse_time(v: &str) -> (u64, Vec<(u32, u64)>) {
    let mut parts = v.split_whitespace();
    let total = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let hours = parts
        .filter_map(|p| {
            let (h, s) = p.strip_prefix('h')?.split_once(':')?;
            Some((h.parse().ok().filter(|h: &u32| *h < 24)?, s.parse().ok()?))
        })
        .collect();
    (total, hours)
}

fn format_time(total: u64, hours: &[(u32, u64)]) -> String {
    let mut out = total.to_string();
    for (h, s) in hours {
        out.push_str(&format!(" h{h}:{s}"));
    }
    out
}

/// Adds `seconds` of reading `book` to this device's total for the reading day of `local_date`
/// and `local_hour`. Does nothing when the person turned reading time off.
pub fn record(session: &Session, local_date: &str, local_hour: u32, book: &str, seconds: u64, now_ms: u64) {
    let values = session.values();
    if values.get("setting/reading-time").is_some_and(|v| v == "off") || seconds == 0 || local_hour > 23 || book.is_empty() {
        return;
    }
    let Some(day) = reading_day(&values, local_date, local_hour) else { return };
    let key = format!("time/{}/{day}/{book}", session.device());
    add(session, &key, local_hour, seconds.min(MAX_RECORD_SECONDS), now_ms);
}

/// Adds reading time by hand (a paper book, a device without sync).
pub fn record_manual(session: &Session, date: &str, book: &str, seconds: u64, now_ms: u64) {
    if day_number(date).is_none() || seconds == 0 || book.is_empty() {
        return;
    }
    add(session, &format!("time/manual/{date}/{book}"), 12, seconds.min(24 * 3600), now_ms);
}

fn add(session: &Session, key: &str, hour: u32, seconds: u64, now_ms: u64) {
    let (total, mut hours) = session.get(key).map(|v| parse_time(&v)).unwrap_or_default();
    match hours.iter_mut().find(|(h, _)| *h == hour) {
        Some((_, s)) => *s += seconds,
        None => {
            hours.push((hour, seconds));
            hours.sort();
        }
    }
    session.set(key, Some(&format_time(total + seconds, &hours)), now_ms);
}

/// Removes all reading time (every device's, through sync).
pub fn delete_history(session: &Session, now_ms: u64) {
    for key in session.values().keys().filter(|k| k.starts_with("time/")) {
        session.set(key, None, now_ms);
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Per {
    Day,
    Week,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Goals {
    /// Minutes a day or a week.
    pub time: Option<(Per, u64)>,
    /// Reading days a week.
    pub days: Option<u32>,
    /// Books in a year.
    pub books: Option<(i64, u32)>,
    pub rhythm: Option<Per>,
    /// Weekdays (0 = Monday) that are planned rest days.
    pub rest: Vec<i64>,
    pub paused: Option<(i64, i64)>,
}

impl Goals {
    pub fn from(values: &BTreeMap<String, String>) -> Goals {
        let get = |k: &str| values.get(k).map(|v| v.trim().to_string());
        let time = get("goal/time").and_then(|v| {
            let (per, min) = v.split_once(' ')?;
            let per = match per {
                "day" => Per::Day,
                "week" => Per::Week,
                _ => return None,
            };
            Some((per, min.trim().parse().ok().filter(|m| *m > 0 && *m <= 7 * 24 * 60)?))
        });
        let days = get("goal/days").and_then(|v| v.parse().ok()).filter(|d| (1..=7).contains(d));
        let books = get("goal/books").and_then(|v| {
            let (y, n) = v.split_once(' ')?;
            Some((y.parse().ok()?, n.trim().parse().ok().filter(|n| *n > 0)?))
        });
        let rhythm = match get("goal/rhythm").as_deref() {
            Some("days") => Some(Per::Day),
            Some("weeks") => Some(Per::Week),
            _ => None,
        };
        let mut rest: Vec<i64> = get("goal/rest-days")
            .map(|v| v.split_whitespace().filter_map(|d| WEEKDAYS.iter().position(|w| *w == d).map(|i| i as i64)).collect())
            .unwrap_or_default();
        rest.sort();
        rest.dedup();
        rest.truncate(3);
        let paused = get("goal/paused").and_then(|v| {
            let (a, b) = v.split_once(' ')?;
            let (a, b) = (day_number(a)?, day_number(b.trim())?);
            (a <= b).then_some((a, b))
        });
        Goals { time, days, books, rhythm, rest, paused }
    }

    fn is_paused(&self, day: i64) -> bool {
        self.paused.is_some_and(|(a, b)| (a..=b).contains(&day))
    }
}

/// Seconds read per reading day (all devices and manual entries), and per hour of the day.
struct History {
    days: BTreeMap<i64, u64>,
    hours: [u64; 24],
}

fn history(values: &BTreeMap<String, String>, from: i64) -> History {
    let mut h = History { days: BTreeMap::new(), hours: [0; 24] };
    for (k, v) in values.range("time/".to_string()..) {
        let Some(rest) = k.strip_prefix("time/") else { break };
        let mut parts = rest.splitn(3, '/');
        let (Some(_), Some(date)) = (parts.next(), parts.next()) else { continue };
        let Some(day) = day_number(date) else { continue };
        if day < from {
            continue;
        }
        let (total, hours) = parse_time(v);
        *h.days.entry(day).or_default() += total;
        for (hour, s) in hours {
            h.hours[hour as usize] += s;
        }
    }
    h
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rhythm {
    pub per: Option<Per>,
    /// Reading days (or weeks) in the current rhythm.
    pub count: u32,
    pub longest: u32,
    /// Yesterday was covered by a free pause day.
    pub pause_yesterday: bool,
    /// Free pause days left this month (daily rhythm).
    pub pauses_left: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    pub hidden: bool,
    pub today: u64,
    pub week: u64,
    pub week_days: u32,
    pub goals: Goals,
    pub rhythm: Rhythm,
    pub year_days: u32,
    pub year_seconds: u64,
    pub books_finished: u32,
    /// Hour of the day with the most reading this year.
    pub favourite_hour: Option<u32>,
    pub message: String,
}

fn met_week(goals: &Goals, h: &History, monday: i64, last: i64) -> bool {
    let days: Vec<u64> = (monday..=last.min(monday + 6)).map(|d| *h.days.get(&d).unwrap_or(&0)).collect();
    let read_days = days.iter().filter(|s| **s >= READING_DAY_SECONDS).count() as u32;
    let total: u64 = days.iter().sum();
    let time_ok = match goals.time {
        Some((Per::Week, min)) => total >= min * 60,
        Some((Per::Day, min)) => days.iter().filter(|s| **s >= min * 60).count() as u32 >= goals.days.unwrap_or(1),
        None => true,
    };
    let days_ok = goals.days.map_or(read_days >= 1, |n| read_days >= n);
    time_ok && days_ok
}

fn daily_rhythm(goals: &Goals, h: &History, today: i64) -> Rhythm {
    let first = h.days.iter().find(|(_, s)| **s >= READING_DAY_SECONDS).map(|(d, _)| *d);
    let mut r = Rhythm { per: Some(Per::Day), pauses_left: PAUSE_DAYS_PER_MONTH, ..Default::default() };
    let Some(first) = first else { return r };
    let (mut month, mut used) = ((0, 0), 0);
    for day in first..=today {
        let (y, m, _) = civil(day);
        if (y, m) != month {
            month = (y, m);
            used = 0;
        }
        let read = h.days.get(&day).is_some_and(|s| *s >= READING_DAY_SECONDS);
        if read {
            r.count += 1;
        } else if day == today || goals.rest.contains(&weekday(day)) || goals.is_paused(day) {
            // Not read yet today, a planned rest day or a pause: changes nothing.
        } else if used < PAUSE_DAYS_PER_MONTH {
            used += 1;
            if day == today - 1 {
                r.pause_yesterday = true;
            }
        } else {
            r.count = 0;
        }
        r.longest = r.longest.max(r.count);
    }
    r.pauses_left = PAUSE_DAYS_PER_MONTH - used;
    r
}

fn weekly_rhythm(goals: &Goals, h: &History, today: i64) -> Rhythm {
    let mut r = Rhythm { per: Some(Per::Week), ..Default::default() };
    let Some((first, _)) = h.days.iter().find(|(_, s)| **s >= READING_DAY_SECONDS) else { return r };
    let (mut quarter, mut forgiven) = ((0, 0), false);
    let mut monday = week_start(*first);
    while monday <= today {
        let (y, m, _) = civil(monday);
        if (y, (m - 1) / 3) != quarter {
            quarter = (y, (m - 1) / 3);
            forgiven = false;
        }
        let this_week = monday == week_start(today);
        if met_week(goals, h, monday, today) {
            r.count += 1;
        } else if this_week || (monday..monday + 7).all(|d| goals.is_paused(d)) {
            // Still running, or paused all week.
        } else if !forgiven {
            forgiven = true;
        } else {
            r.count = 0;
        }
        r.longest = r.longest.max(r.count);
        monday += 7;
    }
    r
}

/// Everything the goals screen and the library show, for the reading day `today`.
pub fn summary(values: &BTreeMap<String, String>, today: &str) -> Option<Summary> {
    let today = day_number(today)?;
    let goals = Goals::from(values);
    let h = history(values, today - HISTORY_DAYS);
    let (y, _, _) = civil(today);
    let jan1 = day_number(&format!("{y:04}-01-01"))?;
    let monday = week_start(today);
    let mut s = Summary {
        hidden: values.get("setting/stats-hidden").is_some_and(|v| v == "1"),
        today: *h.days.get(&today).unwrap_or(&0),
        week: h.days.range(monday..=today).map(|(_, s)| s).sum(),
        week_days: h.days.range(monday..=today).filter(|(_, s)| **s >= READING_DAY_SECONDS).count() as u32,
        year_days: h.days.range(jan1..=today).filter(|(_, s)| **s >= READING_DAY_SECONDS).count() as u32,
        year_seconds: h.days.range(jan1..=today).map(|(_, s)| s).sum(),
        ..Default::default()
    };
    let year_prefix = format!("finished {y:04}-");
    s.books_finished = values.iter().filter(|(k, v)| k.starts_with("status/") && v.starts_with(&year_prefix)).count() as u32;
    s.favourite_hour = h.hours.iter().enumerate().filter(|(_, s)| **s > 0).max_by_key(|(_, s)| **s).map(|(i, _)| i as u32);
    s.rhythm = match goals.rhythm {
        Some(Per::Day) => daily_rhythm(&goals, &h, today),
        Some(Per::Week) => weekly_rhythm(&goals, &h, today),
        None => Rhythm::default(),
    };
    s.goals = goals;
    s.message = message(&s, &h, today);
    Some(s)
}

/// One calm line. Never about a missed day (docs/READING-GOALS.md, "Wording").
fn message(s: &Summary, h: &History, today: i64) -> String {
    if s.hidden {
        return String::new();
    }
    let minutes = |secs: u64| secs / 60;
    if s.goals.is_paused(today) {
        return "Goals are paused.".into();
    }
    match s.goals.time {
        Some((Per::Week, min)) if s.week >= min * 60 => return "Weekly goal reached.".into(),
        Some((Per::Day, min)) if s.today >= min * 60 => return "Today's goal reached.".into(),
        _ => {}
    }
    if s.rhythm.pause_yesterday && s.rhythm.count > 0 {
        return "Yesterday was a pause day. Your rhythm continues.".into();
    }
    let read_lately = h.days.range(today - 7..=today).any(|(_, s)| *s >= READING_DAY_SECONDS);
    if !read_lately && s.year_days > 0 {
        let days = if s.year_days == 1 { "1 day".to_string() } else { format!("{} days", s.year_days) };
        return format!("Welcome back. You've read on {days} this year.");
    }
    match s.goals.time {
        Some((Per::Week, min)) => format!("This week: {} of {min} minutes.", minutes(s.week)),
        Some((Per::Day, min)) => format!("Today: {} of {min} minutes.", minutes(s.today)),
        None => match s.goals.days {
            Some(n) => format!("This week: {} of {n} reading days.", s.week_days),
            None => String::new(),
        },
    }
}

impl Summary {
    pub fn json(&self) -> String {
        let per = |p: Per| if p == Per::Day { "\"day\"" } else { "\"week\"" };
        let time = self.goals.time.map_or("null".into(), |(p, m)| format!("{{\"per\":{},\"minutes\":{m}}}", per(p)));
        let books = self.goals.books.map_or("null".into(), |(y, n)| format!("{{\"year\":{y},\"count\":{n}}}"));
        let rest: Vec<String> = self.goals.rest.iter().map(|d| quote(WEEKDAYS[*d as usize])).collect();
        let rhythm = match self.rhythm.per {
            Some(p) => format!(
                "{{\"per\":{},\"count\":{},\"longest\":{},\"pauseYesterday\":{},\"pausesLeft\":{}}}",
                per(p),
                self.rhythm.count,
                self.rhythm.longest,
                self.rhythm.pause_yesterday,
                self.rhythm.pauses_left
            ),
            None => "null".into(),
        };
        format!(
            "{{\"hidden\":{},\"todaySeconds\":{},\"weekSeconds\":{},\"weekDays\":{},\"goals\":{{\"time\":{time},\"days\":{},\"books\":{books},\"restDays\":[{}],\"paused\":{}}},\"rhythm\":{rhythm},\"yearDays\":{},\"yearSeconds\":{},\"booksFinished\":{},\"favouriteHour\":{},\"message\":{}}}",
            self.hidden,
            self.today,
            self.week,
            self.week_days,
            self.goals.days.map_or("null".into(), |d| d.to_string()),
            rest.join(","),
            self.goals.paused.map_or("null".into(), |(a, b)| format!("[{},{}]", quote(&date_of(a)), quote(&date_of(b)))),
            self.year_days,
            self.year_seconds,
            self.books_finished,
            self.favourite_hour.map_or("null".into(), |h| h.to_string()),
            quote(&self.message)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> i64 {
        day_number(s).unwrap()
    }

    fn values(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    /// `time/` keys for reading `minutes` on each given date.
    fn read(v: &mut BTreeMap<String, String>, dates: &[&str], minutes: u64) {
        for date in dates {
            v.insert(format!("time/dev/{date}/book"), format!("{} h20:{}", minutes * 60, minutes * 60));
        }
    }

    fn days_from(start: &str, n: i64) -> Vec<String> {
        (0..n).map(|i| date_of(d(start) + i)).collect()
    }

    #[test]
    fn recording_adds_up_per_device_day_and_hour() {
        let dir = std::env::temp_dir().join(format!("reading-record-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let s = Session::open(dir.join("state.txt"), "dev1").unwrap();
        record(&s, "2026-12-14", 21, "book", 600, 1);
        record(&s, "2026-12-14", 21, "book", 300, 2);
        record(&s, "2026-12-15", 1, "book", 120, 3); // still the 14th
        record(&s, "2026-12-14", 9, "book", 99_999, 4); // capped at an hour
        assert_eq!(s.get("time/dev1/2026-12-14/book").unwrap(), "4620 h1:120 h9:3600 h21:900");
        record_manual(&s, "2026-12-10", "paper", 1800, 5);
        let sum = summary(&s.values(), "2026-12-14").unwrap();
        assert_eq!((sum.today, sum.year_seconds, sum.year_days), (4620, 6420, 2));
        s.set("setting/reading-time", Some("off"), 6);
        record(&s, "2026-12-14", 22, "book", 600, 7);
        assert_eq!(summary(&s.values(), "2026-12-14").unwrap().today, 4620, "off records nothing");
        delete_history(&s, 8);
        assert!(!s.values().keys().any(|k| k.starts_with("time/")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dates_round_trip() {
        assert_eq!(d("1970-01-01"), 0);
        assert_eq!(weekday(d("2026-12-14")), 0, "14 December 2026 is a Monday");
        for day in d("1999-12-25")..d("2030-03-05") {
            assert_eq!(day_number(&date_of(day)), Some(day));
        }
        assert_eq!(day_number("2026-02-29"), None);
        assert_eq!(day_number("2028-02-29"), Some(d("2028-02-28") + 1));
        assert_eq!(day_number("2026-13-01"), None);
        assert_eq!(day_number("26-12-14"), None);
    }

    #[test]
    fn late_night_reading_counts_for_the_evening() {
        let v = values(&[]);
        assert_eq!(reading_day(&v, "2026-12-15", 2).unwrap(), "2026-12-14");
        assert_eq!(reading_day(&v, "2026-12-15", 4).unwrap(), "2026-12-15");
        let v = values(&[("setting/day-start", "0")]);
        assert_eq!(reading_day(&v, "2026-12-15", 0).unwrap(), "2026-12-15");
    }

    #[test]
    fn nothing_is_on_until_turned_on() {
        let mut v = values(&[]);
        read(&mut v, &["2026-12-14"], 30);
        let s = summary(&v, "2026-12-14").unwrap();
        assert_eq!(s.goals, Goals::default());
        assert_eq!(s.rhythm, Rhythm::default());
        assert_eq!(s.message, "");
        assert_eq!(s.today, 1800);
        assert_eq!(s.favourite_hour, Some(20));
    }

    #[test]
    fn one_missed_day_never_resets_the_daily_rhythm() {
        let mut v = values(&[("goal/rhythm", "days")]);
        let mut dates = days_from("2026-12-01", 13);
        dates.retain(|x| x != "2026-12-05" && x != "2026-12-09");
        let refs: Vec<&str> = dates.iter().map(String::as_str).collect();
        read(&mut v, &refs, 10);
        let s = summary(&v, "2026-12-13").unwrap();
        assert_eq!(s.rhythm.count, 11, "two free pause days in December");
        assert_eq!(s.rhythm.pauses_left, 0);
        // A third miss in the same month ends the rhythm, but the longest stays.
        v.remove("time/dev/2026-12-12/book");
        let s = summary(&v, "2026-12-13").unwrap();
        assert_eq!(s.rhythm.count, 1);
        assert_eq!(s.rhythm.longest, 9);
        assert_eq!(s.year_days, 10, "total reading days never go down");
    }

    #[test]
    fn pause_days_come_back_each_month() {
        let mut v = values(&[("goal/rhythm", "days")]);
        let mut dates = days_from("2026-11-20", 20);
        dates.retain(|x| !["2026-11-25", "2026-11-28", "2026-12-02", "2026-12-04"].contains(&x.as_str()));
        let refs: Vec<&str> = dates.iter().map(String::as_str).collect();
        read(&mut v, &refs, 5);
        let s = summary(&v, "2026-12-09").unwrap();
        assert_eq!(s.rhythm.count, 16);
    }

    #[test]
    fn rest_days_and_pauses_never_count_as_missed() {
        // Read on weekdays only for three weeks, weekends are rest days.
        let mut v = values(&[("goal/rhythm", "days"), ("goal/rest-days", "sat sun")]);
        let dates: Vec<String> = days_from("2026-11-23", 21).into_iter().filter(|x| weekday(d(x)) < 5).collect();
        let refs: Vec<&str> = dates.iter().map(String::as_str).collect();
        read(&mut v, &refs, 15);
        let s = summary(&v, "2026-12-13").unwrap();
        assert_eq!(s.rhythm.count, 15);
        assert_eq!(s.rhythm.pauses_left, 2, "no pause day was needed");
        // A holiday paused for ten days changes nothing either.
        let mut v = values(&[("goal/rhythm", "days"), ("goal/paused", "2026-12-01 2026-12-10")]);
        let mut dates = days_from("2026-11-20", 11);
        dates.extend(days_from("2026-12-11", 3));
        let refs: Vec<&str> = dates.iter().map(String::as_str).collect();
        read(&mut v, &refs, 15);
        let s = summary(&v, "2026-12-13").unwrap();
        assert_eq!(s.rhythm.count, 14);
    }

    #[test]
    fn today_not_read_yet_breaks_nothing() {
        let mut v = values(&[("goal/rhythm", "days")]);
        let dates = days_from("2026-12-01", 13);
        let refs: Vec<&str> = dates.iter().map(String::as_str).collect();
        read(&mut v, &refs, 3);
        let s = summary(&v, "2026-12-14").unwrap();
        assert_eq!(s.rhythm.count, 13);
        assert!(!s.rhythm.pause_yesterday);
    }

    #[test]
    fn a_short_glance_is_not_a_reading_day() {
        let mut v = values(&[("goal/rhythm", "days")]);
        v.insert("time/dev/2026-12-13/book".into(), "20 h9:20".into());
        let s = summary(&v, "2026-12-13").unwrap();
        assert_eq!((s.year_days, s.rhythm.count, s.today), (0, 0, 20));
    }

    #[test]
    fn weekly_rhythm_forgives_one_week_a_quarter() {
        let mut v = values(&[("goal/rhythm", "weeks"), ("goal/time", "week 60")]);
        // 70 minutes in each week of October and November except one, and two in December missed.
        for monday in (d("2026-10-05")..d("2026-12-14")).step_by(7) {
            if monday == d("2026-10-26") || monday == d("2026-11-30") {
                continue;
            }
            read(&mut v, &[&date_of(monday + 2)], 70);
        }
        let s = summary(&v, "2026-12-14").unwrap();
        // Q4: the October miss is forgiven, the November 30 week ends the rhythm.
        assert_eq!(s.rhythm.per, Some(Per::Week));
        assert_eq!(s.rhythm.longest, 7);
        assert_eq!(s.rhythm.count, 1);
    }

    #[test]
    fn days_goal_and_daily_time_goal() {
        let mut v = values(&[("goal/days", "4"), ("goal/time", "day 20")]);
        read(&mut v, &["2026-12-14", "2026-12-15"], 25);
        let s = summary(&v, "2026-12-16").unwrap();
        assert_eq!(s.week_days, 2);
        assert_eq!(s.message, "Today: 0 of 20 minutes.");
        read(&mut v, &["2026-12-16"], 21);
        assert_eq!(summary(&v, "2026-12-16").unwrap().message, "Today's goal reached.");
    }

    #[test]
    fn messages_are_kind() {
        let mut v = values(&[("goal/time", "week 60")]);
        read(&mut v, &["2026-12-14"], 40);
        assert_eq!(summary(&v, "2026-12-15").unwrap().message, "This week: 40 of 60 minutes.");
        read(&mut v, &["2026-12-15"], 25);
        assert_eq!(summary(&v, "2026-12-15").unwrap().message, "Weekly goal reached.");
        // After a long break.
        let s = summary(&v, "2027-01-10").unwrap();
        assert_eq!(s.message, "This week: 0 of 60 minutes.", "a new year starts at zero days");
        let mut v = values(&[("goal/time", "week 60")]);
        read(&mut v, &["2026-03-02", "2026-03-03"], 30);
        assert_eq!(summary(&v, "2026-06-01").unwrap().message, "Welcome back. You've read on 2 days this year.");
        // A pause day yesterday.
        let mut v = values(&[("goal/rhythm", "days")]);
        let dates = days_from("2026-12-01", 12);
        let refs: Vec<&str> = dates.iter().map(String::as_str).collect();
        read(&mut v, &refs, 10);
        assert_eq!(summary(&v, "2026-12-14").unwrap().message, "Yesterday was a pause day. Your rhythm continues.");
        // Hidden: nothing at all.
        v.insert("setting/stats-hidden".into(), "1".into());
        assert_eq!(summary(&v, "2026-12-14").unwrap().message, "");
        // No message anywhere ever says "missed", "lost", "broke" or "failed".
        for word in ["miss", "lost", "lose", "broke", "fail", "streak"] {
            assert!(!include_str!("reading.rs").split("fn message").nth(1).unwrap().split("impl Summary").next().unwrap().to_lowercase().contains(&format!("\"{word}")), "{word}");
        }
    }

    #[test]
    fn books_goal_counts_finished_books_this_year() {
        let v = values(&[("goal/books", "2026 12"), ("status/a", "finished 2026-03-01"), ("status/b", "finished 2025-12-30"), ("status/c", "reading")]);
        let s = summary(&v, "2026-12-14").unwrap();
        assert_eq!(s.books_finished, 1);
        assert!(s.json().contains("\"books\":{\"year\":2026,\"count\":12}"));
    }

    #[test]
    fn bad_values_are_ignored() {
        let v = values(&[
            ("goal/time", "month 9"),
            ("goal/days", "9"),
            ("goal/rhythm", "hours"),
            ("goal/rest-days", "mon tue wed thu fri"),
            ("goal/paused", "2026-12-10 2026-12-01"),
            ("time/dev/not-a-date/book", "100"),
            ("time/dev/2026-12-14/book", "nonsense h99:5"),
        ]);
        let g = Goals::from(&v);
        assert_eq!((g.time, g.days, g.rhythm, g.paused), (None, None, None, None));
        assert_eq!(g.rest.len(), 3, "at most three rest days a week");
        let s = summary(&v, "2026-12-14").unwrap();
        assert_eq!(s.today, 0);
        assert!(summary(&v, "yesterday").is_none());
    }

    #[test]
    fn json_lists_everything() {
        let mut v = values(&[("goal/rhythm", "days"), ("goal/time", "week 60"), ("goal/rest-days", "sun"), ("goal/paused", "2027-01-01 2027-01-03")]);
        read(&mut v, &["2026-12-14"], 10);
        let j = summary(&v, "2026-12-14").unwrap().json();
        for part in [
            "\"todaySeconds\":600",
            "\"time\":{\"per\":\"week\",\"minutes\":60}",
            "\"restDays\":[\"sun\"]",
            "\"paused\":[\"2027-01-01\",\"2027-01-03\"]",
            "\"rhythm\":{\"per\":\"day\",\"count\":1,\"longest\":1",
            "\"favouriteHour\":20",
            "\"message\":\"This week: 10 of 60 minutes.\"",
        ] {
            assert!(j.contains(part), "{part} in {j}");
        }
    }
}
