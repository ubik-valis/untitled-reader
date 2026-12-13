//! A [`Store`] on a WebDAV server, such as Nextcloud, ownCloud, many NAS boxes or a server of
//! the reader's own.
//!
//! The core speaks the protocol; the platform sends the requests ([`Http`]) with its own HTTP
//! stack (URLSession, OkHttp, HttpClient, libsoup). So the system's TLS protects the
//! connection, the system's proxy settings apply, and the core contains no network or
//! cryptography code of its own.
//!
//! Requests used: `PROPFIND` (depth 1) to list a folder, `GET`, `PUT` with `If-None-Match: *`
//! so a file is never replaced, `MKCOL` for missing folders, and `DELETE`. A server that
//! ignores `If-None-Match` is still safe: a file name carries a checksum of its content, so a
//! replaced file holds the same bytes.

use super::store::{Store, StoreError};

/// One HTTP request, for the platform to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub body: Vec<u8>,
}

/// Sends requests. The platform implements it: no redirects to other hosts, sensible
/// timeouts, and an error (not a response) when there was no answer.
pub trait Http {
    fn send(&self, request: &Request) -> Result<Response, String>;
}

pub struct WebDavStore<H: Http> {
    /// Ends with `/`.
    base: String,
    auth: Option<String>,
    http: H,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UrlError {
    /// Only `https://`, or `http://` to this computer (`localhost`, `127.0.0.1`, `[::1]`), so a
    /// password never travels unencrypted.
    NotHttps,
    /// Sign-in details, a query or a fragment in the address.
    Unsupported,
}

impl<H: Http> WebDavStore<H> {
    /// `base` is the folder for the library, for example
    /// `https://cloud.example.org/remote.php/dav/files/alex/Reader/`. Nextcloud users should use
    /// an app password.
    pub fn new(base: &str, user: &str, password: &str, http: H) -> Result<Self, UrlError> {
        let base = base.trim();
        let rest = if let Some(r) = base.strip_prefix("https://") {
            r
        } else if let Some(r) = base.strip_prefix("http://") {
            let authority = r.split('/').next().unwrap_or("");
            let host = match authority.strip_prefix('[') {
                Some(v6) => format!("[{}]", v6.split(']').next().unwrap_or("")),
                None => authority.split(':').next().unwrap_or("").to_string(),
            };
            if !matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]") {
                return Err(UrlError::NotHttps);
            }
            r
        } else {
            return Err(UrlError::NotHttps);
        };
        let host = rest.split('/').next().unwrap_or("");
        if host.is_empty() || host.contains('@') || base.contains('?') || base.contains('#') || base.contains(char::is_whitespace) {
            return Err(UrlError::Unsupported);
        }
        let base = if base.ends_with('/') { base.to_string() } else { format!("{base}/") };
        let auth = (!user.is_empty()).then(|| format!("Basic {}", base64(format!("{user}:{password}").as_bytes())));
        Ok(WebDavStore { base, auth, http })
    }

    fn url(&self, rel: &str, folder: bool) -> Result<String, StoreError> {
        let parts: Vec<&str> = rel.split('/').filter(|p| !p.is_empty()).collect();
        if parts.is_empty() || parts.iter().any(|p| *p == "." || *p == "..") || rel.contains('\\') {
            return Err(StoreError::Io(format!("bad path {rel:?}")));
        }
        let mut url = self.base.clone();
        url.push_str(&parts.iter().map(|p| encode(p)).collect::<Vec<_>>().join("/"));
        if folder {
            url.push('/');
        }
        Ok(url)
    }

    fn send(&self, method: &'static str, url: String, mut headers: Vec<(&'static str, String)>, body: Vec<u8>) -> Result<Response, StoreError> {
        if let Some(a) = &self.auth {
            headers.push(("Authorization", a.clone()));
        }
        let r = self.http.send(&Request { method, url, headers, body }).map_err(StoreError::Io)?;
        match r.status {
            401 | 403 => Err(StoreError::Io("The server didn't accept the user name or password".into())),
            507 => Err(StoreError::Io("The server is full".into())),
            _ => Ok(r),
        }
    }

    fn make_folders(&self, rel: &str) -> Result<(), StoreError> {
        // The library's own folder first (its parent must exist), then the ones inside.
        let r = self.send("MKCOL", self.base.clone(), vec![], vec![])?;
        if r.status == 409 {
            return Err(StoreError::Io("The folder above the sync folder doesn't exist on the server".into()));
        }
        let parts: Vec<&str> = rel.split('/').filter(|p| !p.is_empty()).collect();
        for i in 1..parts.len() {
            let r = self.send("MKCOL", self.url(&parts[..i].join("/"), true)?, vec![], vec![])?;
            // 405: it's there already.
            if !matches!(r.status, 200 | 201 | 204 | 405) {
                return Err(unexpected("MKCOL", r.status));
            }
        }
        Ok(())
    }

    fn put(&self, rel: &str, bytes: &[u8]) -> Result<u16, StoreError> {
        let headers = vec![("If-None-Match", "*".to_string()), ("Content-Type", "application/octet-stream".to_string())];
        Ok(self.send("PUT", self.url(rel, false)?, headers, bytes.to_vec())?.status)
    }
}

