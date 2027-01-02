//! What to show of a QR code that was read. Nobody can see where a code leads before it is read, so an address is only offered when it
//! is plain which site it opens, and what is secret is not shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Scanned {
    /// An address that may be opened, and how it is shown: always with the site, which is what counts.
    Link(String),
    Text(String),
    /// The name of a network. Its password is in the code as well.
    Network(String),
    /// What makes login codes. Whoever has it can make them too.
    Secret,
}
impl Scanned {
    pub fn new(t: &str) -> Scanned {
        let small = t.to_ascii_lowercase();
        // Also several in one, as they are moved to another phone.
        if small.contains("otpauth") {
            return Scanned::Secret;
        }
        if small.trim_start().starts_with("wifi:") {
            return Scanned::Network(shown(&network(&t.trim_start()[5..])));
        }
        address(t).map_or_else(|| Scanned::Text(shown(t)), Scanned::Link)
    }
    /// Whether it must not be kept anywhere.
    pub fn secret(&self) -> bool {
        matches!(self, Scanned::Network(_) | Scanned::Secret)
    }
}

/// Control characters, and those that nobody sees or that turn the direction of what follows.
pub(crate) fn hidden(c: char) -> bool {
    let unseen = ['\u{ad}', '\u{61c}', '\u{180e}', '\u{feff}', '\u{3164}', '\u{ffa0}'].contains(&c);
    unseen || c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
}
/// The beginning in one line, without anything hidden.
fn shown(t: &str) -> String {
    let head: String = t.chars().take(1000).map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| !hidden(*c)).collect();
    cut(&head.split_whitespace().collect::<Vec<_>>().join(" "), 200)
}
fn cut(t: &str, most: usize) -> String {
    if t.chars().count() <= most {
        t.into()
    } else {
        t.chars().take(most - 1).chain(['…']).collect()
    }
}

/// The site and the beginning of the path, if it is an address of the web and nothing about it is odd.
fn address(t: &str) -> Option<String> {
    const MOST: usize = 46;
    let rest = ["https://", "http://"].iter().find_map(|s| t.get(..s.len()).filter(|p| p.eq_ignore_ascii_case(s)).and(t.get(s.len()..)))?;
    // A browser reads `\` as `/`, which moves the end of the site.
    if t.chars().any(|c| c.is_whitespace() || hidden(c) || c == '\\') {
        return None;
    }
    let (site, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    // `bank.example@other.example` opens the other one, and with `%` the letters are not those that are seen.
    let plain = site.chars().all(|c| c.is_alphanumeric() || "-._:[]".contains(c)) && site.chars().any(char::is_alphanumeric);
    if !plain {
        return None;
    }
    let n = site.chars().count();
    // Who owns a site is at its end.
    let site = if n > MOST { ['…'].into_iter().chain(site.chars().skip(n + 1 - MOST)).collect() } else { site.to_string() };
    let left = MOST.saturating_sub(n).max(2);
    Some(if path.len() < 2 { site } else { site + &cut(path, left) })
}

/// `T:WPA;S:name;P:password;;`, with `\` before what is meant as it is.
fn network(t: &str) -> String {
    let mut parts = vec![String::new()];
    let mut all = t.chars();
    while let Some(c) = all.next() {
        match (c, parts.last_mut()) {
            (';', _) => parts.push(String::new()),
            ('\\', Some(p)) => p.extend(all.next()),
            (c, Some(p)) => p.push(c),
            _ => {}
        }
    }
    let name = parts.iter().find_map(|p| p.get(..2).filter(|k| k.eq_ignore_ascii_case("s:")).and(p.get(2..)));
    name.unwrap_or_default().trim_matches('"').into()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn link(t: &str) -> Option<String> {
        match Scanned::new(t) {
            Scanned::Link(s) => Some(s),
            _ => None,
        }
    }
    #[test]
    fn only_plain_addresses_of_the_web_can_be_opened() {
        assert_eq!(link("https://example.com").unwrap(), "example.com");
        assert_eq!(link("HTTP://EXAMPLE.COM/A").unwrap(), "EXAMPLE.COM/A");
        assert_eq!(link("https://example.com:8080/").unwrap(), "example.com:8080");
        assert_eq!(link("http://[::1]/x").unwrap(), "[::1]/x");
        assert_eq!(link("https://żółw.example/ż?q=日本").unwrap(), "żółw.example/ż?q=日本");
        for t in [
            "javascript:alert(1)",
            "file:///C:/Windows/System32/calc.exe",
            "ms-settings:display",
            "tel:+48123",
            "mailto:a@b.example",
            "ftp://example.com",
            "https:/example.com",
            "https://",
            "https:///a",
            "http://?x",
            " https://example.com",
            "https://example.com ",
            "https://example.com/a b",
            "https://example.com/\n",
            "https://example.com/\u{0}",
            "https://example.com/\u{202e}gpj.exe",
            "https://exam\u{200b}ple.com",
            "https://bank.example@evil.example/",
            "https://evil.example\\@bank.example/",
            "https://evil%2eexample/",
            "x https://example.com",
            "example.com",
        ] {
            assert_eq!(link(t), None, "{t}");
        }
    }
    #[test]
    fn the_site_is_always_there_to_read() {
        let long = format!("https://bank.example.other.example/{}", "login/".repeat(330));
        let s = link(&long).unwrap();
        assert!(s.starts_with("bank.example.other.example/login/") && s.ends_with('…') && s.chars().count() == 46, "{s}");
        // Too long for anywhere: then the end of it, which says whose it is.
        let s = link(&format!("https://www.bank.example.{}evil.example/login", "a.".repeat(60))).unwrap();
        assert!(s.starts_with('…') && s.contains("a.evil.example/"), "{s}");
    }
    #[test]
    fn secrets_are_not_shown() {
        for t in ["otpauth://totp/Me?secret=ABC", "OTPAUTH://TOTP/ME?SECRET=ABC", " otpauth://x", "otpauth-migration://offline?data=ABC"] {
            assert_eq!(Scanned::new(t), Scanned::Secret);
            assert!(Scanned::new(t).secret());
        }
        for (t, name) in [
            ("WIFI:T:WPA;S:At home;P:hush;;", "At home"),
            ("wifi:P:hush;S:At home;T:WPA;;", "At home"),
            (r"WIFI:S:a\;P\:b\\;P:hush;;", r"a;P:b\"),
            (r"WIFI:P:x\;S:hush;S:b;;", "b"),
            ("WIFI:P:hush;;", ""),
            ("WIFI:", ""),
            ("WIFI:S:\"0123\";P:hush", "0123"),
            ("WIFI:ż\\", ""),
        ] {
            assert_eq!(Scanned::new(t), Scanned::Network(name.into()), "{t}");
            assert!(Scanned::new(t).secret());
        }
        assert!(!Scanned::new("a").secret() && !Scanned::new("https://example.com").secret());
    }
    #[test]
    fn a_text_is_shown_clean_and_not_too_long() {
        assert_eq!(Scanned::new("a\r\n b\u{0}\u{202e}c\u{200b}"), Scanned::Text("a bc".into()));
        assert_eq!(Scanned::new(""), Scanned::Text(String::new()));
        let Scanned::Text(t) = Scanned::new(&"ż".repeat(5000)) else { panic!() };
        assert_eq!(t.chars().count(), 200);
    }
}
