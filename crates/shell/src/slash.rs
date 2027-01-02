//! The commands of the chat: the list above its field, and what they do. Which there are and what a text means is decided in `core::slash`.
//! What they answer is said above the field and never written into the conversation, so it cannot be sent with the next question.
//!
//! `offered` and `slash_line` know nothing of the chat or its field. Whatever else takes commands can use them, too.
use crate::acts::At;
use crate::app::{App, Tick};
use crate::chat::{Do, PANEL};
use crate::jobs::{self, Msg};
use crate::runs::aim;
use crate::state::*;
use crate::views::{self, topic};
use crate::win;
use smooth_core::edit::TextBox;
use smooth_core::i18n::{exact, pair, tr};
use smooth_core::search::{plain, score};
use smooth_core::slash::{hint, read, token, Book, Entry, Kind, Line, Part, Takes, Token, Why};
use smooth_core::stats::Process;
use smooth_core::steps::{address, line};
use smooth_core::{quickadd, runs::Live, runs::Wish};
use smooth_platform::files::Hit as Found;
use smooth_platform::{runs, stats, util};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// More than that nobody reads through.
const MOST: usize = 60;
/// What stands for the answer that is being written among all that can be stopped.
const ANSWER: &str = "answer";

/// What the views see of it.
#[derive(Default)]
pub struct Shown {
    /// Whoever changes it only has to mark `topic::CHAT`.
    pub book: Book,
    pub open: Option<Open>,
    pub said: Option<Said>,
    /// What was found for the letters behind an `@`.
    found: (String, Vec<File>),
    /// The list that Escape has closed stays closed until another letter is written.
    shut: Option<Token>,
    /// What was in the field the last time: its text, the caret, and the conversation.
    seen: (String, usize, u64),
    /// Enter was for the list. While it is held down it is for nothing else.
    held: bool,
}
pub struct Open {
    pub token: Token,
    pub rows: Vec<Row>,
    pub chosen: Option<usize>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Title(&'static str),
    Command(Entry),
    Value(Value),
}
/// Something that can be written behind a command, or behind an `@`.
#[derive(Clone, Debug, PartialEq)]
pub struct Value {
    /// What it is, whatever it is called.
    pub key: String,
    pub name: String,
    pub detail: String,
    pub icon: IconRef,
}
#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub name: String,
    pub path: String,
}
/// `shop clone code chrome`: the name of a workspace, and the apps that are to go into it. Both may be missing.
fn cloned(text: &str) -> Option<(String, String)> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let at = words.iter().position(|w| ["clone", "cloner", "cloné"].contains(&w.to_lowercase().as_str()))?;
    Some((words[..at].join(" "), words[at + 1..].join(" ")))
}
/// What is written behind a command. `key`: which one it is, if that is known.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Arg {
    pub text: String,
    pub key: Option<String>,
}
/// A line above the field, until something is written.
#[derive(Clone)]
pub struct Said {
    pub text: String,
    /// Something is in the way.
    pub bad: bool,
    pub button: Option<(&'static str, Act)>,
}
impl Said {
    pub fn new(text: impl Into<String>) -> Said {
        Said { text: text.into(), bad: false, button: None }
    }
    pub fn bad(text: impl Into<String>) -> Said {
        Said { bad: true, ..Said::new(text) }
    }
}
/// What has become of a command.
pub enum Done {
    /// There is nothing to say, or somebody else says it.
    Quiet,
    Said(Said),
    /// It did nothing for that reason, and the text is still wanted.
    Wrong(Said),
    /// The same, but it has to be said with what: this is the text to go on with.
    Ask(String),
}

impl Done {
    fn wrong(why: &str) -> Done {
        Done::Wrong(Said::bad(why))
    }
    fn ask(e: &Entry) -> Done {
        Done::Ask(format!("/{} ", e.name))
    }
}
impl Row {
    pub fn key(&self) -> &str {
        match self {
            Row::Title(_) => "",
            Row::Command(e) => &e.id,
            Row::Value(v) => &v.key,
        }
    }
}
impl Shown {
    /// What the keyboard would take, for those who cannot see it.
    pub fn chosen(&self) -> Option<String> {
        let o = self.open.as_ref()?;
        Some(match o.rows.get(o.chosen?)? {
            Row::Title(t) => t.to_string(),
            Row::Command(e) => format!("{}, {}", e.name, e.about),
            Row::Value(v) if v.detail.is_empty() => v.name.clone(),
            Row::Value(v) => format!("{}, {}", v.name, v.detail),
        })
    }
    pub fn hint(&self, text: &str) -> Option<String> {
        hint(&self.book, text)
    }
}
impl State {
    /// Whether a command does something now, and what stands in the way.
    pub fn barred(&self, e: &Entry) -> Option<&'static str> {
        match () {
            _ if !e.on => Some(tr("Off")),
            _ if e.ai && !self.assistant.ready => Some(tr("Needs a key")),
            _ => None,
        }
    }
    /// Whether the button and Enter would do something: send, or carry out a command.
    pub fn can_go(&self) -> bool {
        self.can_send() || read(&self.chat.slash.book, self.draft(Field::Chat)) != Line::Text
    }
}

