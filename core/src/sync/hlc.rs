//! Hybrid logical clocks: a time stamp that is always later than everything the device has seen,
//! even when the device's own clock is wrong.

use std::cmp::Ordering;
use std::fmt;

/// A stamp: wall-clock milliseconds, a counter for stamps within the same millisecond, and the
/// device that made it, so no two devices ever make the same stamp.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Hlc {
    pub wall: u64,
    pub counter: u64,
    pub device: String,
}

impl Ord for Hlc {
    fn cmp(&self, other: &Self) -> Ordering {
        (self.wall, self.counter, &self.device).cmp(&(other.wall, other.counter, &other.device))
    }
}

impl PartialOrd for Hlc {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Hlc {
    /// `0001765650000000.000003.device`: sorts as text in the same order as the stamps.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016}.{:06}.{}", self.wall, self.counter, self.device)
    }
}

impl Hlc {
    pub fn parse(s: &str) -> Option<Hlc> {
        let mut parts = s.splitn(3, '.');
        let wall = parts.next()?.parse().ok()?;
        let counter = parts.next()?.parse().ok()?;
        let device = parts.next()?;
        valid_device(device).then(|| Hlc { wall, counter, device: device.to_string() })
    }
}

/// A device name: 1 to 64 lowercase letters, digits or dashes (the apps use a random UUID).
pub fn valid_device(d: &str) -> bool {
    !d.is_empty() && d.len() <= 64 && d.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// The device's clock.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clock {
    pub device: String,
    pub wall: u64,
    pub counter: u64,
}

impl Clock {
    pub fn new(device: &str) -> Clock {
        Clock { device: device.to_string(), wall: 0, counter: 0 }
    }

    /// A new stamp, later than every stamp made or seen so far. `now` is the device's time in
    /// milliseconds; it may be wrong or even go backwards.
    pub fn tick(&mut self, now: u64) -> Hlc {
        if now > self.wall {
            self.wall = now;
            self.counter = 0;
        } else {
            self.counter += 1;
        }
        Hlc { wall: self.wall, counter: self.counter, device: self.device.clone() }
    }

    /// Remember a stamp from another device, so the next [`tick`](Clock::tick) is later.
    pub fn observe(&mut self, seen: &Hlc) {
        if (seen.wall, seen.counter) > (self.wall, self.counter) {
            self.wall = seen.wall;
            self.counter = seen.counter;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_always_move_forward() {
        let mut c = Clock::new("a");
        let a = c.tick(1000);
        let b = c.tick(1000);
        let back = c.tick(10); // clock went backwards
        assert!(a < b && b < back);
        c.observe(&Hlc { wall: 5000, counter: 7, device: "b".into() });
        let after = c.tick(1001);
        assert!(after > Hlc { wall: 5000, counter: 7, device: "b".into() });
    }

    #[test]
    fn text_form_round_trips_and_sorts() {
        let a = Hlc { wall: 9, counter: 2, device: "dev-1".into() };
        let b = Hlc { wall: 10, counter: 0, device: "a".into() };
        assert_eq!(Hlc::parse(&a.to_string()), Some(a.clone()));
        assert!(a.to_string() < b.to_string());
        assert_eq!(Hlc::parse("1.2.Bad Device"), None);
    }
}
