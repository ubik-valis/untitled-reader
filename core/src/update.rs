//! Updates for the apps installed outside an app store (Windows setup, Linux tar, Mac zip).
//!
//! Each release publishes `update.txt` and `update.txt.sig`:
//!
//! ```text
//! version 0.1.5
//! 3f2a…  UntitledReader-windows-x64-setup.exe
//! 9bc1…  UntitledReader-linux-x86_64.tar.gz
//! ```
//!
//! (the version, then the release's SHA-256 checksums) and an Ed25519 signature of those exact
//! bytes, made with the project's signing key, which only the release workflow holds. The app
//! fetches both, the core checks the signature with the public key built in (`update_key.txt`)
//! and only then believes the version and the checksum; the downloaded file must match that
//! checksum before it is installed. Without a key built in, updates are off.
//!
//! The core makes no network requests: the app fetches the files and passes them in.

use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};
use std::io::Read;

/// Where releases are published; downloads are `{RELEASES}/download/v{version}/{file}`.
pub const RELEASES: &str = "https://github.com/ubik-valis/untitled-reader/releases";

/// The public key, as 64 hex digits (empty until the owner makes the key; see
/// scripts/make-update-key.sh).
const KEY_HEX: &str = include_str!("update_key.txt");

/// What the check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    /// A newer version: its number, the file's address and its SHA-256 (hex).
    Available { version: String, url: String, sha256: String },
    /// This is the newest version (or the release has no file for this platform).
    Current,
    /// Updates are off in this build (no key built in).
    Off,
    /// The files don't check out: never install anything from them.
    Invalid(String),
}

/// The built-in key, if there is one.
pub fn key() -> Option<VerifyingKey> {
    let bytes = hex(KEY_HEX.trim())?;
    let arr: [u8; 32] = bytes.try_into().ok()?;
    VerifyingKey::from_bytes(&arr).ok()
}

/// Check `update.txt` (its bytes) and its signature (hex, as in `update.txt.sig`) against the
/// built-in key; then compare versions and find `file` (e.g. `UntitledReader-windows-x64-setup.exe`).
pub fn check(text: &[u8], sig_hex: &str, current: &str, file: &str) -> Check {
    match key() {
        Some(k) => check_with(&k, text, sig_hex, current, file),
        None => Check::Off,
    }
}

/// As `check`, with a given key (tests).
pub fn check_with(key: &VerifyingKey, text: &[u8], sig_hex: &str, current: &str, file: &str) -> Check {
    let Some(sig) = hex(sig_hex.trim()).and_then(|b| <[u8; 64]>::try_from(b).ok()) else {
        return Check::Invalid("The update's signature is missing or damaged.".into());
    };
    if key.verify_strict(text, &Signature::from_bytes(&sig)).is_err() {
        return Check::Invalid("The update isn't signed by this app's key.".into());
    }
    let Ok(text) = std::str::from_utf8(text) else {
        return Check::Invalid("The update list can't be read.".into());
    };
    let mut lines = text.lines();
    // "v0.4.0" and "0.4.0" are the same version; addresses use "v" + the plain number.
    let Some(version) = lines.next().and_then(|l| l.strip_prefix("version ")).map(|v| v.trim().trim_start_matches('v')) else {
        return Check::Invalid("The update list has no version.".into());
    };
    let (Some(new), Some(now)) = (parse_version(version), parse_version(current)) else {
        return Check::Invalid("The version can't be read.".into());
    };
    if new <= now {
        return Check::Current;
    }
    for line in lines {
        let mut parts = line.split_whitespace();
        if let (Some(sum), Some(name)) = (parts.next(), parts.next()) {
            let name = name.trim_start_matches('*');
            if name == file && sum.len() == 64 && sum.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Check::Available {
                    version: version.to_string(),
                    url: format!("{RELEASES}/download/v{version}/{file}"),
                    sha256: sum.to_ascii_lowercase(),
                };
            }
        }
    }
    Check::Current
}

/// Whether a downloaded file has the expected SHA-256 (hex).
pub fn file_matches(path: &std::path::Path, sha256: &str) -> bool {
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        match f.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => h.update(&buf[..n]),
            Err(_) => return false,
        }
    }
    let got: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    got.eq_ignore_ascii_case(sha256.trim())
}

/// "0.1.5" (a leading "v" allowed) as numbers, for comparing.
pub fn parse_version(v: &str) -> Option<(u64, u64, u64)> {
    let mut it = v.trim().trim_start_matches('v').split('.').map(|p| p.parse::<u64>().ok());
    let r = (it.next()??, it.next()??, it.next()??);
    if it.next().is_some() { None } else { Some(r) }
}