/// All that could be meant, before anything of it is written.
fn all(st: &State, kind: Kind) -> Vec<Value> {
    let value = |key: String, name: &str, detail: &str, icon| Value { key, name: name.into(), detail: detail.into(), icon };
    let glyph = |g| IconRef::Glyph(g);
    use crate::ui::g;
    match kind {
        Kind::Space => st.workspaces.iter().map(|w| value(w.id.to_string(), &w.name, if st.live(w.id).is_some_and(Live::alive) { tr("Running") } else { "" }, glyph(g::LAYERS))).collect(),
        Kind::Running => {
            let answer = st.chat.all.turn().map(|_| value(ANSWER.into(), tr("The answer being written"), "", glyph(g::CHAT)));
            answer.into_iter().chain(alive(st).map(|l| value(l.workspace.id.to_string(), &l.workspace.name, &views::runs::summary(l), glyph(g::PLAY)))).collect()
        }
        Kind::App => st.apps.iter().map(|a| value(a.id.clone(), &a.name, "", IconRef::App(a.id.clone()))).collect(),
        Kind::Page => Page::ALL.iter().enumerate().map(|(n, p)| (n, views::settings::page(*p))).map(|(n, (icon, name))| value(n.to_string(), name, "", glyph(icon))).collect(),
        Kind::Mode => {
            let on = st.cfg.mode().map(|m| m.name.as_str());
            let modes = st.cfg.modes.list.iter().map(|m| value(m.name.clone(), &m.name, if on == Some(&m.name) { tr("On") } else { "" }, glyph(g::MOON)));
            modes.chain(on.map(|_| value(String::new(), tr("Off"), "", glyph(g::CLOSE)))).collect()
        }
        Kind::Model => st.assistant.models.iter().map(|m| value(m.id.clone(), &m.name, if m.id == st.cfg.assistant.model { tr("On") } else { "" }, glyph(g::CHAT))).collect(),
        Kind::File => files(st),
        Kind::Address | Kind::Port | Kind::Time | Kind::Line | Kind::Text => vec![],
    }
}
/// Those that match what is written, the best first.
pub fn values(st: &State, kind: Kind, typed: &str) -> Vec<Value> {
    let mut all = all(st, kind);
    if !typed.trim().is_empty() {
        let mut scored: Vec<_> = all.into_iter().filter_map(|v| Some((score(typed, &v.name)?, v))).collect();
        scored.sort_by_key(|x| std::cmp::Reverse(x.0));
        all = scored.into_iter().map(|x| x.1).collect();
    }
    all.truncate(MOST);
    all
}
/// The recent ones, and what was found by name.
fn files(st: &State) -> Vec<Value> {
    let recent = st.recent.iter().filter(|_| st.cfg.search.recent).map(|(name, path)| File { name: name.clone(), path: path.clone() });
    let mut out: Vec<Value> = vec![];
    for f in recent.chain(st.chat.slash.found.1.iter().cloned()) {
        if !out.iter().any(|v| v.key.eq_ignore_ascii_case(&f.path)) {
            let folder = f.path.rsplit_once('\\').map_or("", |p| p.0).to_string();
            out.push(Value { icon: IconRef::File(f.path.clone()), key: f.path, name: f.name, detail: folder });
        }
    }
    out
}
fn alive(st: &State) -> impl Iterator<Item = &Live> {
    st.runs.iter().filter(|l| l.alive())
}
/// What to offer for what is being written, and which of it Enter would take.
fn rows(st: &State, t: &Token) -> (Vec<Row>, Option<usize>) {
    let book = &st.chat.slash.book;
    match &t.what {
        Part::Name if t.typed.is_empty() => {
            let (first, rest) = book.menu(&st.habits.favourites());
            let mut out: Vec<Row> = first.into_iter().map(Row::Command).collect();
            let mut group = None;
            for e in rest {
                if group.replace(e.group) != Some(e.group) {
                    out.push(Row::Title(e.group.title()));
                }
                out.push(Row::Command(e));
            }
            (out, Some(0))
        }
        Part::Name => (book.find(&t.typed).into_iter().map(Row::Command).collect(), Some(0)),
        Part::Value(id, kind) => {
            let all = values(st, *kind, &t.typed);
            // With nothing written yet, Enter means the command as it is, if that means anything.
            let alone = t.typed.trim().is_empty() && book.by_id(id).is_some_and(|e| matches!(e.takes, Takes::Maybe(_)));
            (all.into_iter().map(Row::Value).collect(), (kind.closed() && !alone).then_some(0))
        }
        Part::Mention => (values(st, Kind::File, &t.typed).into_iter().map(Row::Value).collect(), (!t.typed.is_empty()).then_some(0)),
    }
}
/// The list for it, if there is anything to choose from.
pub fn offered(st: &State, token: Token) -> Option<Open> {
    let (rows, chosen) = rows(st, &token);
    (!rows.is_empty()).then_some(Open { token, rows, chosen })
}
/// The next one that can be chosen, round and round.
fn next(rows: &[Row], from: Option<usize>, down: bool) -> Option<usize> {
    let n = rows.len();
    let start = from.unwrap_or(if down { n.checked_sub(1)? } else { 0 });
    (1..=n).map(|i| if down { (start + i) % n } else { (start + n - i) % n }).find(|i| !matches!(rows[*i], Row::Title(_)))
}

