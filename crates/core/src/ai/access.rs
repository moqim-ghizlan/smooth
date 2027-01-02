//! Who is asked, and the key for that. The two are one thing: a key that was given for one address never goes to another.
use super::Service;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Nothing that is printed for a programmer shows what is in it.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(String);
impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("***")
    }
}
impl Key {
    /// What somebody pasted. Spaces and line breaks around it came along by accident. Anything else that is no part of a key is an
    /// error: a line break within it could add headers of its own.
    pub fn given(text: &str) -> Option<Key> {
        let k = text.trim_matches(|c: char| c.is_whitespace() || c.is_control() || "\"'\u{200b}\u{200e}\u{200f}\u{feff}".contains(c));
        (!k.is_empty() && k.len() <= 1000 && k.bytes().all(|b| b.is_ascii_graphic())).then(|| Key(k.into()))
    }
    /// For the header it goes into, and for nothing else.
    pub(super) fn secret(&self) -> &str {
        &self.0
    }
    /// The end of it, by which its owner knows it. Of a short one that would be too much.
    pub fn tail(&self) -> &str {
        if self.0.len() < 12 {
            ""
        } else {
            &self.0[self.0.len() - 4..]
        }
    }
}

/// Why an address cannot be used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfit {
    /// Without encryption it has to be this computer.
    Open,
    /// It is no address, or there is more in it than one.
    Wrong,
}

/// Where a service is, without a slash at the end. `written` is what the user wrote, and only matters for `Other`.
pub fn base(service: Service, written: &str) -> Result<String, Unfit> {
    match service {
        Service::OpenAi => Ok("https://api.openai.com/v1".into()),
        Service::Claude => Ok("https://api.anthropic.com/v1".into()),
        Service::Gemini => Ok("https://generativelanguage.googleapis.com/v1beta".into()),
        Service::Other => own(written),
    }
}
/// Whether these three names are all there is to this computer. `localhost.example.com` is somebody else's.
fn here(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "[::1]")
}
fn own(written: &str) -> Result<String, Unfit> {
    let t = written.trim();
    let (host_first, scheme) = match t.split_once("://") {
        Some((s, rest)) => (rest, Some(s.to_ascii_lowercase())),
        None => (t, None),
    };
    let (place, path) = host_first.find('/').map_or((host_first, ""), |i| host_first.split_at(i));
    let place = place.to_ascii_lowercase();
    // The port is behind the last colon, but not behind one within brackets.
    let (host, port) = match place.rsplit_once(':') {
        Some((h, p)) if !p.contains(']') => (h, Some(p)),
        _ => (place.as_str(), None),
    };
    let name = |h: &str| !h.is_empty() && !h.starts_with(['.', '-']) && !h.contains("..") && h.bytes().all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b));
    let six = |h: &str| h.strip_prefix('[').and_then(|h| h.strip_suffix(']')).is_some_and(|h| h.parse::<std::net::Ipv6Addr>().is_ok());
    let port_fits = port.is_none_or(|p| p.bytes().all(|b| b.is_ascii_digit()) && p.parse::<u16>().is_ok_and(|p| p > 0));
    // No name and password, no question and no mark: nothing that could carry a secret, or be read differently by somebody else.
    let path_fits = path.bytes().all(|b| b.is_ascii_alphanumeric() || b"/-._~+:,=".contains(&b)) && !path.split('/').any(|p| p == ".." || p == ".");
    if !(name(host) || six(host)) || !port_fits || !path_fits {
        return Err(Unfit::Wrong);
    }
    let scheme = match scheme.as_deref() {
        None if here(host) => "http",
        None | Some("https") => "https",
        Some("http") if here(host) => "http",
        Some("http") => return Err(Unfit::Open),
        Some(_) => return Err(Unfit::Wrong),
    };
    // Some copy the whole address out of an example.
    let mut path = path.trim_end_matches('/');
    for end in ["/chat/completions", "/models"] {
        path = path.strip_suffix(end).unwrap_or(path).trim_end_matches('/');
    }
    Ok(format!("{scheme}://{place}{}", if path.is_empty() { "/v1" } else { path }))
}