fn unexpected(method: &str, status: u16) -> StoreError {
    StoreError::Io(match status {
        429 | 503 => "The server is busy. Sync will try again later.".to_string(),
        507 => "The server is full. Free some space, then sync again.".to_string(),
        500..=599 => format!("The server had a problem (HTTP {status}). Sync will try again later."),
        _ => format!("{method} answered HTTP {status}"),
    })
}

impl<H: Http> Store for WebDavStore<H> {
    fn list(&self, dir: &str) -> Result<Vec<String>, StoreError> {
        let url = self.url(dir, true)?;
        let body = br#"<?xml version="1.0" encoding="utf-8"?><d:propfind xmlns:d="DAV:"><d:prop><d:resourcetype/></d:prop></d:propfind>"#;
        let headers = vec![("Depth", "1".to_string()), ("Content-Type", "application/xml; charset=utf-8".to_string())];
        let r = self.send("PROPFIND", url.clone(), headers, body.to_vec())?;
        match r.status {
            207 => parse_listing(&r.body, &url).ok_or_else(|| StoreError::Io("The server's folder listing can't be read".into())),
            404 => Ok(Vec::new()),
            s => Err(unexpected("PROPFIND", s)),
        }
    }

    fn read(&self, rel: &str) -> Result<Vec<u8>, StoreError> {
        let r = self.send("GET", self.url(rel, false)?, vec![], vec![])?;
        match r.status {
            200 => Ok(r.body),
            404 | 410 => Err(StoreError::NotFound),
            s => Err(unexpected("GET", s)),
        }
    }

    fn create(&self, rel: &str, bytes: &[u8]) -> Result<(), StoreError> {
        let mut status = self.put(rel, bytes)?;
        // 409: a folder on the way is missing (some servers say 404).
        if matches!(status, 409 | 404) {
            self.make_folders(rel)?;
            status = self.put(rel, bytes)?;
        }
        match status {
            200 | 201 | 204 => Ok(()),
            412 => Err(StoreError::AlreadyExists),
            s => Err(unexpected("PUT", s)),
        }
    }

    fn delete(&self, rel: &str) -> Result<(), StoreError> {
        let r = self.send("DELETE", self.url(rel, false)?, vec![], vec![])?;
        match r.status {
            200 | 202 | 204 => Ok(()),
            404 | 410 => Err(StoreError::NotFound),
            s => Err(unexpected("DELETE", s)),
        }
    }
}

/// The names in a `207 Multi-Status` answer, without the folder itself.
fn parse_listing(body: &[u8], folder_url: &str) -> Option<Vec<String>> {
    let text = std::str::from_utf8(body).ok()?;
    let doc = roxmltree::Document::parse(text).ok()?;
    let folder = path_of(folder_url)?;
    let folder = folder.trim_end_matches('/');
    let folder_name = folder.rsplit('/').next().unwrap_or("");
    let mut names = Vec::new();
    for response in doc.descendants().filter(|n| n.has_tag_name(("DAV:", "response"))) {
        let Some(href) = response.children().find(|n| n.has_tag_name(("DAV:", "href"))).and_then(|n| n.text()) else { continue };
        let Some(path) = path_of(href.trim()) else { continue };
        let path = path.trim_end_matches('/');
        let Some(name) = path.rsplit('/').next().filter(|n| !n.is_empty()) else { continue };
        let inside = path.strip_prefix(folder).is_some_and(|r| r.starts_with('/'));
        if path == folder || (!inside && name == folder_name) {
            continue; // the folder itself
        }
        names.push(name.to_string());
    }
    names.sort();
    names.dedup();
    Some(names)
}

/// The decoded path of a URL or of an absolute path.
fn path_of(href: &str) -> Option<String> {
    let path = match href.split_once("://") {
        Some((_, rest)) => rest.find('/').map_or("/", |i| &rest[i..]),
        None => href,
    };
    decode(path)
}

fn encode(segment: &str) -> String {
    let mut out = String::new();
    for b in segment.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn decode(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn base64(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in input.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests;