impl App {
    /// Asked before anything is painted: what is being written may be something else by now.
    pub fn watch_slash(&mut self) {
        let here = self.panel() == Some(&PANEL) && self.st.field == Some(Field::Chat) && !self.st.chat.list;
        if !here {
            let gone = self.panel() != Some(&PANEL);
            let s = &mut self.st.chat.slash;
            (s.shut, s.held) = (None, false);
            s.found = Default::default();
            if gone {
                s.said = None;
            }
            if s.open.take().is_some() {
                self.dirty |= topic::CHAT;
            }
            return;
        }
        let Some(t) = self.st.drafts.get(&Field::Chat) else { return };
        let (text, caret) = (t.display_text(), t.display_caret());
        let marks = !t.composing() && t.selection().0 != t.selection().1;
        let now = (text, caret, self.st.chat.all.shown().id);
        let changed = now != self.st.chat.slash.seen;
        if !changed && self.dirty == 0 {
            return;
        }
        let new = (!marks).then(|| token(&self.st.chat.slash.book, &now.0, caret)).flatten();
        if changed {
            let s = &mut self.st.chat.slash;
            // The field is empty after a command has done its work, and what it said has to stay then.
            if s.seen.2 != now.2 || s.seen.0 != now.0 && !now.0.is_empty() {
                s.said = None;
            }
            s.seen = now;
            if let Some(Token { what: Part::Mention, typed, .. }) = &new {
                let typed = typed.clone();
                self.ask_files(&typed);
            }
        }
        let s = &self.st.chat.slash;
        if s.shut.is_some() && s.shut != new {
            self.st.chat.slash.shut = None;
        }
        let s = &self.st.chat.slash;
        let open = new.filter(|t| s.shut.as_ref() != Some(t)).and_then(|t| {
            let mut new = offered(&self.st, t)?;
            // What was chosen stays so while the rest changes around it.
            if let Some(key) = s.open.as_ref().filter(|o| o.token == new.token).and_then(|o| Some(o.rows[o.chosen?].key())) {
                new.chosen = new.rows.iter().position(|r| r.key() == key).or(new.chosen);
            }
            Some(new)
        });
        let was = |o: &Option<Open>| o.as_ref().map(|o| (o.rows.clone(), o.chosen));
        if was(&open) != was(&s.open) {
            self.dirty |= topic::CHAT;
        }
        self.st.chat.slash.open = open;
    }
    /// A key while somebody writes in the chat; `true` if it was for the list.
    pub fn slash_key(&mut self, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        if self.st.field != Some(Field::Chat) || self.focus.is_some() || self.st.chat.list {
            return false;
        }
        self.watch_slash();
        let s = &mut self.st.chat.slash;
        let enter = k == VK_RETURN && !shift;
        // One that is held down would first take something from the list and then do it, or send what is left.
        if enter && win::repeats() && (s.held || s.open.is_some() || s.seen.0.starts_with(['/', '／'])) {
            return true;
        }
        s.held = enter && s.seen.0.starts_with(['/', '／']);
        let Some(o) = &mut s.open else { return false };
        match k {
            VK_ESCAPE => {
                s.shut = Some(o.token.clone());
                s.open = None;
            }
            VK_UP | VK_DOWN if !ctrl && !shift => o.chosen = next(&o.rows, o.chosen, k == VK_DOWN),
            VK_TAB if !shift && !ctrl => {
                let key = o.rows[o.chosen.unwrap_or(0)].key().to_string();
                self.slash_pick(&key, true, self.keyboard());
            }
            VK_RETURN if enter && !ctrl => {
                let Some(key) = o.chosen.map(|n| o.rows[n].key().to_string()) else { return false };
                s.held = true;
                self.slash_pick(&key, false, self.keyboard());
            }
            _ => return false,
        }
        self.dirty |= topic::CHAT;
        true
    }
    /// Take that one from the list. `fill`: only write it down.
    pub fn slash_pick(&mut self, key: &str, fill: bool, at: At) {
        if self.composing() {
            self.cancel_ime();
        }
        self.set_field(Some(Field::Chat));
        self.watch_slash();
        // The text may have changed since the list was painted.
        let Some((t, row)) = self.st.chat.slash.open.as_ref().and_then(|o| Some((o.token.clone(), o.rows.iter().find(|r| r.key() == key && !matches!(r, Row::Title(_)))?.clone()))) else { return };
        let behind: String = self.st.draft(Field::Chat).chars().skip(t.to).collect();
        match (row, &t.what) {
            (Row::Command(e), _) if self.st.barred(&e).is_some() => {
                if !fill {
                    self.act(Act::Open(What::Settings(Page::Assistant)), at);
                }
            }
            (Row::Command(e), _) => {
                let whole = [e.name.as_str(), e.english].iter().any(|n| !n.is_empty() && plain(n) == plain(&t.typed));
                let alone = behind.trim().is_empty();
                if !fill && alone && (e.takes == Takes::Nothing || whole && matches!(e.takes, Takes::Maybe(_))) {
                    return self.slash_go(e, Arg::default(), at);
                }
                let space = e.takes != Takes::Nothing && !behind.starts_with(char::is_whitespace);
                self.slash_write(&t, &format!("/{}{}", e.name, if space { " " } else { "" }));
                if !space && !behind.is_empty() {
                    // On to what it takes.
                    if let Some(d) = self.st.drafts.get_mut(&Field::Chat) {
                        d.place(d.caret + 1, false);
                    }
                }
            }
            (Row::Value(v), Part::Value(id, _)) => {
                self.slash_write(&t, &v.name);
                if let Some(e) = self.st.chat.slash.book.by_id(id).filter(|_| !fill) {
                    self.slash_go(e, Arg { text: v.name, key: Some(v.key) }, at);
                }
            }
            (Row::Value(v), _) => {
                let space = if behind.starts_with(char::is_whitespace) { "" } else { " " };
                self.slash_write(&t, &format!("@{}{space}", v.name));
                self.slash_say(Said::new(tr("Only the name of the file is sent, not what is in it")));
            }
            (Row::Title(_), _) => {}
        }
    }
    fn slash_write(&mut self, t: &Token, with: &str) {
        let Some(d) = self.st.drafts.get_mut(&Field::Chat) else { return };
        d.place(t.from, false);
        d.place(t.to, true);
        d.insert_lines(with, usize::MAX);
        self.dirty |= topic::EDIT;
        self.edited(Field::Chat);
    }

