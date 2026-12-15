//! Read aloud on Linux: Speech Dispatcher's own `spd-say` program speaks each sentence with the
//! system's voice (on the device; nothing is sent anywhere). It runs as a separate program, so
//! nothing of Speech Dispatcher is linked into the app. The page picks the sentences.

use std::cell::{Cell, RefCell};

use gtk::prelude::*;
use gtk::{gio, glib};

thread_local! {
    static CURRENT: RefCell<Option<gio::Subprocess>> = const { RefCell::new(None) };
    static GENERATION: Cell<u64> = const { Cell::new(0) };
}

/// Whether `spd-say` is installed.
pub fn available() -> bool {
    glib::find_program_in_path("spd-say").is_some()
}

/// The arguments for one sentence: wait until it is spoken, at the speed (1 = usual) and in the
/// book's language (BCP 47) when it names one. The text comes after `--`, so it is never read
/// as an option.
pub fn args(text: &str, lang: &str, rate: f64) -> Vec<String> {
    let rate = if rate.is_finite() { ((rate - 1.0) * 100.0).round().clamp(-100.0, 100.0) as i32 } else { 0 };
    let mut out = vec!["spd-say".to_string(), "-w".into(), "-r".into(), rate.to_string()];
    let primary = lang.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase();
    if (2..=3).contains(&primary.len()) && primary.chars().all(|c| c.is_ascii_alphabetic()) {
        out.push("-l".into());
        out.push(primary);
    }
    out.push("--".into());
    out.push(text.replace(['\n', '\r'], " "));
    out
}

/// Speaks `text`; `done(true)` once it was spoken to the end, `done(false)` if the voice
/// failed. Not called when [`stop`] or the next sentence cut it short.
pub fn speak(text: &str, lang: &str, rate: f64, done: impl FnOnce(bool) + 'static) {
    stop();
    let generation = GENERATION.with(|g| g.get());
    let argv = args(text, lang, rate);
    let argv: Vec<&std::ffi::OsStr> = argv.iter().map(std::ffi::OsStr::new).collect();
    let flags = gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE;
    let child = match gio::Subprocess::newv(&argv, flags) {
        Ok(c) => c,
        Err(_) => {
            done(false);
            return;
        }
    };
    CURRENT.with(|c| *c.borrow_mut() = Some(child.clone()));
    child.wait_check_async(gio::Cancellable::NONE, move |result| {
        if GENERATION.with(|g| g.get()) != generation {
            return;
        }
        CURRENT.with(|c| c.borrow_mut().take());
        done(result.is_ok());
    });
}

/// Stops the sentence being spoken, if it is ours.
pub fn stop() {
    GENERATION.with(|g| g.set(g.get() + 1));
    if let Some(child) = CURRENT.with(|c| c.borrow_mut().take()) {
        child.force_exit();
        // The sentence was already handed to Speech Dispatcher: stop it there too.
        let _ = gio::Subprocess::newv(
            &[std::ffi::OsStr::new("spd-say"), std::ffi::OsStr::new("-S")],
            gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_become_safe_arguments() {
        assert_eq!(args("Hello there.", "en-GB", 1.0), ["spd-say", "-w", "-r", "0", "-l", "en", "--", "Hello there."]);
        assert_eq!(args("-r 100 --help", "", 1.5), ["spd-say", "-w", "-r", "50", "--", "-r 100 --help"]);
        assert_eq!(args("a\nb", "x-klingon; rm", 9.0)[2..4], ["-r", "100"]);
        assert!(!args("a", "x-klingon; rm", 0.75).contains(&"-l".to_string()));
        assert_eq!(args("a", "de", f64::NAN)[3], "0");
        assert_eq!(args("line\none", "de", 0.75).last().unwrap(), "line one");
    }
}
