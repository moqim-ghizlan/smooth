//! The commands of the chat: what there is, what is being written, and whether a line is one of them. Whatever only looks like a command is
//! held back, so that a slip of the finger neither reaches a service nor does something.
use crate::i18n::tr;
use crate::search::{plain, score};
use std::collections::BTreeMap;

/// What belongs together in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Group {
    Projects,
    Computer,
    Web,
    Planning,
    Chat,
    /// Those the user has made.
    Own,
}
impl Group {
    pub const ALL: [Group; 6] = [Group::Projects, Group::Computer, Group::Web, Group::Planning, Group::Chat, Group::Own];
    pub fn title(self) -> &'static str {
        match self {
            Group::Projects => tr("Projects"),
            Group::Computer => tr("Computer"),
            Group::Web => tr("Web"),
            Group::Planning => tr("Planning"),
            Group::Chat => tr("Chat"),
            Group::Own => tr("My commands"),
        }
    }
}
/// What is written after the name, and so what can be offered for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Space,
    /// Something that is running.
    Running,
    App,
    Page,
    Mode,
    Model,
    Address,
    Port,
    Time,
    File,
    /// Words on one line.
    Line,
    /// Words on as many lines as somebody likes.
    Text,
}
impl Kind {
    /// Only what is in the list will do.
    pub fn closed(self) -> bool {
        matches!(self, Kind::Space | Kind::Running | Kind::App | Kind::Page | Kind::Mode | Kind::Model)
    }
    /// A file can be named in it.
    fn names_files(self) -> bool {
        matches!(self, Kind::Line | Kind::Text | Kind::File)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Takes {
    Nothing,
    One(Kind),
    /// It can do without.
    Maybe(Kind),
}
impl Takes {
    pub fn kind(self) -> Option<Kind> {
        match self {
            Takes::Nothing => None,
            Takes::One(k) | Takes::Maybe(k) => Some(k),
        }
    }
}

pub struct Command {
    /// Never shown and never another one: settings, new names and habits go by it.
    pub id: &'static str,
    pub group: Group,
    /// With its slash, so that it can have another translation than the same word elsewhere. Every language has its own.
    pub name: &'static str,
    pub about: &'static str,
    /// What to write behind it, as an example.
    pub hint: &'static str,
    pub takes: Takes,
    pub ai: bool,
    /// Something happens when it is used. Otherwise it only keeps its name.
    pub ready: bool,
    /// On before anybody has chosen. With too many of them nobody would find anything; the others are found by typing, and switched on.
    pub first: bool,
}
const fn local(id: &'static str, group: Group, name: &'static str, about: &'static str, takes: Takes, hint: &'static str) -> Command {
    Command { id, group, name, about, hint, takes, ai: false, ready: true, first: true }
}
use Kind::*;
use Takes::*;
/// One line for each. Nothing else has to know that there is another one, except what carries it out.
pub const COMMANDS: [Command; 18] = [
    local("space", Group::Projects, "/space", "Open a workspace", Maybe(Space), "The name of a workspace"),
    local("stop", Group::Projects, "/stop", "Stop what is running", Maybe(Running), "What to stop"),
    local("windows", Group::Projects, "/windows", "Put the windows of a workspace back", One(Space), "The name of a workspace"),
    local("status", Group::Projects, "/status", "Show what is running", Nothing, ""),
    local("port", Group::Projects, "/port", "Find out which program uses a port", One(Port), "3000"),
    local("open", Group::Computer, "/open", "Open an app", One(App), "The name of an app"),
    local("settings", Group::Computer, "/settings", "Open the settings", Maybe(Page), "A page of the settings"),
    local("mode", Group::Computer, "/mode", "Change the mode", One(Mode), "The name of a mode"),
    local("site", Group::Web, "/site", "Open a website", One(Address), "example.com"),
    local("chrome", Group::Web, "/chrome", "Open Chrome", Maybe(Address), "example.com"),
    local("edge", Group::Web, "/edge", "Open Edge", Maybe(Address), "example.com"),
    local("firefox", Group::Web, "/firefox", "Open Firefox", Maybe(Address), "example.com"),
    local("timer", Group::Planning, "/timer", "Start a timer", One(Time), "25, 10m, 1h 30"),
    local("event", Group::Planning, "/event", "Add an event", One(Line), "Dentist tomorrow 14:00"),
    local("note", Group::Planning, "/note", "Add a to-do", One(Line), "Buy milk"),
    local("new", Group::Chat, "/new", "Start a new conversation", Nothing, ""),
    local("model", Group::Chat, "/model", "Change the model", One(Model), "The name of a model"),
    Command { ready: false, ai: true, ..local("command", Group::Chat, "/command", "Ask for a command of the terminal", One(Text), "What it should do") },
];
/// In the list before anybody has used one.
const FIRST: [&str; 8] = ["space", "stop", "open", "site", "timer", "note", "status", "settings"];

/// One that the user has made.
#[derive(Clone, Debug, PartialEq)]
pub struct Own {
    /// Must not be one of `COMMANDS`, as `own:3` is not.
    pub id: String,
    /// Without the slash.
    pub name: String,
    pub about: String,
    pub hint: String,
    pub takes: Takes,
    pub ai: bool,
}
/// A command as it is now: in this language, with the name and the switch the user has given it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: String,
    pub group: Group,
    /// Without the slash.
    pub name: String,
    pub english: &'static str,
    pub about: String,
    pub hint: String,
    pub takes: Takes,
    pub ai: bool,
    pub ready: bool,
    pub on: bool,
}
/// All commands, and what the user has changed about them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Book {
    pub own: Vec<Own>,
    /// The ids of those that were switched on or off. Nothing is written down for the others, so a later version can choose for them.
    pub on: BTreeMap<String, bool>,
    /// Other names, without the slash, by the id.
    pub names: BTreeMap<String, String>,
}