    /// Somebody wants to send what is in the field. `true` if that is no message, and nothing may be sent.
    pub fn slash_send(&mut self, at: At) -> bool {
        let text = self.st.draft(Field::Chat).to_string();
        if read(&self.st.chat.slash.book, &text) == Line::Text {
            return false;
        }
        self.slash_field(|a| a.slash_line(&text, at).unwrap_or(Done::Quiet));
        true
    }
    /// Carry out the command somebody has picked.
    fn slash_go(&mut self, e: Entry, arg: Arg, at: At) {
        self.slash_field(|a| a.slash_do(&e, &arg, at));
    }
    /// The field is empty before something is done, as that may close the panel, and has its text again if it came to nothing.
    fn slash_field(&mut self, does: impl FnOnce(&mut App) -> Done) {
        let was = self.st.drafts.insert(Field::Chat, Default::default());
        self.edited(Field::Chat);
        self.dirty |= topic::EDIT | topic::CHAT;
        let done = does(self);
        let back = match &done {
            Done::Quiet | Done::Said(_) => None,
            Done::Wrong(_) => was,
            Done::Ask(text) => Some(TextBox::new(text)),
        };
        if let Some(t) = back {
            self.st.drafts.insert(Field::Chat, t);
            self.edited(Field::Chat);
        }
        match done {
            Done::Said(s) | Done::Wrong(s) => self.slash_say(s),
            Done::Quiet | Done::Ask(_) => (self.st.chat.slash.said, self.st.chat.slash.shut) = (None, None),
        }
    }
    /// Carry out a line, wherever it was written. `None`: it is no command but a message.
    pub fn slash_line(&mut self, text: &str, at: At) -> Option<Done> {
        let held = |text: String| Done::Wrong(Said { button: Some((tr("Send it as a message"), Act::Chat(Do::AsIs))), ..Said::bad(text) });
        let named = |text: &str, e: &Entry| text.replace("{}", &e.name);
        let why = match read(&self.st.chat.slash.book, text) {
            Line::Text => return None,
            Line::Command(e, text) => {
                let same = e.takes.kind().filter(|k| k.closed() && !text.is_empty()).and_then(|k| all(&self.st, k).into_iter().find(|v| plain(&v.name) == plain(&text)));
                return Some(self.slash_do(&e, &Arg { text, key: same.map(|v| v.key) }, at));
            }
            Line::Held(w) => w,
        };
        Some(match why {
            Why::Missing(e) => match self.st.barred(&e) {
                Some(_) => self.closed(&e),
                None => Done::ask(&e),
            },
            Why::Off(e) => self.closed(&e),
            Why::Empty => held(tr("Write the name of a command behind the /").into()),
            Why::Unknown(None) => held(tr("There is no such command, so nothing was sent").into()),
            Why::Unknown(Some(e)) => held(named(tr("There is no such command, so nothing was sent. Did you mean /{}?"), &e)),
            Why::Lines => held(tr("One command at a time: there is more on the next lines").into()),
            Why::Extra(e) => held(named(tr("/{} takes nothing behind it"), &e)),
            Why::NotYet(e) => held(named(tr("/{} is not there yet"), &e)),
        })
    }
    /// It cannot be used, and that can be changed in the settings.
    fn closed(&self, e: &Entry) -> Done {
        let why = if e.on { tr("/{} needs a key for an AI") } else { tr("/{} is switched off") };
        Done::Wrong(Said { button: Some((tr("Settings"), Act::Open(What::Settings(Page::Assistant)))), ..Said::bad(why.replace("{}", &e.name)) })
    }
    /// Carry out a command, if it can be used, and remember which one it was. Never with what.
    pub fn slash_do(&mut self, e: &Entry, arg: &Arg, at: At) -> Done {
        if self.st.barred(e).is_some() {
            return self.closed(e);
        }
        let done = self.slash_run(e, arg, at);
        if matches!(done, Done::Quiet | Done::Said(_)) {
            self.st.habits.used(&e.id, util::now());
            self.unsaved.habits = true;
            self.after(Tick::Save, 500);
        }
        done
    }
    pub fn slash_say(&mut self, s: Said) {
        // What is written now is what it is about. The next other letter takes it away.
        self.watch_slash();
        crate::uia::announce(self, &s.text);
        self.st.chat.slash.said = Some(s);
        self.dirty |= topic::CHAT;
    }

