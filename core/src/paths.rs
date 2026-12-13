//! Paths inside a book. Every path the web view asks for is resolved here, and nothing can
//! reach outside the book.

/// Undo `%xx` escapes. Invalid escapes are kept as they are.
pub fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The folder part of a path in the book: `OEBPS/content.opf` → `OEBPS/`.
pub fn folder(path: &str) -> &str {
    match path.rfind('/') {
        Some(i) => &path[..=i],
        None => "",
    }
}

/// Resolve `href` (relative to `base_folder`, may carry `#fragment` or `?query`) to a clean
/// path inside the book. `None` when it points outside the book or elsewhere on the web.
pub fn resolve(base_folder: &str, href: &str) -> Option<String> {
    let href = href.split(['#', '?']).next().unwrap_or("");
    if href.is_empty() || href.contains(':') {
        // `http:`, `data:`, `file:` and the like are never book files.
        return None;
    }
    let href = percent_decode(href);
    let joined = if let Some(abs) = href.strip_prefix('/') {
        abs.to_string()
    } else {
        format!("{base_folder}{href}")
    };
    normalize(&joined)
}

/// Remove `.` and `..` and empty parts; `None` if `..` would leave the book.
pub fn normalize(path: &str) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    for p in path.split(['/', '\\']) {
        match p {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            p => parts.push(p),
        }
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_inside_the_book() {
        assert_eq!(resolve("OEBPS/", "text/ch1.xhtml#p3").as_deref(), Some("OEBPS/text/ch1.xhtml"));
        assert_eq!(resolve("OEBPS/text/", "../css/a.css").as_deref(), Some("OEBPS/css/a.css"));
        assert_eq!(resolve("OEBPS/", "My%20Chapter.xhtml").as_deref(), Some("OEBPS/My Chapter.xhtml"));
        assert_eq!(resolve("OEBPS/", "/images/c.jpg").as_deref(), Some("images/c.jpg"));
    }

    #[test]
    fn never_leaves_the_book() {
        assert_eq!(resolve("OEBPS/", "../../etc/passwd"), None);
        assert_eq!(resolve("", "../x"), None);
        assert_eq!(resolve("OEBPS/", "https://example.com/x.css"), None);
        assert_eq!(resolve("OEBPS/", "file:///etc/passwd"), None);
        assert_eq!(resolve("OEBPS/", "..\\..\\x"), None);
    }

    #[test]
    fn decodes_escapes() {
        assert_eq!(percent_decode("a%2Fb%zz%"), "a/b%zz%");
        assert_eq!(percent_decode("%C3%A4"), "ä");
    }
}