/// How long a name may be.
const LONG: usize = 30;
/// A name can be typed: one word that does not read as a path.
pub fn good_name(name: &str) -> bool {
    name.starts_with(char::is_alphanumeric) && name.chars().count() <= LONG && !name.chars().any(|c| c.is_whitespace() || c.is_control() || "/／\\@＠".contains(c))
}
fn bare(name: &str) -> &str {
    name.trim_start_matches('/')
}

impl Book {
    /// Also those that are off, or not there yet.
    pub fn all(&self) -> Vec<Entry> {
        let on = |id: &str, first: bool| self.on.get(id).copied().unwrap_or(first);
        let ours = COMMANDS.iter().map(|c| Entry {
            id: c.id.into(),
            group: c.group,
            name: self.names.get(c.id).cloned().unwrap_or_else(|| bare(tr(c.name)).into()),
            english: bare(c.name),
            about: tr(c.about).into(),
            hint: if c.hint.is_empty() { String::new() } else { tr(c.hint).into() },
            takes: c.takes,
            ai: c.ai,
            ready: c.ready,
            on: on(c.id, c.first),
        });
        let own = self.own.iter().map(|o| Entry {
            id: o.id.clone(),
            group: Group::Own,
            name: self.names.get(&o.id).unwrap_or(&o.name).clone(),
            english: "",
            about: o.about.clone(),
            hint: o.hint.clone(),
            takes: o.takes,
            ai: o.ai,
            ready: true,
            on: on(&o.id, true),
        });
        ours.chain(own).collect()
    }
    /// Switch one on or off.
    pub fn switch(&mut self, id: &str, on: bool) {
        self.on.insert(id.into(), on);
    }
    pub fn switch_group(&mut self, group: Group, on: bool) {
        for e in self.all().into_iter().filter(|e| e.group == group) {
            self.switch(&e.id, on);
        }
    }
    pub fn by_id(&self, id: &str) -> Option<Entry> {
        self.all().into_iter().find(|e| e.id == id)
    }
    /// The one of that name. What the user sees goes before what is always understood, which is English.
    pub fn named(&self, word: &str) -> Option<Entry> {
        let (word, mut all) = (plain(word), self.all());
        let n = all.iter().position(|e| plain(&e.name) == word).or_else(|| all.iter().position(|e| !word.is_empty() && e.english == word))?;
        Some(all.swap_remove(n))
    }
    /// Whether a command could be called that.
    pub fn free(&self, id: &str, name: &str) -> bool {
        good_name(name) && self.named(name).is_none_or(|e| e.id == id)
    }
    /// What the letters behind the slash can mean, the best first.
    pub fn find(&self, typed: &str) -> Vec<Entry> {
        let by = |f: &dyn Fn(&Entry) -> Option<i32>| {
            let mut all: Vec<_> = self.all().into_iter().filter(|e| e.ready).filter_map(|e| f(&e).map(|s| (s, e))).collect();
            all.sort_by_key(|x| std::cmp::Reverse(x.0));
            all.into_iter().map(|x| x.1).collect::<Vec<_>>()
        };
        if typed.is_empty() {
            return by(&|_| Some(0));
        }
        // One that is off is only better than nothing when another one fits, too.
        let found = by(&|e| Some(score(typed, &e.name).max(score(typed, e.english).filter(|_| !e.english.is_empty()))? - if e.on { 0 } else { 2000 }));
        // Nobody knows all the names, but what one wants to do may be in the description.
        if found.is_empty() && typed.chars().count() > 2 {
            return by(&|e| score(typed, &e.about));
        }
        found
    }
    /// What to show before anything is typed: the most used ones, and the others by group. Without those that were never switched on.
    pub fn menu(&self, used: &[&str]) -> (Vec<Entry>, Vec<Entry>) {
        let all: Vec<_> = self.all().into_iter().filter(|e| e.ready && (e.on || self.on.contains_key(&e.id))).collect();
        let mut first: Vec<Entry> = vec![];
        for id in used.iter().chain(&FIRST) {
            if let Some(e) = all.iter().find(|e| e.id == *id && e.on && !first.contains(e)) {
                first.push(e.clone());
            }
            if first.len() == FIRST.len() {
                break;
            }
        }
        let rest = Group::ALL.iter().flat_map(|g| all.iter().filter(|e| e.group == *g)).filter(|e| !first.contains(e)).cloned().collect();
        (first, rest)
    }
    /// The one that was probably meant. Short words are too much alike for that.
    fn near(&self, word: &str) -> Option<Entry> {
        let word: Vec<char> = plain(word).chars().collect();
        let most = match word.len() {
            0..=3 => return None,
            4..=5 => 1,
            _ => 2,
        };
        let slips = |e: &Entry| [plain(&e.name), e.english.into()].iter().filter(|n| !n.is_empty()).map(|n| apart(&word, &n.chars().collect::<Vec<_>>())).min().unwrap_or(usize::MAX);
        self.all().into_iter().filter(|e| e.ready).map(|e| (slips(&e), e)).filter(|x| x.0 <= most).min_by_key(|x| x.0).map(|x| x.1)
    }
}
/// How many letters have to be put in, left out or changed. Two that have changed places are one slip.
fn apart(a: &[char], b: &[char]) -> usize {
    let wrong: Vec<usize> = (0..a.len().min(b.len())).filter(|i| a[*i] != b[*i]).collect();
    if let [i, j] = wrong[..] {
        if a.len() == b.len() && j == i + 1 && (a[i], a[j]) == (b[j], b[i]) {
            return 1;
        }
    }
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut left = std::mem::replace(&mut row[0], i + 1);
        for (j, y) in b.iter().enumerate() {
            let to = (left + (x != y) as usize).min(row[j] + 1).min(row[j + 1] + 1);
            left = std::mem::replace(&mut row[j + 1], to);
        }
    }
    row[b.len()]
}