    /// The only place where a command becomes something that happens. Nothing here may write into the conversation or ask a service.
    fn slash_run(&mut self, e: &Entry, arg: &Arg, at: At) -> Done {
        let nothing = || Done::wrong(&tr("Nothing is called “{}”").replace("{}", &arg.text));
        let id = arg.key.as_ref().and_then(|k| k.parse::<u64>().ok());
        match e.id.as_str() {
            "space" if arg.text.is_empty() => self.act(Act::Open(What::Workspaces), at),
            "space" => match id {
                Some(id) => self.act(Act::RunWorkspace(id, false), at),
                None => match cloned(&arg.text) {
                    Some((name, apps)) => self.clone_workspace(&name, &apps),
                    None => return nothing(),
                },
            },
            "windows" => match id.and_then(|id| self.st.workspaces.by_id(id)).map(|w| w.name.clone()) {
                Some(name) => self.arrange_windows(name),
                None => return nothing(),
            },
            "stop" => return self.slash_stop(e, arg, at),
            "status" => {
                let all: Vec<String> = alive(&self.st).map(|l| pair(&l.workspace.name, views::runs::summary(l))).collect();
                return Done::Said(Said::new(if all.is_empty() { tr("Nothing is running").into() } else { all.join("\n") }));
            }
            "port" => match arg.text.parse::<u16>() {
                Ok(port) if port > 0 => {
                    let link = self.link.clone();
                    util::thread("port", move || {
                        let held = runs::listener(port).map(|pid| stats::process(pid).unwrap_or_default());
                        // Of a program of somebody else Windows says nothing but that it answers.
                        let held = held.or_else(|| runs::answers(port).then(Process::default));
                        link.send(Msg::Port(port, held));
                    });
                }
                _ => return Done::wrong(tr("A port is a number from 1 to 65535")),
            },
            "open" => match &arg.key {
                Some(id) => self.act(Act::Launch(id.clone()), at),
                None => return nothing(),
            },
            "site" => match address(&arg.text) {
                Some(url) => self.act(Act::Url(url), at),
                None => return Done::wrong(tr("Only an address of the web can be opened")),
            },
            "chrome" | "edge" | "firefox" => {
                let Some(words) = pages(&arg.text) else { return Done::wrong(tr("Only an address of the web can be opened")) };
                let Some(program) = browser(&self.st, &e.id) else { return Done::wrong(tr("It is not installed")) };
                self.act(Act::Jump(program, words), at);
            }
            "settings" if arg.text.is_empty() => self.act(Act::Open(What::Settings(Page::General)), at),
            "settings" => match id.and_then(|n| Page::ALL.get(n as usize)) {
                Some(p) => self.act(Act::Open(What::Settings(*p)), at),
                None => return nothing(),
            },
            "timer" => match quickadd::duration(&arg.text).or_else(|| quickadd::timer(&arg.text)) {
                Some(secs) => {
                    self.act(Act::Timer(secs), at);
                    return Done::Said(Said::new(pair(tr("Timer"), exact(secs))));
                }
                None => return Done::wrong(tr("How long? For example 25, 10m or 1h 30")),
            },
            "event" if quickadd::noted(&arg.text, self.st.now).is_some() => self.act(Act::Jot(arg.text.clone(), false), at),
            "event" => return Done::wrong(tr("Say when: a day, a time or both")),
            "note" => {
                self.note_to_do(&arg.text);
                return Done::Said(Said::new(pair(tr("Added to your to-dos"), &arg.text)));
            }
            "mode" => match &arg.key {
                Some(name) => self.act(Act::UseMode(Some(name.clone()).filter(|n| !n.is_empty())), at),
                None => return nothing(),
            },
            "new" => {
                if self.panel() != Some(&PANEL) {
                    self.act(Act::Open(PANEL), at);
                    self.watch_chat();
                }
                self.do_chat(Do::New, at)
            }
            "model" => match &arg.key {
                Some(id) => {
                    self.act(Act::AiModel(id.clone()), at);
                    return Done::Said(Said::new(pair(tr("Model"), &arg.text)));
                }
                None => return nothing(),
            },
            _ => return Done::wrong(&tr("/{} is not there yet").replace("{}", &e.name)),
        }
        Done::Quiet
    }
    fn slash_stop(&mut self, e: &Entry, arg: &Arg, at: At) -> Done {
        let all = all(&self.st, Kind::Running);
        let which = match &arg.key {
            Some(k) => all.iter().find(|v| v.key == *k),
            None if !arg.text.is_empty() => None,
            // What is being written is what somebody in the chat wants to stop first.
            None => match &all[..] {
                [] => return Done::Said(Said::new(tr("Nothing is running"))),
                [v] => Some(v),
                [v, ..] if v.key == ANSWER => Some(v),
                _ => return Done::ask(e),
            },
        };
        let Some(v) = which else { return Done::wrong(&tr("Nothing is called “{}”").replace("{}", &arg.text)) };
        match v.key.parse() {
            Ok(id) => self.act(Act::Wish(id, Wish::Stop), at),
            Err(_) => self.end_chat(),
        }
        Done::Said(Said::new(pair(&v.name, tr("Stopping…"))))
    }
    /// Who listens at a port. `held`: without a name if Windows does not tell.
    pub fn slash_port(&mut self, port: u16, held: Option<Process>) {
        let name = tr("Port {}").replace("{}", &port.to_string());
        let said = match held {
            None => Said::new(pair(name, tr("Nothing listens there"))),
            Some(p) if p.exe.is_empty() => Said::new(pair(name, tr("A program that Windows does not name"))),
            Some(p) => {
                let text = pair(name, self.st.app_name(&p.exe));
                // Asks first, as the list of the programs does.
                let button = stats::may_end(&p).then(|| (tr("End task"), Act::Open(What::Menu(Menu::End(p)))));
                Said { button, ..Said::new(text) }
            }
        };
        if self.panel() == Some(&PANEL) {
            self.slash_say(said);
        } else {
            // It was asked from somewhere else, or the panel has gone in between.
            self.say(&said.text, "");
        }
    }
    /// Nothing can be asked without a key. What was written stays where it is.
    pub fn slash_keyless(&mut self) {
        let button = Some((tr("Settings"), Act::Open(What::Settings(Page::Assistant))));
        self.slash_say(Said { button, ..Said::bad(tr("Nothing was sent: that needs a key for an AI")) });
    }

