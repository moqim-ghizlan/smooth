//! What went wrong, in words for whoever asked.
use super::Key;
use crate::i18n::tr;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fault {
    /// The key is refused, or may not do this.
    Key,
    /// Too much was asked in too short a time, or there is no money left. The services use one code for both.
    Limit,
    /// The question is not taken as it is.
    Question,
    /// More than the model can read, or the service takes.
    Large,
    /// There is no such model, or nothing at this address.
    Unknown,
    /// Something answers, but it is no service for this.
    Strange,
    /// It has a problem of its own.
    Down,
    /// Nobody answers, or not to the end.
    Offline,
}
impl Fault {
    pub fn text(self) -> &'static str {
        match self {
            Fault::Key => tr("The service refuses this key"),
            Fault::Limit => tr("Too many requests, or no credit left"),
            Fault::Question => tr("The service did not accept this request"),
            Fault::Large => tr("This is too long for the model"),
            Fault::Unknown => tr("The service does not know this model"),
            Fault::Strange => tr("No compatible service at this address"),
            Fault::Down => tr("The service has a problem right now"),
            Fault::Offline => tr("No connection to the service"),
        }
    }
    /// Whether the same may work a little later. Only the user says so: every try can cost money.
    pub fn may_pass(self) -> bool {
        matches!(self, Fault::Limit | Fault::Down | Fault::Offline)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Failure {
    pub fault: Fault,
    /// What the service says about it, in its own words, or nothing.
    pub said: String,
}
impl Failure {
    pub fn new(fault: Fault) -> Failure {
        Failure { fault, said: String::new() }
    }
    /// An answer with another code than 200. Services like to repeat what they were sent, so the key is taken out of it.
    pub fn read(code: u32, body: &[u8], key: Option<&Key>) -> Failure {
        let text = String::from_utf8_lossy(body);
        let v = serde_json::from_str::<Value>(&text).unwrap_or_default();
        // Google puts it into a list now and then.
        let v = v.get(0).unwrap_or(&v);
        let mut f = Failure::told(code, v, key);
        // Plain words are fine. A page for a browser is not.
        if f.said.is_empty() && v.is_null() && !text.trim_start().starts_with(['<', '{', '[']) {
            f.said = clean(&text, key);
        }
        f
    }
    /// The same for one that comes in the middle of an answer, where there may be no code.
    pub(super) fn told(code: u32, v: &Value, key: Option<&Key>) -> Failure {
        let e = v.get("error").unwrap_or(v);
        let said = e.as_str().or_else(|| e["message"].as_str()).or_else(|| v["message"].as_str()).unwrap_or("");
        let names = [&e["type"], &e["code"], &e["status"], &e["details"]].map(|n| n.as_str().map_or_else(|| n.to_string(), str::to_string)).join(" ").to_lowercase();
        let named = |all: &[&str]| all.iter().any(|n| names.contains(n));
        let low = said.to_lowercase();
        let says = |all: &[&str]| all.iter().any(|n| low.contains(n));
        // Where the code is the same for everything, the name of the error tells more.
        let fault = if named(&["api_key_invalid", "authentication_error", "permission_error", "invalid_api_key"]) {
            Fault::Key
        } else if named(&["billing_error", "credit_balance", "insufficient_quota", "rate_limit", "resource_exhausted"]) || says(&["credit balance"]) {
            Fault::Limit
        } else if named(&["context_length_exceeded", "request_too_large"]) || says(&["prompt is too long", "maximum context length", "exceeds the maximum number of tokens"]) {
            Fault::Large
        } else {
            let code = if code == 200 { e["code"].as_u64().map_or(500, |c| c as u32) } else { code };
            match code {
                401 | 403 => Fault::Key,
                402 | 429 => Fault::Limit,
                404 => Fault::Unknown,
                413 => Fault::Large,
                300..=399 => Fault::Strange,
                400..=499 => Fault::Question,
                _ => Fault::Down,
            }
        };
        Failure { fault, said: clean(said, key) }
    }
}

/// On one line, without signs nobody sees, and not longer than somebody reads.
fn clean(said: &str, key: Option<&Key>) -> String {
    // Only the beginning is shown, and the key could be cut in half at its end. So that comes after.
    let said: String = said.chars().take(4000).collect();
    let said = key.map_or(said.clone(), |k| without(&said, k.secret()));
    let shown = |c: char| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
    let line: String = said.chars().filter(|c| shown(*c)).map(|c| if c.is_control() { ' ' } else { c }).collect();
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= 300 {
        return line;
    }
    line.chars().take(299).chain(['…']).collect()
}
/// Some show the beginning and the end of the key, with stars in between. So every word goes that has a piece of it.
fn without(said: &str, key: &str) -> String {
    const HIDDEN: &str = "•••";
    const PIECE: usize = 8;
    let said = if key.len() >= 4 { said.replace(key, HIDDEN) } else { said.into() };
    if key.len() < PIECE {
        return said;
    }
    let part = |c: char| c.is_ascii_alphanumeric() || "_-.*•…/+=".contains(c);
    let tells = |w: &str| {
        let ends = |a: &str| w.starts_with(&a[..3]) || w.ends_with(&a[a.len() - 3..]) || w.trim_end_matches('.').ends_with(&a[a.len() - 3..]);
        key.as_bytes().windows(PIECE).any(|p| w.as_bytes().windows(PIECE).any(|x| x == p)) || ["**", "..", "…", "••"].iter().any(|s| w.contains(s)) && w != HIDDEN && ends(key)
    };
    let mut out = String::new();
    let mut rest = said.as_str();
    while let Some(at) = rest.find(part) {
        let end = rest[at..].find(|c| !part(c)).map_or(rest.len(), |n| at + n);
        out += &rest[..at];
        out += if tells(&rest[at..end]) { HIDDEN } else { &rest[at..end] };
        rest = &rest[end..];
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key() -> Key {
        Key::given(&["sk", "proj", "a7Kq2Zx9Lm4Tb8Wd1Rf6"].join("-")).unwrap()
    }
    #[test]
    fn every_code_has_a_meaning() {
        for (code, fault) in [
            (302, Fault::Strange),
            (400, Fault::Question),
            (401, Fault::Key),
            (402, Fault::Limit),
            (403, Fault::Key),
            (404, Fault::Unknown),
            (409, Fault::Question),
            (413, Fault::Large),
            (429, Fault::Limit),
            (500, Fault::Down),
            (503, Fault::Down),
            (529, Fault::Down),
        ] {
            assert_eq!(Failure::read(code, b"", None), Failure::new(fault), "{code}");
        }
        assert!(Fault::Limit.may_pass() && Fault::Down.may_pass() && !Fault::Key.may_pass() && !Fault::Question.may_pass());
    }
    #[test]
    fn the_name_of_an_error_says_more_than_its_code() {
        let read = |code, t: &str| Failure::read(code, t.as_bytes(), None);
        let google = r#"[{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT","details":[{"@type":"type.googleapis.com/google.rpc.ErrorInfo","reason":"API_KEY_INVALID"}]}}]"#;
        assert_eq!(read(400, google), Failure { fault: Fault::Key, said: "API key not valid. Please pass a valid API key.".into() });
        assert_eq!(read(400, r#"{"type":"error","error":{"type":"invalid_request_error","message":"Your credit balance is too low"}}"#).fault, Fault::Limit);
        assert_eq!(read(400, r#"{"error":{"message":"x","type":"invalid_request_error","code":"context_length_exceeded"}}"#).fault, Fault::Large);
        assert_eq!(read(400, r#"{"error":{"message":"x","type":"invalid_request_error","code":null}}"#).fault, Fault::Question);
        assert_eq!(read(404, r#"{"error":"model 'x' not found"}"#), Failure { fault: Fault::Unknown, said: "model 'x' not found".into() });
        assert_eq!(read(500, "<html><body>Oh</body>").said, "", "no page for a browser");
        assert_eq!(read(502, "bad\u{202e}\r\n gateway").said, "bad gateway");
    }
    #[test]
    fn what_a_service_says_is_short_and_has_no_key_in_it() {
        let k = key();
        let whole = k.secret();
        for said in [
            format!("Incorrect API key provided: {whole}. You can find it at https://a.example."),
            format!("Incorrect API key provided: {}********{}. See https://a.example.", &whole[..8], &whole[whole.len() - 4..]),
            format!("Incorrect API key provided: {}**********{}", &whole[..3], &whole[whole.len() - 4..]),
            format!("Bearer {whole}"),
            format!("The key '{}' is wrong", &whole[4..20]),
            format!("The key ...{}", &whole[whole.len() - 4..]),
            format!("{}{whole}", "x".repeat(290)),
        ] {
            let body = serde_json::json!({ "error": { "message": said } }).to_string();
            let f = Failure::read(401, body.as_bytes(), Some(&k));
            assert!(f.said.contains("•••"), "{}", f.said);
            for n in 0..whole.len() - 6 {
                assert!(!f.said.contains(&whole[n..n + 6]), "{}", f.said);
            }
            assert!(!f.said.contains("1Rf6"), "{}", f.said);
        }
        let long = Failure::read(400, serde_json::json!({ "error": { "message": "é".repeat(5000) } }).to_string().as_bytes(), Some(&k));
        assert_eq!((long.said.chars().count(), long.said.chars().last()), (300, Some('…')));
        let plain = Failure::read(400, br#"{"error":{"message":"The model gpt-x does not exist... see https://a.example/docs."}}"#, Some(&k));
        assert_eq!(plain.said, "The model gpt-x does not exist... see https://a.example/docs.");
    }
}
