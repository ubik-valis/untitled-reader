//! Sync off the main thread (docs/SYNC.md, "Connecting an app"): the WebDAV requests go out
//! through libsoup, the system's HTTP stack, and the WebDAV password is kept by the Secret
//! Service through libsecret. Both run on a worker thread, so a slow server or a keyring that
//! asks to be unlocked never blocks the window.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use gtk::gio;
use gtk::glib;
use gtk::glib::translate::IntoGlib;
use reader_core::sync::folder::FolderStore;
use reader_core::sync::session::{Outcome, Session};
use reader_core::sync::webdav::{Http, Request, Response, UrlError, WebDavStore};
use webkit::soup;
use webkit::soup::prelude::*;

/// Where to sync to.
#[derive(Clone, Debug)]
pub enum Target {
    Folder(PathBuf),
    WebDav { url: String, user: String },
}

/// One sync, done by [`run`] on a worker thread.
pub struct Job {
    pub session: Arc<Session>,
    pub target: Target,
    /// From **Connect**: store this password in the Secret Service (with its
    /// [`keyring::ticket`]), then use it.
    pub new_password: Option<(u64, String)>,
    /// A password kept in memory for this run because the Secret Service isn't there.
    pub memory_password: Option<String>,
    /// The user chose to sync with a folder that holds another library.
    pub join_library: bool,
}

pub struct Done {
    pub outcome: Outcome,
    /// The new password, when it couldn't be stored: keep it in memory for this run only.
    pub unstored_password: Option<String>,
}

pub const NO_KEYRING: &str = "Passwords can't be stored on this system";

/// Milliseconds since 1970.
pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

/// Blocks: run it off the main thread.
pub fn run(job: Job) -> Done {
    if job.join_library {
        job.session.join_library();
    }
    let mut unstored_password = None;
    let outcome = match &job.target {
        Target::Folder(path) => job.session.run(&FolderStore::new(path), now()),
        Target::WebDav { url, user } => {
            let password = if let Some((ticket, p)) = job.new_password {
                if keyring::store(ticket, url, user, &p).is_err() {
                    unstored_password = Some(p.clone());
                }
                Ok(p)
            } else if let Some(p) = job.memory_password {
                Ok(p)
            } else if user.is_empty() {
                Ok(String::new())
            } else {
                match keyring::lookup(url, user) {
                    Ok(Some(p)) => Ok(p),
                    Ok(None) => Err("The password is missing. Open Sync and connect again.".to_string()),
                    Err(_) => Err(format!("{NO_KEYRING}. Open Sync and connect again.")),
                }
            };
            match password {
                Ok(p) => match WebDavStore::new(url, user, &p, SoupHttp::new()) {
                    Ok(store) => job.session.run(&store, now()),
                    Err(e) => Outcome::Failed(url_error(&e).into()),
                },
                Err(message) => Outcome::Failed(message),
            }
        }
    };
    Done { outcome, unstored_password }
}

pub fn url_error(e: &UrlError) -> &'static str {
    match e {
        UrlError::NotHttps => "The address must start with https://",
        UrlError::Unsupported => "Leave the user name, password, ? and # out of the address",
    }
}

/// Checks an address without sending anything.
pub fn check_address(url: &str) -> Result<(), &'static str> {
    struct Nothing;
    impl Http for Nothing {
        fn send(&self, _: &Request) -> Result<Response, String> {
            Err(String::new())
        }
    }
    WebDavStore::new(url, "", "", Nothing).map(|_| ()).map_err(|e| url_error(&e))
}

/// HTTP for WebDAV with libsoup: a session of its own per sync, on the worker thread that uses
/// it. 30-second timeout, no cookie jar (a new session has none), no saved sign-ins, the
/// system's TLS and proxy settings, and no redirects to another host.
struct SoupHttp {
    session: soup::Session,
}

impl SoupHttp {
    fn new() -> SoupHttp {
        let session = soup::Session::builder().timeout(30).idle_timeout(30).user_agent(format!("UntitledReader/{}", env!("CARGO_PKG_VERSION"))).build();
        // The core sends the Authorization header itself; libsoup shouldn't keep or ask for any.
        session.remove_feature_by_type(soup::AuthManager::static_type());
        session.remove_feature_by_type(soup::CookieJar::static_type());
        SoupHttp { session }
    }
}