fn hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};

    fn signed(sk: &SigningKey, text: &str) -> String {
        sk.sign(text.as_bytes()).to_bytes().iter().map(|b| format!("{b:02x}")).collect()
    }

    const SUM: &str = "3f2a3f2a3f2a3f2a3f2a3f2a3f2a3f2a3f2a3f2a3f2a3f2a3f2a3f2a3f2a3f2a";

    #[test]
    fn a_signed_newer_version_is_offered_with_its_checksum() {
        let sk = SigningKey::from_bytes(&[7u8; 32]);
        let text = format!("version 0.2.0\n{SUM}  UntitledReader-windows-x64-setup.exe\n");
        let got = check_with(&sk.verifying_key(), text.as_bytes(), &signed(&sk, &text), "0.1.4", "UntitledReader-windows-x64-setup.exe");
        assert_eq!(got, Check::Available {
            version: "0.2.0".into(),
            url: format!("{RELEASES}/download/v0.2.0/UntitledReader-windows-x64-setup.exe"),
            sha256: SUM.into(),
        });
        // Same or older: nothing to do. No file for this platform: nothing to do.
        assert_eq!(check_with(&sk.verifying_key(), text.as_bytes(), &signed(&sk, &text), "0.2.0", "UntitledReader-windows-x64-setup.exe"), Check::Current);
        assert_eq!(check_with(&sk.verifying_key(), text.as_bytes(), &signed(&sk, &text), "0.10.0", "UntitledReader-windows-x64-setup.exe"), Check::Current);
        assert_eq!(check_with(&sk.verifying_key(), text.as_bytes(), &signed(&sk, &text), "0.1.4", "UntitledReader-linux-x86_64.tar.gz"), Check::Current);
    }

    #[test]
    fn anything_not_signed_by_our_key_is_refused() {
        let ours = SigningKey::from_bytes(&[7u8; 32]);
        let theirs = SigningKey::from_bytes(&[9u8; 32]);
        let text = format!("version 9.9.9\n{SUM}  UntitledReader-windows-x64-setup.exe\n");
        let k = ours.verifying_key();
        let f = "UntitledReader-windows-x64-setup.exe";
        assert!(matches!(check_with(&k, text.as_bytes(), &signed(&theirs, &text), "0.1.0", f), Check::Invalid(_)));
        // One changed byte (another checksum) breaks the signature.
        let changed = text.replace("3f2a", "0000");
        assert!(matches!(check_with(&k, changed.as_bytes(), &signed(&ours, &text), "0.1.0", f), Check::Invalid(_)));
        for bad in ["", "zz", "00", &"0".repeat(127)] {
            assert!(matches!(check_with(&k, text.as_bytes(), bad, "0.1.0", f), Check::Invalid(_)));
        }
    }

    #[test]
    fn versions_compare_by_number_and_downloads_by_checksum() {
        assert!(parse_version("0.10.0") > parse_version("0.9.9"));
        assert_eq!(parse_version("v1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_version("1.2"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
        let path = std::env::temp_dir().join(format!("update-test-{}", std::process::id()));
        std::fs::write(&path, b"hello").unwrap();
        assert!(file_matches(&path, "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"));
        assert!(!file_matches(&path, SUM));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn checksum_lists_as_tools_write_them() {
        let sk = SigningKey::from_bytes(&[7u8; 32]);
        let k = sk.verifying_key();
        let f = "UntitledReader-linux-x86_64.tar.gz";
        // sha256sum's binary marker, upper-case hex, Windows line ends, other files first.
        let upper = SUM.to_ascii_uppercase();
        let text = format!("version 0.3.1\r\n{SUM}  UntitledReader-macOS-universal.zip\r\n{upper} *{f}\r\n");
        let got = check_with(&k, text.as_bytes(), &format!("{}\n", signed(&sk, &text)), "0.3.0", f);
        assert_eq!(got, Check::Available { version: "0.3.1".into(), url: format!("{RELEASES}/download/v0.3.1/{f}"), sha256: SUM.into() });
        // A file name that only starts like ours, or a short checksum, is not ours.
        let text = format!("version 0.3.1\n{SUM}  {f}.old\n3f2a  {f}\n");
        assert_eq!(check_with(&k, text.as_bytes(), &signed(&sk, &text), "0.3.0", f), Check::Current);
    }

    #[test]
    fn a_leading_v_in_the_list_still_gives_the_right_address() {
        let sk = SigningKey::from_bytes(&[7u8; 32]);
        let f = "UntitledReader-macOS-universal.zip";
        let text = format!("version v0.4.0\n{SUM}  {f}\n");
        match check_with(&sk.verifying_key(), text.as_bytes(), &signed(&sk, &text), "0.3.9", f) {
            Check::Available { version, url, .. } => {
                assert_eq!(version, "0.4.0");
                assert_eq!(url, format!("{RELEASES}/download/v0.4.0/{f}"));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn signed_but_unreadable_lists_are_refused() {
        let sk = SigningKey::from_bytes(&[7u8; 32]);
        let k = sk.verifying_key();
        let f = "x";
        for text in [&b"\xff\xfe not text"[..], b"", b"no version line\n", b"version 1.2\n", b"version 1.2.3-beta\n", b"version one.two.three\n"] {
            let sig: String = sk.sign(text).to_bytes().iter().map(|b| format!("{b:02x}")).collect();
            assert!(matches!(check_with(&k, text, &sig, "0.1.0", f), Check::Invalid(_)), "{:?}", String::from_utf8_lossy(text));
        }
        // An unreadable version of our own is refused too (never "newer than nothing").
        let text = b"version 1.0.0\n";
        let sig: String = sk.sign(text).to_bytes().iter().map(|b| format!("{b:02x}")).collect();
        assert!(matches!(check_with(&k, text, &sig, "dev", f), Check::Invalid(_)));
    }

    #[test]
    fn a_missing_or_changed_download_never_matches() {
        let dir = std::env::temp_dir();
        assert!(!file_matches(&dir.join(format!("not-there-{}", std::process::id())), SUM));
        let path = dir.join(format!("update-test-b-{}", std::process::id()));
        std::fs::write(&path, b"hello!").unwrap();
        assert!(!file_matches(&path, "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"));
        assert!(!file_matches(&path, ""));
        // A directory is not a download.
        assert!(!file_matches(&dir, SUM));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn without_a_built_in_key_updates_are_off() {
        if KEY_HEX.trim().is_empty() {
            assert_eq!(check(b"version 9.9.9\n", "00", "0.1.0", "x"), Check::Off);
        }
    }
}
