//! The file format: plain text, one change per line, with a checksum at the end, so a file that
//! was cut short or is still downloading is recognised and read again later.
//!
//! Fields are separated by tabs (shown here as `→`):
//!
//! ```text
//! UR-SYNC 1
//! device→<device>
//! S→<stamp>→<base stamp or ->→<key>→<value>
//! D→<stamp>→<base stamp or ->→<key>
//! end→<number of changes>→<checksum>
//! ```
//!
//! `S` sets a value, `D` deletes it (keeping nothing of the old value). Tabs, line breaks and `%`
//! inside keys and values are written as `%09`, `%0A`, `%0D` and `%25`.

use super::hlc::{Hlc, valid_device};

pub const VERSION: u32 = 1;
const MAGIC: &str = "UR-SYNC ";
pub const MAX_KEY: usize = 512;
pub const MAX_VALUE: usize = 64 * 1024;

/// One change to one value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub hlc: Hlc,
    /// The stamp of the value this change replaced, as the device knew it.
    pub base: Option<Hlc>,
    pub key: String,
    /// `None` deletes the value.
    pub value: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    pub device: String,
    pub changes: Vec<Change>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParseError {
    /// Cut short or damaged: try again later.
    Incomplete,
    /// Written by a newer version of the app.
    Newer(u32),
    /// Not a sync file, or one that breaks the rules.
    Invalid(String),
}

pub fn encode(seg: &Segment) -> Vec<u8> {
    let mut out = format!("{MAGIC}{VERSION}\ndevice\t{}\n", seg.device);
    for c in &seg.changes {
        out.push_str(&change_line(c));
        out.push('\n');
    }
    let sum = fnv1a(out.as_bytes());
    out.push_str(&format!("end\t{}\t{sum:016x}\n", seg.changes.len()));
    out.into_bytes()
}

/// `S\t…` or `D\t…`, without the line break. Shared with the replica's saved state.
pub fn change_line(c: &Change) -> String {
    let base = c.base.as_ref().map_or("-".to_string(), |b| b.to_string());
    match &c.value {
        Some(v) => format!("S\t{}\t{base}\t{}\t{}", c.hlc, escape(&c.key), escape(v)),
        None => format!("D\t{}\t{base}\t{}", c.hlc, escape(&c.key)),
    }
}

pub fn parse_change(line: &str) -> Option<Change> {
    let f: Vec<&str> = line.split('\t').collect();
    let (kind, value) = match (f.first(), f.len()) {
        (Some(&"S"), 5) => ("S", Some(unescape(f[4])?)),
        (Some(&"D"), 4) => ("D", None),
        _ => return None,
    };
    let _ = kind;
    let hlc = Hlc::parse(f[1])?;
    let base = if f[2] == "-" { None } else { Some(Hlc::parse(f[2])?) };
    let key = unescape(f[3])?;
    valid_change(&key, value.as_deref()).then_some(Change { hlc, base, key, value })
}

pub fn valid_change(key: &str, value: Option<&str>) -> bool {
    !key.is_empty() && key.len() <= MAX_KEY && value.is_none_or(|v| v.len() <= MAX_VALUE)
}

pub fn parse(bytes: &[u8]) -> Result<Segment, ParseError> {
    let text = std::str::from_utf8(bytes).map_err(|_| ParseError::Incomplete)?;
    let Some(first) = text.lines().next() else { return Err(ParseError::Incomplete) };
    let Some(version) = first.strip_prefix(MAGIC) else {
        // A file cut short inside its first line looks like the start of the magic.
        return if MAGIC.starts_with(first) && !text.contains('\n') { Err(ParseError::Incomplete) } else { Err(ParseError::Invalid("not a sync file".into())) };
    };
    let version: u32 = version.trim().parse().map_err(|_| ParseError::Incomplete)?;
    if version > VERSION {
        return Err(ParseError::Newer(version));
    }
    // The checksum covers everything before the last line.
    let body = text.strip_suffix('\n').ok_or(ParseError::Incomplete)?;
    let (head, last) = body.rsplit_once('\n').ok_or(ParseError::Incomplete)?;
    let mut end = last.split('\t');
    if end.next() != Some("end") {
        return Err(ParseError::Incomplete);
    }
    let count: usize = end.next().and_then(|n| n.parse().ok()).ok_or(ParseError::Incomplete)?;
    let sum = end.next().and_then(|s| u64::from_str_radix(s, 16).ok()).ok_or(ParseError::Incomplete)?;
    if fnv1a(format!("{head}\n").as_bytes()) != sum {
        return Err(ParseError::Incomplete);
    }
    let mut lines = head.lines().skip(1);
    let device = lines.next().and_then(|l| l.strip_prefix("device\t")).filter(|d| valid_device(d)).ok_or_else(|| ParseError::Invalid("no device".into()))?;
    let mut changes = Vec::new();
    for line in lines {
        let c = parse_change(line).ok_or_else(|| ParseError::Invalid(format!("bad line {line:?}")))?;
        if c.hlc.device != device {
            return Err(ParseError::Invalid("a change from another device".into()));
        }
        changes.push(c);
    }
    if changes.len() != count {
        return Err(ParseError::Invalid("wrong number of changes".into()));
    }
    Ok(Segment { device: device.to_string(), changes })
}

pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '%' => out.push_str("%25"),
            '\t' => out.push_str("%09"),
            '\n' => out.push_str("%0A"),
            '\r' => out.push_str("%0D"),
            c => out.push(c),
        }
    }
    out
}

pub fn unescape(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let code = rest.get(i + 1..i + 3)?;
        out.push(match code {
            "25" => '%',
            "09" => '\t',
            "0A" => '\n',
            "0D" => '\r',
            _ => return None,
        });
        rest = &rest[i + 3..];
    }
    out.push_str(rest);
    Some(out)
}

/// FNV-1a, 64 bits: finds files that were cut short or damaged. Not a security feature.
pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= *b as u64;
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Segment {
        let hlc = |w| Hlc { wall: w, counter: 0, device: "dev-a".into() };
        Segment {
            device: "dev-a".into(),
            changes: vec![
                Change { hlc: hlc(5), base: None, key: "pos/My Book.epub".into(), value: Some("3\t0.25%\nx".into()) },
                Change { hlc: hlc(6), base: Some(hlc(5)), key: "setting/theme".into(), value: None },
            ],
        }
    }

    #[test]
    fn round_trips() {
        let s = sample();
        assert_eq!(parse(&encode(&s)), Ok(s));
    }

    #[test]
    fn every_cut_short_file_is_incomplete() {
        let bytes = encode(&sample());
        for n in 0..bytes.len() {
            assert_eq!(parse(&bytes[..n]), Err(ParseError::Incomplete), "cut at {n}");
        }
    }

    #[test]
    fn damage_and_newer_versions_are_noticed() {
        let mut bytes = encode(&sample());
        let i = bytes.len() / 2;
        bytes[i] ^= 1;
        assert!(parse(&bytes).is_err());
        assert_eq!(parse(b"UR-SYNC 9\nanything\n"), Err(ParseError::Newer(9)));
        assert!(matches!(parse(b"hello\nworld\n"), Err(ParseError::Invalid(_))));
    }
}