/// Who may be asked, and with what.
#[derive(Clone, Debug, PartialEq)]
pub struct Access {
    pub(super) service: Service,
    pub(super) base: String,
    pub(super) key: Option<Key>,
}
/// How it lies in its file, before that is sealed.
#[derive(Serialize, Deserialize)]
struct Kept {
    service: Service,
    address: String,
    key: String,
}
impl Access {
    /// `None` if there is no such address, or a key is missing where nobody gets in without one.
    pub fn new(service: Service, written: &str, key: Option<Key>) -> Option<Access> {
        let base = base(service, written).ok()?;
        (key.is_some() || service == Service::Other).then_some(Access { service, base, key })
    }
    pub fn service(&self) -> Service {
        self.service
    }
    pub fn key(&self) -> Option<&Key> {
        self.key.as_ref()
    }
    /// Whether it was given for what the settings say now. They can be changed by hand, and the key must not follow.
    pub fn fits(&self, service: Service, written: &str) -> bool {
        self.service == service && base(service, written).is_ok_and(|b| b == self.base)
    }
    /// For the file, which has to be sealed. Nothing without a key: there is nothing to keep then.
    pub fn bytes(&self) -> Option<Vec<u8>> {
        let key = self.key.as_ref()?.0.clone();
        serde_json::to_vec(&Kept { service: self.service, address: self.base.clone(), key }).ok()
    }
    pub fn read(bytes: &[u8]) -> Option<Access> {
        let k: Kept = serde_json::from_slice(bytes).ok()?;
        let a = Access::new(k.service, &k.address, Some(Key::given(&k.key)?))?;
        (a.base == k.address).then_some(a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Put together here, so that nobody who searches the source for lost keys is alarmed.
    fn key() -> String {
        ["sk", "proj", "a7Kq2Zx9Lm4Tb8Wd1Rf6"].join("-")
    }
    #[test]
    fn only_encrypted_addresses_and_this_computer_are_used() {
        let own = |t: &str| base(Service::Other, t);
        for (written, is) in [
            ("https://api.example.com/v1", "https://api.example.com/v1"),
            (" https://API.example.com/v1/ \n", "https://api.example.com/v1"),
            ("http://localhost:11434", "http://localhost:11434/v1"),
            ("localhost:11434", "http://localhost:11434/v1"),
            ("HTTP://LOCALHOST:11434/", "http://localhost:11434/v1"),
            ("http://127.0.0.1:1234/v1/", "http://127.0.0.1:1234/v1"),
            ("http://[::1]:1234", "http://[::1]:1234/v1"),
            ("http://[::1]", "http://[::1]/v1"),
            ("api.example.com", "https://api.example.com/v1"),
            ("https://example.com:8443/api/openai", "https://example.com:8443/api/openai"),
            ("https://example.com/v1/chat/completions", "https://example.com/v1"),
            ("https://example.com/models/", "https://example.com/v1"),
        ] {
            assert_eq!(own(written).as_deref(), Ok(is), "{written}");
            assert_eq!(own(is).as_deref(), Ok(is), "what comes out goes in again");
        }
        for t in [
            "http://192.168.1.10:11434",
            "http://localhost.example.com",
            "http://localhost.",
            "http://127.0.0.1.example.com",
            "http://127.1",
            "http://example.com",
            "http://[::2]:80",
            "http://0.0.0.0",
        ] {
            assert_eq!(own(t), Err(Unfit::Open), "{t}");
        }
        for t in [
            "",
            "https://",
            "https://name:password@example.com",
            "http://localhost@example.com",
            "http://localhost:80@example.com/",
            "http://localhost\\@example.com",
            "http://example.com\\.localhost",
            "ftp://example.com",
            "https://example.com/v1?key=abc",
            "https://example.com/#a",
            "https://example.com/a/../b",
            "https://exam ple.com",
            "https://example.com/a\r\nX-Other: 1",
            "https://example.com:0",
            "https://example.com:99999",
            "https://example.com:",
            "https://exämple.com",
            "http://[::1]x",
            "http://[localhost]",
            "//example.com",
            "C:\\models",
        ] {
            assert_eq!(own(t), Err(Unfit::Wrong), "{t}");
        }
        assert_eq!(base(Service::OpenAi, "http://elsewhere.example").as_deref(), Ok("https://api.openai.com/v1"), "a known service is where it is");
    }
    #[test]
    fn a_pasted_key_is_cleaned_and_nothing_else_is_taken() {
        let k = key();
        for t in [format!(" {k}\r\n"), format!("\"{k}\""), format!("\u{feff}{k}\u{200b}"), k.clone()] {
            assert_eq!(Key::given(&t), Some(Key(k.clone())));
        }
        for t in ["", "  ", "sk-abc def", "sk-abc\r\nX-Other: 1", "sk-abc\u{0}d", "ключ", &"a".repeat(1001)] {
            assert_eq!(Key::given(t), None, "{t}");
        }
        assert_eq!((Key::given(&k).unwrap().tail(), Key::given("ollama").unwrap().tail()), ("1Rf6", ""));
    }
    #[test]
    fn a_key_is_never_printed() {
        let a = Access::new(Service::OpenAi, "", Key::given(&key())).unwrap();
        let r = crate::ai::models(&a);
        assert!(r.headers.iter().any(|h| h.1.contains(&key())));
        let all = format!("{a:?} {r:?} {:#?}", Some(a.key()));
        assert!(all.contains("***") && !all.contains("a7Kq") && !all.contains("1Rf6"), "{all}");
    }
    #[test]
    fn a_key_stays_with_the_address_it_was_given_for() {
        let a = Access::new(Service::Other, "https://api.example.com", Key::given(&key())).unwrap();
        assert!(a.fits(Service::Other, "https://api.example.com/v1/"));
        for (s, t) in [(Service::Other, "https://api.example.org"), (Service::Other, ""), (Service::Other, "http://api.example.com"), (Service::OpenAi, "https://api.example.com")] {
            assert!(!a.fits(s, t), "{s:?} {t}");
        }
        assert_eq!(Access::read(&a.bytes().unwrap()), Some(a.clone()));
        let other = String::from_utf8(a.bytes().unwrap()).unwrap().replace("https:", "http:");
        assert_eq!(Access::read(other.as_bytes()), None, "nobody gets it unencrypted, whatever the file says");
        for t in ["", "[]", "{}", r#"{"service":"openai","address":"https://elsewhere.example/v1","key":"abc"}"#] {
            assert_eq!(Access::read(t.as_bytes()), None, "{t}");
        }
    }
    #[test]
    fn only_a_service_of_ones_own_goes_without_a_key() {
        assert!(Access::new(Service::Other, "localhost:11434", None).is_some_and(|a| a.bytes().is_none()));
        assert!([Service::OpenAi, Service::Claude, Service::Gemini].into_iter().all(|s| Access::new(s, "", None).is_none()));
    }
}
