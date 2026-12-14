//! Time left: the reader's speed, learnt on this device from page turns, for the status line
//! ("12 min left in chapter"). Kept by the app as a short string (`get` / `set`), never sent
//! anywhere. Until enough turns were seen, the status line shows pages left instead.

use std::sync::Mutex;

/// Turns needed before the speed is shown as time.
pub const MIN_SAMPLES: u32 = 5;
/// A page turned sooner was skimmed or skipped; one open longer, the reader was away.
pub const FASTEST_SECONDS: f64 = 2.0;
pub const SLOWEST_SECONDS: f64 = 300.0;
/// How much one turn moves the speed (a rolling average that follows the reader over time).
const WEIGHT: f64 = 0.15;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pace {
    /// Words per minute ("words": see `words_in`).
    pub wpm: f64,
    pub samples: u32,
}

impl Pace {
    pub const NEW: Pace = Pace { wpm: 0.0, samples: 0 };

    /// One page read: `words` on it, in `seconds`. Returns whether it counted.
    pub fn observe(&mut self, words: f64, seconds: f64) -> bool {
        if !(FASTEST_SECONDS..=SLOWEST_SECONDS).contains(&seconds) || !words.is_finite() || words < 1.0 {
            return false;
        }
        let wpm = words / (seconds / 60.0);
        // Faster than anyone reads, or slower than reading: not a sample.
        if !(20.0..=2000.0).contains(&wpm) {
            return false;
        }
        self.wpm = if self.samples == 0 { wpm } else { self.wpm + WEIGHT * (wpm - self.wpm) };
        self.samples = self.samples.saturating_add(1);
        true
    }

    /// Minutes to read `words`, once the speed is known.
    pub fn minutes(&self, words: f64) -> Option<f64> {
        (self.samples >= MIN_SAMPLES && self.wpm > 0.0 && words.is_finite()).then(|| words.max(0.0) / self.wpm)
    }

    pub fn to_text(self) -> String {
        format!("{:.1}|{}", self.wpm, self.samples)
    }

    /// Reads `to_text`; anything else is a new reader.
    pub fn parse(s: &str) -> Pace {
        let Some((w, n)) = s.trim().split_once('|') else { return Pace::NEW };
        match (w.parse::<f64>(), n.parse::<u32>()) {
            (Ok(w), Ok(n)) if w.is_finite() && (20.0..=2000.0).contains(&w) => Pace { wpm: w, samples: n },
            _ => Pace::NEW,
        }
    }
}

static PACE: Mutex<Pace> = Mutex::new(Pace::NEW);

/// This device's reading speed, for the app to keep: `"wpm|turns"`.
pub fn get() -> String {
    PACE.lock().unwrap_or_else(|p| p.into_inner()).to_text()
}

/// The speed the app kept (from `get`).
pub fn set(s: &str) {
    *PACE.lock().unwrap_or_else(|p| p.into_inner()) = Pace::parse(s);
}

pub fn current() -> Pace {
    *PACE.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn observe(words: f64, seconds: f64) {
    PACE.lock().unwrap_or_else(|p| p.into_inner()).observe(words, seconds);
}

/// How many "words" a chapter's text has: words between spaces, or for scripts written without
/// spaces (Chinese, Japanese) one per six characters, whichever is more. Only ever compared with
/// itself, so the unit doesn't matter as long as it is the same everywhere.
pub fn words_in(text: &str) -> f64 {
    let spaced = text.split_whitespace().count();
    let chars = text.chars().filter(|c| !c.is_whitespace()).count();
    spaced.max(chars / 6) as f64
}

/// "12 min", "1 h 5 min", "less than a minute".
pub fn duration(minutes: f64) -> String {
    let m = minutes.max(0.0).round() as u64;
    if minutes < 1.0 {
        "Less than a minute".to_string()
    } else if m < 60 {
        format!("{m} min")
    } else if m.is_multiple_of(60) {
        format!("{} h", m / 60)
    } else {
        format!("{} h {} min", m / 60, m % 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn learns_from_real_turns_only() {
        let mut p = Pace::NEW;
        assert!(!p.observe(250.0, 1.0), "a flick past a page");
        assert!(!p.observe(250.0, 900.0), "left open");
        assert!(!p.observe(0.0, 60.0), "a picture page");
        assert!(!p.observe(250.0, f64::NAN));
        assert!(!p.observe(5000.0, 3.0), "faster than reading");
        assert_eq!(p, Pace::NEW);
        for _ in 0..MIN_SAMPLES - 1 {
            assert!(p.observe(250.0, 60.0));
        }
        assert_eq!(p.minutes(500.0), None, "still learning");
        assert!(p.observe(250.0, 60.0));
        assert_eq!(p.minutes(500.0), Some(2.0));
    }

    #[test]
    fn follows_a_change_of_pace_gradually() {
        let mut p = Pace { wpm: 300.0, samples: 50 };
        p.observe(150.0, 60.0);
        assert!(p.wpm < 300.0 && p.wpm > 250.0, "{}", p.wpm);
        for _ in 0..60 {
            p.observe(150.0, 60.0);
        }
        assert!((p.wpm - 150.0).abs() < 1.0, "{}", p.wpm);
    }

    #[test]
    fn kept_as_text_and_read_back_safely() {
        let p = Pace { wpm: 231.44, samples: 12 };
        assert_eq!(Pace::parse(&p.to_text()), Pace { wpm: 231.4, samples: 12 });
        for bad in ["", "x", "250", "250|", "|5", "NaN|5", "inf|5", "5|5", "99999|5", "250|-1"] {
            assert_eq!(Pace::parse(bad), Pace::NEW, "{bad}");
        }
    }

    #[test]
    fn words_and_durations() {
        assert_eq!(words_in("The keeper lit the lamp."), 5.0);
        assert_eq!(words_in("  "), 0.0);
        // Japanese: no spaces, about one "word" per six characters.
        assert_eq!(words_in("吾輩は猫である。名前はまだ無い。どこで生れたかとんと見当がつかぬ。"), 5.0);
        assert_eq!(duration(0.4), "Less than a minute");
        assert_eq!(duration(12.4), "12 min");
        assert_eq!(duration(60.0), "1 h");
        assert_eq!(duration(65.0), "1 h 5 min");
        assert_eq!(duration(f64::NAN.max(0.0)), "Less than a minute");
    }
}