/// Keyboards of East Asia also have wide signs.
fn slash(c: char) -> bool {
    matches!(c, '/' | '／')
}
fn at(c: char) -> bool {
    matches!(c, '@' | '＠')
}

/// What the caret is in.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Name,
    /// What a command takes, by its id.
    Value(String, Kind),
    /// The name of a file.
    Mention,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub what: Part,
    /// From where to where it stands in the text, in characters, its sign included.
    pub from: usize,
    pub to: usize,
    /// What of it is before the caret, without the sign.
    pub typed: String,
}
/// What is being written at `caret`, counted in characters, if it is something that can be completed.
pub fn token(book: &Book, text: &str, caret: usize) -> Option<Token> {
    let all: Vec<char> = text.chars().collect();
    let caret = caret.min(all.len());
    let piece = |from: usize, to: usize| all[from..to].iter().collect::<String>();
    let word = all.iter().position(|c| c.is_whitespace()).unwrap_or(all.len());
    let command = all.first().is_some_and(|c| slash(*c)) && !all[1..word.max(1)].iter().any(|c| slash(*c));
    if command && (1..=word).contains(&caret) {
        return Some(Token { what: Part::Name, from: 0, to: word, typed: piece(1, caret) });
    }
    let entry = command.then(|| book.named(&piece(1, word))).flatten().filter(|e| e.on && e.ready);
    let kind = entry.as_ref().and_then(|e| e.takes.kind());
    if entry.is_none() || kind.is_some_and(Kind::names_files) {
        let from = all[..caret].iter().rposition(|c| c.is_whitespace()).map_or(0, |n| n + 1);
        if all.get(from).is_some_and(|c| at(*c)) && from < caret && !all[from + 1..caret].iter().any(|c| at(*c)) {
            let to = all[caret..].iter().position(|c| c.is_whitespace()).map_or(all.len(), |n| caret + n);
            return Some(Token { what: Part::Mention, from, to, typed: piece(from + 1, caret) });
        }
    }
    let (from, to) = (word + 1, all.iter().position(|c| *c == '\n').unwrap_or(all.len()));
    if caret < from || caret > to {
        return None;
    }
    Some(Token { what: Part::Value(entry?.id, kind?), from, to, typed: piece(from, caret).trim_start().into() })
}
/// What to write next, while nothing of it is there yet.
pub fn hint(book: &Book, text: &str) -> Option<String> {
    let name = text.strip_prefix(slash)?.strip_suffix(' ')?.trim_end();
    book.named(name).filter(|e| e.on && e.ready && !e.hint.is_empty()).map(|e| e.hint)
}

