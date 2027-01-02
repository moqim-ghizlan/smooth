//! Steps as somebody writes them by hand: a kind, and one or two fields of text. What cannot be written there stays as it is.
use crate::steps::{line, Shell, What};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    App,
    Server,
    Command,
    Pages,
    Port,
    Pause,
}
impl Kind {
    pub const ALL: [Kind; 6] = [Kind::App, Kind::Server, Kind::Command, Kind::Pages, Kind::Port, Kind::Pause];

    /// `None` for what this version does not understand.
    pub fn of(what: &What) -> Option<Kind> {
        Some(match what {
            What::App { .. } => Kind::App,
            What::Run { lasts: true, .. } => Kind::Server,
            What::Run { .. } => Kind::Command,
            What::Pages { .. } => Kind::Pages,
            What::Port { .. } => Kind::Port,
            What::Pause { .. } => Kind::Pause,
            What::Other(_) => return None,
        })
    }
    /// An empty one to begin with.
    pub fn empty(self) -> What {
        match self {
            Kind::App => What::App { target: String::new(), args: vec![] },
            Kind::Server | Kind::Command => What::Run { line: String::new(), shell: Shell::PowerShell, shown: false, lasts: self == Kind::Server },
            Kind::Pages => What::Pages { browser: None, urls: vec![] },
            Kind::Port => What::Port { port: 0, within: WITHIN },
            Kind::Pause => What::Pause { secs: 1 },
        }
    }
    /// Whether it works in a folder.
    pub fn has_folder(self) -> bool {
        matches!(self, Kind::App | Kind::Server | Kind::Command)
    }
}
const WITHIN: u32 = 60;

/// What is in the fields of a step: the main one and the other, if there is another.
pub fn texts(what: &What) -> [String; 2] {
    let number = |n: u32| if n == 0 { String::new() } else { n.to_string() };
    match what {
        What::App { target, args } => [target.clone(), line(args)],
        What::Run { line, .. } => [line.clone(), String::new()],
        What::Pages { browser, urls } => [urls.join(" "), browser.clone().unwrap_or_default()],
        What::Port { port, within } => [number((*port).into()), number(*within)],
        What::Pause { secs } => [secs.to_string(), String::new()],
        What::Other(_) => Default::default(),
    }
}
/// The same step with what is in the fields now.
pub fn with(what: &What, [main, more]: [&str; 2]) -> What {
    let (main, more) = (main.trim(), more.trim());
    match what {
        // Nothing was changed there, and nobody has to take it apart again.
        What::App { args, .. } => What::App { target: main.into(), args: if line(args) == more { args.clone() } else { words(more) } },
        What::Run { shell, shown, lasts, .. } => What::Run { line: main.into(), shell: *shell, shown: *shown, lasts: *lasts },
        What::Pages { .. } => What::Pages { browser: Some(more).filter(|b| !b.is_empty()).map(String::from), urls: main.split_whitespace().map(String::from).collect() },
        What::Port { .. } => What::Port { port: main.parse().unwrap_or(0), within: more.parse().unwrap_or(WITHIN) },
        What::Pause { .. } => What::Pause { secs: main.parse().unwrap_or(0) },
        What::Other(v) => What::Other(v.clone()),
    }
}

/// Takes a line apart into arguments as most programs of Windows do; the way back from `steps::line`.
pub fn words(text: &str) -> Vec<String> {
    let mut out = vec![];
    let mut all = text.chars().peekable();
    loop {
        while all.next_if(|c| c.is_whitespace()).is_some() {}
        if all.peek().is_none() {
            return out;
        }
        let (mut word, mut inside) = (String::new(), false);
        while let Some(c) = all.next_if(|c| inside || !c.is_whitespace()) {
            match c {
                '\\' => {
                    let mut n = 1;
                    while all.next_if_eq(&'\\').is_some() {
                        n += 1;
                    }
                    // Only in front of a quote they mean something else than themselves.
                    if all.peek() == Some(&'"') {
                        word.extend(std::iter::repeat_n('\\', n / 2));
                        if n % 2 == 1 {
                            all.next();
                            word.push('"');
                        }
                    } else {
                        word.extend(std::iter::repeat_n('\\', n));
                    }
                }
                '"' => inside = !inside,
                c => word.push(c),
            }
        }
        out.push(word);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_come_back_the_way_they_were() {
        let all = ["-n", r"C:\My shop\", r#"say "hi""#, "", r#"a\"b"#, r"\\server\x", "tab\tin it", "ż"].map(String::from);
        assert_eq!(words(&line(&all)), all);
        assert_eq!(words(r#"  -n   C:\shop "two words" "#), ["-n", r"C:\shop", "two words"]);
        assert_eq!(words("\"never closed"), ["never closed"]);
        assert!(words("  ").is_empty());
    }
    #[test]
    fn what_is_in_the_fields_makes_the_step() {
        for kind in Kind::ALL {
            let what = kind.empty();
            assert_eq!(Kind::of(&what), Some(kind));
            let [a, b] = texts(&what);
            assert_eq!(with(&what, [&a, &b]), what, "{kind:?}: looking at it changes nothing");
        }
        assert_eq!(with(&Kind::App.empty(), [" code ", "-n ."]), What::App { target: "code".into(), args: vec!["-n".into(), ".".into()] });
        assert_eq!(with(&Kind::Pages.empty(), ["localhost:1  localhost:2", ""]), What::Pages { browser: None, urls: vec!["localhost:1".into(), "localhost:2".into()] });
        assert_eq!(with(&Kind::Port.empty(), ["5173", "no"]), What::Port { port: 5173, within: 60 });
        assert_eq!(with(&Kind::Port.empty(), ["99999", ""]), What::Port { port: 0, within: 60 }, "which is a problem, and is said");
        let run = What::Run { line: "a".into(), shell: Shell::Cmd, shown: true, lasts: true };
        assert_eq!(with(&run, ["b", ""]), What::Run { line: "b".into(), shell: Shell::Cmd, shown: true, lasts: true });
    }
    #[test]
    fn what_is_not_understood_stays() {
        let other = What::Other(serde_json::json!({"do": "fly"}));
        assert_eq!((with(&other, ["a", "b"]), Kind::of(&other)), (other.clone(), None));
    }
}
