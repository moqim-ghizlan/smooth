//! What the frame of a browser says: the address in front, the titles of the other tabs, and whether the window is a private one. Windows
//! has no word for that last thing, so it takes signs, and without a sign that it is not the address is left alone.
use crate::search::plain;
use crate::secrets;
use crate::steps::{address, stem};

/// What was seen in the frame of a window, never in a page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    /// What stands in the bar for addresses.
    pub address: Option<String>,
    /// Somebody is writing there.
    pub typing: bool,
    /// What the button for the profile is called.
    pub profile: Option<String>,
    /// The titles of the tabs, and whether each is the one in front.
    pub tabs: Vec<(String, bool)>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Bar {
    /// Nobody has looked, or nothing could be read.
    #[default]
    Unseen,
    Private,
    /// It may be private.
    Unsure,
    Page {
        address: String,
        others: Vec<String>,
    },
}

/// Parts of the words browsers use for a private window, as `search::plain` writes them.
const PRIVATE: [&str; 33] = [
    "ognit",
    "priv",
    "prywatn",
    "приват",
    "частн",
    "поверител",
    "когнит",
    "anonim",
    "anonym",
    "ανωνυμ",
    "ιδιωτικ",
    "gizli",
    "yksity",
    "samaran",
    "penyamaran",
    "slapt",
    "beleženj",
    "متخف",
    "خاص",
    "ناشناس",
    "गुप्त",
    "निजी",
    "ছদ্মবেশী",
    "ব্যক্তিগত",
    "ไม่ระบุ",
    "ส่วนตัว",
    "an danh",
    "rieng tu",
    "シークレット",
    "プライベート",
    "시크릿",
    "无痕",
    "無痕",
];
const MORE: [&str; 6] = ["隐私", "隱私", "隐身", "사생활", "құпия", "жеке"];
fn says_private(text: &str) -> bool {
    let t = plain(text);
    // The words are compared in the same letters as the text.
    PRIVATE.iter().chain(&MORE).any(|w| t.contains(&plain(w)))
}

/// `program` and the id its window gives itself say which signs there are.
pub fn frame(program: &str, aumid: &str, title: &str, f: Frame) -> Bar {
    // In front of it is the title of the page, which can be about anything.
    let end = title.rsplit([' ', '\u{a0}']).collect::<Vec<_>>();
    let cut = end.iter().position(|w| matches!(*w, "-" | "—" | "–" | "|")).unwrap_or(end.len());
    let tail: String = end[..cut].iter().rev().copied().collect::<Vec<_>>().join(" ");
    let profile = f.profile.as_deref().unwrap_or_default();
    if aumid.contains("PrivateBrowsing") || title.contains("InPrivate") || says_private(&tail) || says_private(profile) {
        return Bar::Private;
    }
    let known = match stem(program).as_str() {
        // These say it in the title, and the first of them in every language with the same word.
        "msedge" | "firefox" | "librewolf" | "waterfox" | "floorp" | "zen" => true,
        // Here only that button does.
        "chrome" | "chromium" | "brave" | "thorium" => f.profile.is_some_and(|p| !p.trim().is_empty()),
        _ => false,
    };
    if !known {
        return Bar::Unsure;
    }
    match f.address.filter(|a| !f.typing && !a.trim().is_empty()) {
        Some(address) => Bar::Page { address, others: f.tabs.into_iter().filter(|t| !t.1 && !t.0.trim().is_empty()).map(|t| t.0).collect() },
        None => Bar::Unseen,
    }
}

/// Last words of the name of something that lets in whoever has it.
const KEYS: [&str; 16] = ["token", "key", "code", "sig", "signature", "auth", "session", "sessionid", "sid", "ticket", "password", "pwd", "secret", "jwt", "otp", "credential"];

/// An address as a step keeps it, and whether something that looked like a key was taken off. `None` if it is none of the web.
pub fn clean(typed: &str) -> Option<(String, bool)> {
    let whole = address(typed)?;
    let (scheme, rest) = whole.split_once("://")?;
    let (host, after) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let (before, hash) = after.split_once('#').map_or((after, None), |(a, h)| (a, Some(h)));
    let (path, query) = before.split_once('?').map_or((before, None), |(p, q)| (p, Some(q)));
    let name = |p: &str| p.split('=').next().unwrap_or_default().to_ascii_lowercase().replace(['-', '_', '.'], "");
    let secret = |p: &&str| {
        let (n, value) = (name(p), p.split_once('=').map_or("", |v| v.1));
        !value.is_empty() && KEYS.iter().any(|k| n.ends_with(k)) || !secrets::parts(p).is_empty()
    };
    let server = host.rsplit_once('@').map_or(host, |h| h.1);
    let mut cut = server != host;
    let mut keep = |all: &str| {
        let left: Vec<&str> = all.split('&').filter(|p| !secret(p)).collect();
        let less = left.len() < all.split('&').count();
        cut |= less;
        left.join("&")
    };
    let query = query.map(&mut keep).filter(|q| !q.is_empty());
    // Behind it is the place on the page, and now and then what a service has sent back.
    let hash = hash.map(|h| if h.contains('=') { keep(h) } else { h.to_string() }).filter(|h| !h.is_empty());
    let out = format!("{scheme}://{server}{path}{}{}", query.map(|q| format!("?{q}")).unwrap_or_default(), hash.map(|h| format!("#{h}")).unwrap_or_default());
    Some((address(&out)?, cut))
}
/// The port of an address on this computer.
pub(super) fn local(url: &str) -> Option<u16> {
    let whole = address(url)?;
    let host = whole.split_once("://")?.1.split(['/', '?', '#']).next()?;
    let (name, port) = host.rsplit_once(':').unwrap_or((host, if whole.starts_with("https") { "443" } else { "80" }));
    ["localhost", "127.0.0.1", "[::1]", "0.0.0.0"].contains(&name).then(|| port.parse().ok()).flatten()
}