/// What pressing Enter would mean.
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    /// A message like any other.
    Text,
    Command(Box<Entry>, String),
    /// Neither sent nor done.
    Held(Why),
}
#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    /// Only the sign.
    Empty,
    /// No command is called that. This one may have been meant.
    Unknown(Option<Box<Entry>>),
    /// It was switched off.
    Off(Box<Entry>),
    NotYet(Box<Entry>),
    /// It needs to know with what.
    Missing(Box<Entry>),
    /// It takes nothing, but more was written.
    Extra(Box<Entry>),
    /// Several lines for one that takes a single one: most of them were pasted unread.
    Lines,
}
pub fn read(book: &Book, text: &str) -> Line {
    // A space before it is enough to say that it is no command.
    let Some(rest) = text.strip_prefix(slash) else { return Line::Text };
    let word = rest.split(char::is_whitespace).next().unwrap_or_default();
    let close = |w: &str| book.named(w).or_else(|| book.near(w)).map(Box::new);
    if word.is_empty() || word == "?" {
        return match rest[word.len()..].split_whitespace().next() {
            None => Line::Held(Why::Empty),
            Some(w) => close(w).map_or(Line::Text, |e| Line::Held(Why::Unknown(Some(e)))),
        };
    }
    // A comment, or a pattern to search with.
    if !word.starts_with(char::is_alphanumeric) {
        return Line::Text;
    }
    // A path, unless its beginning is too much like a command.
    if let Some((first, _)) = word.split_once(slash) {
        return close(first).map_or(Line::Text, |e| Line::Held(Why::Unknown(Some(e))));
    }
    let Some(e) = book.named(word).map(Box::new) else { return Line::Held(Why::Unknown(close(word))) };
    let arg = rest[word.len()..].trim();
    let why = match e.takes {
        _ if !e.on => Why::Off,
        _ if !e.ready => Why::NotYet,
        t if rest.trim_end().contains('\n') && t.kind() != Some(Kind::Text) => return Line::Held(Why::Lines),
        Takes::Nothing if !arg.is_empty() => Why::Extra,
        Takes::One(_) if arg.is_empty() => Why::Missing,
        _ => return Line::Command(e, arg.into()),
    };
    Line::Held(why(e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{alone, locales};
    use std::collections::HashSet;

    fn own(id: &str, name: &str, takes: Takes) -> Own {
        Own { id: id.into(), name: name.into(), about: "Mine".into(), hint: String::new(), takes, ai: true }
    }
    /// As it is in French, without waiting for the translation.
    fn french() -> Book {
        let names = [("space", "espace"), ("windows", "fenêtres"), ("timer", "minuteur"), ("settings", "paramètres"), ("status", "état")];
        Book { names: names.map(|(a, b)| (a.to_string(), b.to_string())).into(), ..Default::default() }
    }
    fn ids(all: &[Entry]) -> Vec<&str> {
        all.iter().map(|e| e.id.as_str()).collect()
    }
    /// `=id` for what runs, `text`, or why it is held.
    fn said(book: &Book, text: &str) -> String {
        let id = |e: &Entry| e.id.clone();
        match read(book, text) {
            Line::Text => "text".into(),
            Line::Command(e, a) if a.is_empty() => format!("={}", e.id),
            Line::Command(e, a) => format!("={} [{a}]", e.id),
            Line::Held(Why::Empty) => "empty".into(),
            Line::Held(Why::Lines) => "lines".into(),
            Line::Held(Why::Unknown(None)) => "unknown".into(),
            Line::Held(Why::Unknown(Some(e))) => format!("unknown, {}?", id(&e)),
            Line::Held(Why::Off(e)) => format!("off {}", id(&e)),
            Line::Held(Why::NotYet(e)) => format!("not yet {}", id(&e)),
            Line::Held(Why::Missing(e)) => format!("missing {}", id(&e)),
            Line::Held(Why::Extra(e)) => format!("extra {}", id(&e)),
        }
    }

    #[test]
    fn every_name_can_be_typed_in_every_language() {
        let ids: HashSet<_> = COMMANDS.iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), COMMANDS.len(), "an id is used twice");
        assert!(FIRST.iter().all(|f| COMMANDS.iter().any(|c| c.id == *f && c.ready)));
        for l in locales() {
            let mut names = HashSet::new();
            for c in &COMMANDS {
                let name = l.text(c.name);
                assert!(name.starts_with('/') && good_name(bare(name)), "{}: {name}", l.name());
                assert!(names.insert(plain(name)), "{}: two commands are called {name}", l.name());
            }
        }
        // Nobody may have to guess which of two is meant: English is understood next to any other language.
        let english: HashSet<_> = COMMANDS.iter().map(|c| plain(c.name)).collect();
        assert_eq!(english.len(), COMMANDS.len());
        assert!(COMMANDS.iter().all(|c| bare(c.name) == plain(bare(c.name)) && (c.takes == Nothing) == c.hint.is_empty()));
    }
    #[test]
    fn a_command_goes_by_its_name_and_by_the_english_one() {
        let _g = alone();
        let b = french();
        for w in ["fenêtres", "fenetres", "FENÊTRES", "windows", "Windows"] {
            assert_eq!(b.named(w).map(|e| e.id).as_deref(), Some("windows"), "{w}");
        }
        assert_eq!((b.named(""), b.named("fen")), (None, None));
        // What the user sees wins.
        let b = Book { names: [("open", "ouvrir"), ("note", "open")].map(|(a, b)| (a.to_string(), b.to_string())).into(), ..Default::default() };
        assert_eq!(b.named("open").unwrap().id, "note");
    }
    #[test]
    fn commands_are_found_while_typing() {
        let _g = alone();
        let b = french();
        assert_eq!(ids(&b.find("esp"))[0], "space");
        assert_eq!(ids(&b.find("min"))[0], "timer");
        assert_eq!(ids(&b.find("tim"))[0], "timer");
        assert_eq!(ids(&b.find("parametres"))[0], "settings");
        assert_eq!(ids(&b.find("website")), ["site"], "by what it does");
        assert_eq!(b.find("").len(), COMMANDS.iter().filter(|c| c.ready).count());
        assert!(!ids(&b.find("command")).contains(&"command"), "what does nothing yet is not offered");
        assert!(b.find("zzzz").is_empty());
    }
    #[test]
    fn the_most_used_come_first() {
        let _g = alone();
        let b = Book { on: [("stop".to_string(), false)].into(), own: vec![own("own:1", "deploy", Nothing)], ..Default::default() };
        let (first, rest) = b.menu(&["port", "gone", "own:1", "stop"]);
        assert_eq!(ids(&first), ["port", "own:1", "space", "open", "site", "timer", "note", "status"]);
        assert_eq!(first.len() + rest.len(), b.find("").len());
        assert!(rest.iter().any(|e| e.id == "stop" && !e.on), "it stays in sight, but not in front");
        let order: Vec<_> = rest.iter().map(|e| Group::ALL.iter().position(|g| *g == e.group)).collect();
        assert!(order.is_sorted());
    }
    #[test]
    fn a_whole_group_can_be_switched() {
        let _g = alone();
        let mut b = Book::default();
        b.switch_group(Group::Web, false);
        assert_eq!(b.all().iter().filter(|e| !e.on).map(|e| e.group).collect::<HashSet<_>>(), [Group::Web].into());
        assert_eq!(ids(&b.find("site")), ["site"], "it can still be found");
        // `/e` is the beginning of two.
        let e = b.find("e");
        assert!(e.iter().position(|e| e.id == "event") < e.iter().position(|e| e.id == "edge"));
        b.switch_group(Group::Web, true);
        assert!(b.all().iter().all(|e| e.on));
    }
    #[test]
    fn what_only_looks_like_a_command_is_not_sent_by_mistake() {
        let _g = alone();
        let b = french();
        let cases = [
            ("", "text"),
            ("hello", "text"),
            (" /note x", "text"),
            ("see /note", "text"),
            ("/etc/hosts what is this?", "text"),
            ("/usr/bin/env", "text"),
            ("/c/Users", "text"),
            ("//", "text"),
            ("// note: later", "text"),
            ("/* a */", "text"),
            ("/^a+$/", "text"),
            ("/ 2 = 4", "text"),
            ("/", "empty"),
            ("/?", "empty"),
            ("/  \n", "empty"),
            ("/ espace", "unknown, space?"),
            ("/ note code 4512", "unknown, note?"),
            ("/note/code", "unknown, note?"),
            ("/foo", "unknown"),
            ("/config.json what is this?", "unknown"),
            ("/minuter 10", "unknown, timer?"),
            ("/ntoe code 4512", "unknown, note?"),
            ("/notes code 4512", "unknown, note?"),
            ("/espace", "=space"),
            ("／espace　Shop", "=space [Shop]"),
            ("/espace  My project ", "=space [My project]"),
            ("/new", "=new"),
            ("/new plan for a budget", "extra new"),
            ("/note", "missing note"),
            ("/note voir @a.pdf", "=note [voir @a.pdf]"),
            ("/command list the files", "not yet command"),
            ("/port 3000\n", "=port [3000]"),
            ("/port 3000\n/stop\n/new", "lines"),
            ("/new\n/stop", "lines"),
        ];
        for (text, want) in cases {
            assert_eq!(said(&b, text), want, "{text:?}");
        }
    }
    #[test]
    fn the_user_changes_what_there_is() {
        let _g = alone();
        let mut b = Book { own: vec![own("own:1", "traduis", One(Text)), own("own:2", "ship", Nothing)], ..Default::default() };
        assert_eq!(said(&b, "/traduis un\ndeux"), "=own:1 [un\ndeux]");
        b.switch("own:2", false);
        b.switch("open", false);
        assert_eq!((said(&b, "/ship"), said(&b, "/open x")), ("off own:2".into(), "off open".into()));
        b.names.insert("note".into(), "todo".into());
        assert_eq!((said(&b, "/todo milk"), said(&b, "/note milk")), ("=note [milk]".into(), "=note [milk]".into()));
        assert!(b.free("own:3", "brief") && b.free("note", "todo") && b.free("note", "note"));
        for bad in ["todo", "Note", "ship", "", "two words", "a/b", "@a", "-x", &"x".repeat(31)] {
            assert!(!b.free("own:3", bad), "{bad}");
        }
    }

    /// The caret is where the `|` is.
    fn at_caret(b: &Book, marked: &str) -> Option<(String, String, String)> {
        let caret = marked.chars().position(|c| c == '|').unwrap();
        let text = marked.replacen('|', "", 1);
        token(b, &text, caret).map(|t| {
            let what = match t.what {
                Part::Name => "name".to_string(),
                Part::Value(id, k) => format!("{id} {k:?}"),
                Part::Mention => "file".into(),
            };
            (what, t.typed, text.chars().skip(t.from).take(t.to - t.from).collect())
        })
    }
    #[test]
    fn the_caret_is_in_something_that_can_be_completed() {
        let _g = alone();
        let b = french();
        let cases = [
            ("/|", "name", "", "/"),
            ("/es|pace Shop", "name", "es", "/espace"),
            ("／é|", "name", "é", "／é"),
            ("/espace |", "space Space", "", ""),
            ("/espace My pr|oject", "space Space", "My pr", "My project"),
            ("/espace  a|", "space Space", "a", " a"),
            ("/note see @rap|port.pdf now", "file", "rap", "@rapport.pdf"),
            ("/note see @a |", "note Line", "see @a ", "see @a "),
            ("@|", "file", "", "@"),
            ("héé 👋🏽 ＠b|", "file", "b", "＠b"),
            ("one\n@two|", "file", "two", "@two"),
            ("/etc/hosts @a|", "file", "a", "@a"),
        ];
        for (text, what, typed, all) in cases {
            assert_eq!(at_caret(&b, text), Some((what.into(), typed.into(), all.into())), "{text}");
        }
        let none = ["|/espace", "//|", "/etc/|", " /esp|", "me@exam|ple.com", "@a@b|", "|@a", "hello|", "/foo bar|", "/new x|", "/espace a\nb|", "/port @a|b", "/command x|", "|"];
        for text in none.into_iter().filter(|t| !t.starts_with("/port")) {
            assert_eq!(at_caret(&b, text), None, "{text}");
        }
        assert_eq!(at_caret(&b, "/port @a|b").unwrap().0, "port Port", "no file there");
        assert!(token(&b, "/espace", 99).is_some());
    }
    #[test]
    fn the_hint_is_there_until_something_is_written() {
        let _g = alone();
        let b = french();
        assert_eq!(hint(&b, "/minuteur ").as_deref(), Some("25, 10m, 1h 30"));
        assert!([" /timer ", "/minuteur", "/minuteur 1", "/new ", "/foo ", "/command ", "timer "].iter().all(|t| hint(&b, t).is_none()));
    }
}