impl Http for SoupHttp {
    fn send(&self, request: &Request) -> Result<Response, String> {
        let mut url = request.url.clone();
        for _ in 0..5 {
            let message = soup::Message::new(request.method, &url).map_err(|_| "The server address can't be used".to_string())?;
            message.set_flags(soup::MessageFlags::NO_REDIRECT);
            let mut content_type = None;
            if let Some(headers) = message.request_headers() {
                for (name, value) in &request.headers {
                    if name.eq_ignore_ascii_case("Content-Type") {
                        content_type = Some(value.as_str());
                    } else {
                        headers.replace(name, value);
                    }
                }
            }
            if !request.body.is_empty() || request.method == "PUT" {
                message.set_request_body_from_bytes(content_type, Some(&glib::Bytes::from(request.body.as_slice())));
            }
            let body = self.session.send_and_read(&message, gio::Cancellable::NONE).map_err(|e| e.message().to_string())?;
            let status = message.status().into_glib();
            let status = u16::try_from(status).map_err(|_| "The server's answer can't be read".to_string())?;
            if matches!(status, 301 | 302 | 307 | 308) {
                let location = message.response_headers().and_then(|h| h.one("Location")).ok_or("The server answered with a redirect but no address")?;
                url = same_origin(&url, &location).ok_or("The server sent the request to another address")?;
                continue;
            }
            return Ok(Response { status, body: body.to_vec() });
        }
        Err("The server redirected too often".into())
    }
}

/// `location` resolved against `url`, if it has the same scheme, host and port.
fn same_origin(url: &str, location: &str) -> Option<String> {
    let base = glib::Uri::parse(url, glib::UriFlags::ENCODED).ok()?;
    let next = base.parse_relative(location, glib::UriFlags::ENCODED).ok()?;
    let key = |u: &glib::Uri| (u.scheme().to_ascii_lowercase(), u.host().map(|h| h.to_ascii_lowercase()), u.port());
    (key(&base) == key(&next) && next.userinfo().is_none()).then(|| next.to_str().to_string())
}

/// The WebDAV password in the Secret Service (GNOME Keyring, KWallet and others), and nowhere
/// else. Only one is kept: storing a new one removes the old.
///
/// Stores and clears run on worker threads, so they could finish out of order. Each takes a
/// ticket when the user acts and does nothing if the user has acted again since, so the
/// keyring always ends up as the last action left it.
pub mod keyring {
    use super::*;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};

    static LATEST: AtomicU64 = AtomicU64::new(0);
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    /// Call on the main thread when the user connects or turns sync off.
    pub fn ticket() -> u64 {
        LATEST.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn latest(ticket: u64) -> bool {
        LATEST.load(Ordering::SeqCst) == ticket
    }

    fn schema() -> libsecret::Schema {
        let mut attributes = HashMap::new();
        attributes.insert("server", libsecret::SchemaAttributeType::String);
        attributes.insert("user", libsecret::SchemaAttributeType::String);
        libsecret::Schema::new("com.ubik.untitledreader.WebDAV", libsecret::SchemaFlags::NONE, attributes)
    }

    pub fn store(ticket: u64, url: &str, user: &str, password: &str) -> Result<(), glib::Error> {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        if !latest(ticket) {
            return Ok(());
        }
        let schema = schema();
        let _ = libsecret::password_clear_sync(Some(&schema), HashMap::new(), gio::Cancellable::NONE);
        let attributes = HashMap::from([("server", url), ("user", user)]);
        let label = format!("Untitled Reader sync ({user})");
        libsecret::password_store_sync(Some(&schema), attributes, None, &label, password, gio::Cancellable::NONE)
    }

    /// `Err` when there is no Secret Service.
    pub fn lookup(url: &str, user: &str) -> Result<Option<String>, glib::Error> {
        let attributes = HashMap::from([("server", url), ("user", user)]);
        libsecret::password_lookup_sync(Some(&schema()), attributes, gio::Cancellable::NONE).map(|p| p.map(|p| p.to_string()))
    }

    /// Removes the stored password, when sync is turned off. Blocks.
    pub fn clear(ticket: u64) {
        let _one = ONE_AT_A_TIME.lock().unwrap_or_else(|e| e.into_inner());
        if latest(ticket) {
            let _ = libsecret::password_clear_sync(Some(&schema()), HashMap::new(), gio::Cancellable::NONE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirects_stay_on_the_host() {
        let base = "https://cloud.example.org/dav/Reader/devices/";
        assert_eq!(same_origin(base, "/dav2/Reader/devices/").as_deref(), Some("https://cloud.example.org/dav2/Reader/devices/"));
        assert!(same_origin(base, "https://CLOUD.example.org/x/").is_some());
        assert_eq!(same_origin(base, "https://evil.example.com/dav/"), None);
        assert_eq!(same_origin(base, "http://cloud.example.org/dav/"), None);
        assert_eq!(same_origin(base, "https://cloud.example.org:8443/dav/"), None);
        assert_eq!(same_origin(base, "https://a:b@cloud.example.org/dav/"), None);
    }

    #[test]
    fn addresses_are_checked_before_saving() {
        assert!(check_address("https://cloud.example.org/remote.php/dav/files/NAME/Reader/").is_ok());
        assert!(check_address("http://localhost:8080/dav/").is_ok());
        assert_eq!(check_address("http://cloud.example.org/"), Err(url_error(&UrlError::NotHttps)));
        assert_eq!(check_address("https://a:b@cloud.example.org/"), Err(url_error(&UrlError::Unsupported)));
    }
}