/// The path of a `file:` address, as Windows writes it.
pub fn from_file(url: &str) -> Option<String> {
    let rest = url.get(..7).filter(|s| s.eq_ignore_ascii_case("file://")).map(|_| &url[7..])?;
    let text = decoded(rest)?;
    let path = match text.strip_prefix('/') {
        Some(p) => {
            let mut c = p.chars();
            let drive = c.next().filter(char::is_ascii_alphabetic)?;
            format!("{}{}", drive.to_ascii_uppercase(), c.as_str())
        }
        None => format!("\\\\{text}"),
    };
    let path = path.replace('/', "\\");
    (crate::steps::absolute(&path) && !path.chars().any(crate::scanned::hidden)).then_some(path)
}
fn decoded(t: &str) -> Option<String> {
    let b = t.as_bytes();
    let (mut out, mut i) = (Vec::with_capacity(b.len()), 0);
    while i < b.len() {
        let pair = (b[i] == b'%').then(|| t.get(i + 1..i + 3)).flatten().and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(pair.unwrap_or(b[i]));
        i += if pair.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(profile: &str) -> Frame {
        Frame {
            address: Some("example.com".into()),
            profile: Some(profile.into()).filter(|p: &String| !p.is_empty()),
            tabs: vec![("A".into(), true), ("B".into(), false), (" ".into(), false)],
            ..Default::default()
        }
    }
    #[test]
    fn a_private_window_is_known_by_what_it_says() {
        for (program, aumid, title, profile) in [
            ("msedge.exe", "", "Something - [InPrivate] - Microsoft Edge", ""),
            ("firefox.exe", "", "Something — Mozilla Firefox Private Browsing", ""),
            ("firefox.exe", "", "Something — Navigation privée de Mozilla Firefox", ""),
            ("firefox.exe", "308046B0AF4A39CB;PrivateBrowsingAUMID", "Something — Mozilla Firefox", ""),
            ("chrome.exe", "", "Something - Google Chrome", "Incognito"),
            ("chrome.exe", "", "Something - Google Chrome", "Navigation privée"),
            ("chrome.exe", "", "Something - Google Chrome", "Incógnito"),
            ("chrome.exe", "", "Something - Google Chrome", "Инкогнито"),
            ("chrome.exe", "", "Something - Google Chrome", "シークレット"),
            ("chrome.exe", "", "Something - Google Chrome", "Ẩn danh"),
            ("chrome.exe", "", "Something - Google Chrome", "Gizli"),
        ] {
            assert_eq!(frame(program, aumid, title, seen(profile)), Bar::Private, "{title} {profile}");
        }
    }
    #[test]
    fn without_a_sign_the_address_is_left_alone() {
        assert_eq!(frame("chrome.exe", "", "Something - Google Chrome", seen("")), Bar::Unsure);
        assert_eq!(frame("vivaldi.exe", "", "Something - Vivaldi", seen("You")), Bar::Unsure);
        let page = Bar::Page { address: "example.com".into(), others: vec!["B".into()] };
        assert_eq!(frame("chrome.exe", "", "How private windows work - Google Chrome", seen("You")), page);
        assert_eq!(frame("firefox.exe", "308046B0AF4A39CB", "Private browsing explained — Mozilla Firefox", seen("")), page);
        assert_eq!(frame("msedge.exe", "", "Something - Microsoft Edge", Frame { typing: true, ..seen("") }), Bar::Unseen, "nobody has gone there yet");
    }
    #[test]
    fn what_lets_somebody_in_is_taken_off() {
        for (typed, left, cut) in [
            ("localhost:5173", "http://localhost:5173", false),
            ("github.com/a/b?tab=issues#top", "https://github.com/a/b?tab=issues#top", false),
            ("https://bob:hunter2@example.com/x", "https://example.com/x", true),
            ("https://a.example/hook?token=abc&x=1", "https://a.example/hook?x=1", true),
            ("https://a.example/hook?api_key=abc", "https://a.example/hook", true),
            ("https://a.example/#access_token=abc&y=1", "https://a.example/#y=1", true),
            ("https://a.example/#/orders/4", "https://a.example/#/orders/4", false),
            ("https://a.example/?q=a7Kq2Zx9Lm4Tb8Wd1Rf6a7Kq&p=2", "https://a.example/?p=2", true),
            ("https://a.example/?code=", "https://a.example/?code=", false),
        ] {
            assert_eq!(clean(typed), Some((left.into(), cut)), "{typed}");
        }
        for no in ["chrome://settings", "file:///C:/x", "how to bake bread", "about:blank"] {
            assert_eq!(clean(no), None, "{no}");
        }
    }
    #[test]
    fn a_page_of_this_computer_has_a_port() {
        let all = ["localhost:5173/a", "http://127.0.0.1:8000", "http://[::1]:3000/", "http://localhost/x", "https://example.com:8443"];
        assert_eq!(all.map(local), [Some(5173), Some(8000), Some(3000), Some(80), None]);
    }
    #[test]
    fn a_file_address_becomes_a_path() {
        assert_eq!(from_file("file:///c%3A/My%20shop/%C3%A9t%C3%A9").unwrap(), r"C:\My shop\été");
        assert_eq!(from_file("file:///D:/").unwrap(), r"D:\");
        assert_eq!(from_file("file://server/share/a").unwrap(), r"\\server\share\a");
        for no in ["https://a/b", "file:///etc", "file:///c%3A/a%E2%80%AEb", "file", "vscode-remote://wsl/home"] {
            assert!(from_file(no).is_none(), "{no}");
        }
    }
}