    /// Look for files with these letters in their name. What is found comes to `slash_files`.
    fn ask_files(&mut self, typed: &str) {
        if typed.is_empty() {
            if self.st.cfg.search.recent {
                jobs::recent(&self.link);
            }
        } else {
            self.later(Tick::Files, 120);
        }
    }
    /// The letters behind an `@`, if that is where somebody is writing.
    pub fn slash_wants(&self) -> Option<String> {
        let o = token(&self.st.chat.slash.book, &self.st.chat.slash.seen.0, self.st.chat.slash.seen.1)?;
        (self.panel() == Some(&PANEL) && o.what == Part::Mention).then_some(o.typed)
    }
    /// The files for these letters. They come too late if others are there by now.
    pub fn slash_files(&mut self, typed: &str, all: Vec<File>) {
        if self.slash_wants().is_some_and(|t| t == typed) {
            self.st.chat.slash.found = (typed.into(), all);
            self.dirty |= topic::CHAT;
        }
    }
}
impl From<&Found> for File {
    fn from(f: &Found) -> File {
        File { name: f.name.clone(), path: f.path.clone() }
    }
}

/// The program of a browser, if Windows lists it.
fn browser(st: &State, id: &str) -> Option<String> {
    let called = if id == "edge" { "Microsoft Edge" } else { id };
    Some(aim(st, called)).filter(|a| !a.id.is_empty()).map(|a| a.open)
}
/// What a browser is given: one address, or nothing. Never an option, as an address begins with `http`.
fn pages(typed: &str) -> Option<String> {
    if typed.is_empty() {
        return Some(String::new());
    }
    Some(line(&[address(typed)?]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tests::state;
    use smooth_core::config::Mode;
    use smooth_platform::apps::App as Installed;

    fn names(all: &[Value]) -> Vec<&str> {
        all.iter().map(|v| v.name.as_str()).collect()
    }
    fn at(st: &State, text: &str) -> (Vec<Row>, Option<usize>) {
        rows(st, &token(&st.chat.slash.book, text, text.chars().count()).unwrap())
    }

    #[test]
    fn a_workspace_can_be_made_from_a_line() {
        let of = |t| cloned(t).map(|(n, a)| format!("{n}|{a}"));
        assert_eq!(of("my shop cloner vscode  chrome").as_deref(), Some("my shop|vscode chrome"));
        assert_eq!((of("clone").as_deref(), of("shop"), of("clones")), (Some("|"), None, None));
    }
    #[test]
    fn a_browser_only_gets_an_address() {
        assert_eq!(pages("").as_deref(), Some(""));
        assert_eq!(pages("example.com").as_deref(), Some("https://example.com"));
        for bad in ["--incognito", "-new-window x", "file:///c:/x", "javascript:alert(1)", r"C:\x.html", "example.com --app", "https://a\" --x"] {
            assert_eq!(pages(bad), None, "{bad}");
        }
        let mut st = state();
        assert_eq!(browser(&st, "chrome"), None);
        st.apps = vec![Installed { id: "Chrome".into(), name: "Google Chrome".into(), target: r"C:\G\chrome.exe".into(), ..Default::default() }];
        assert_eq!(browser(&st, "chrome").as_deref(), Some(r"C:\G\chrome.exe"));
        assert_eq!(browser(&st, "firefox"), None);
    }
    #[test]
    fn what_is_there_is_offered() {
        let mut st = state();
        st.cfg.modes.list = ["Work", "Travel"].map(|n| Mode { name: n.into(), ..Default::default() }).into();
        assert_eq!(names(&values(&st, Kind::Mode, "")), ["Work", "Travel"]);
        st.cfg.use_mode(Some("Work"));
        assert_eq!(names(&values(&st, Kind::Mode, "")), ["Work", "Travel", "Off"]);
        assert_eq!(names(&values(&st, Kind::Mode, "tra")), ["Travel"]);
        assert_eq!(values(&st, Kind::Page, "").len(), Page::ALL.len());
        assert!(values(&st, Kind::Running, "").is_empty() && values(&st, Kind::Line, "x").is_empty());
    }
    #[test]
    fn enter_takes_what_is_shown_as_chosen() {
        let mut st = state();
        st.cfg.modes.list = vec![Mode { name: "Work".into(), ..Default::default() }];
        let (all, first) = at(&st, "/");
        assert_eq!(first, Some(0));
        assert!(matches!(&all[8], Row::Title(_)) && all[..8].iter().all(|r| matches!(r, Row::Command(_))));
        assert_eq!(at(&st, "/mode ").1, Some(0), "it needs one");
        assert_eq!(at(&st, "/settings ").1, None, "it can do without");
        assert_eq!(at(&st, "/settings pri").1, Some(0));
        // Round and round, past the titles.
        assert_eq!((next(&all, Some(7), true), next(&all, Some(9), false), next(&all, Some(0), false)), (Some(9), Some(7), Some(all.len() - 1)));
        assert_eq!((next(&all, None, true), next(&[], None, true), next(&[], None, false)), (Some(0), None, None));
    }
    #[test]
    fn files_are_listed_once() {
        let mut st = state();
        st.recent = vec![("a.txt".into(), r"C:\One\a.txt".into())];
        let file = |p: &str| File { name: p.rsplit('\\').next().unwrap().into(), path: p.into() };
        st.chat.slash.found = ("a".into(), vec![file(r"c:\one\a.txt"), file(r"C:\Two\a.txt")]);
        let all = values(&st, Kind::File, "a");
        assert_eq!(all.iter().map(|v| v.detail.as_str()).collect::<Vec<_>>(), [r"C:\One", r"C:\Two"]);
        st.cfg.search.recent = false;
        assert_eq!(values(&st, Kind::File, "").len(), 2, "only those that were looked for");
        assert_eq!(at(&st, "see @").1, None, "a lone @ is sent as it is");
    }
    #[test]
    fn a_command_can_be_carried_out_without_a_model() {
        let mut st = state();
        let mut ask = st.chat.slash.book.by_id("note").unwrap();
        assert!(st.barred(&ask).is_none());
        ask.ai = true;
        assert!(st.barred(&ask).is_some(), "there is no key");
        st.assistant.ready = true;
        assert!(st.barred(&ask).is_none());
        ask.on = false;
        assert!(st.barred(&ask).is_some());
        st.assistant.ready = false;
        let mut can = |t: &str| {
            st.drafts.insert(Field::Chat, TextBox::new(t));
            (st.can_go(), st.can_send())
        };
        assert_eq!([can("hello"), can("/stop"), can("/foo"), can("/etc/hosts")], [(false, false), (true, false), (true, false), (false, false)]);
    }
}
