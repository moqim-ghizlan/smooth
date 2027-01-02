//! The conversations with an AI: what was said, which one is there when the chat opens, and what of it goes along with the next
//! question. Nothing here touches the disk or the network; `shell/chat.rs` does.
use crate::ai::{Ask, Call, CallResult, Event, Failure, Fault, Model, Part, Thought, Tool, Turn, Who, Why};
use crate::date::Date;
use crate::deeds::Deed;
use crate::edit::joined;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// So many conversations are kept, and those with a star on top of that.
pub const MOST: usize = 200;
/// Pictures in one message.
pub const PICTURES: usize = 4;
/// The number of no conversation. What is being written and was not sent yet is kept under it.
pub const DRAFT: u64 = 0;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chat {
    pub id: u64,
    pub title: String,
    /// In seconds since 1970, as everywhere here.
    pub made: i64,
    pub used: i64,
    /// It has a star, and stays.
    pub kept: bool,
    pub turns: Vec<Said>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Said {
    pub who: Who,
    #[serde(default)]
    pub parts: Vec<Piece>,
    #[serde(default)]
    pub at: i64,
    #[serde(default)]
    pub state: State,
    /// What the service counted for the whole conversation up to here, in tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u32>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Piece {
    Text(String),
    /// A picture of this conversation, by its number.
    Picture(u32),
    Call(Call),
    Result(CallResult),
    Thought(Thought),
    /// What Smooth did because of a call, or what it asks first.
    Deed(Deed),
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Whole,
    /// Still being written. In a file it means that nobody was there for the end.
    Coming,
    Stopped,
    /// The model had no room left for the rest.
    Long,
    Refused,
    /// Smooth has ended it: too many calls, or the same one again after it was refused.
    Halted,
    Failed(Failure),
}

impl Said {
    pub fn new(who: Who, parts: Vec<Piece>, at: i64) -> Said {
        Said { who, parts, at, state: State::Whole, size: None }
    }
    /// All that was said in words.
    pub fn text(&self) -> String {
        let texts = self.parts.iter().filter_map(|p| if let Piece::Text(t) = p { Some(t.as_str()) } else { None });
        texts.collect::<Vec<_>>().join("\n\n")
    }
    pub fn pictures(&self) -> impl Iterator<Item = u32> + '_ {
        self.parts.iter().filter_map(|p| if let Piece::Picture(n) = p { Some(*n) } else { None })
    }
    /// Nothing came before it went wrong.
    pub fn silent(&self) -> bool {
        self.parts.iter().all(|p| matches!(p, Piece::Thought(_)) || matches!(p, Piece::Text(t) if t.trim().is_empty()))
    }
}

/// What a conversation is called: the beginning of the first line. An AI would find a better one, but nobody has asked it to.
pub fn title(text: &str) -> String {
    const LONG: usize = 60;
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    let line: String = line.chars().take(4 * LONG).map(|c| if c.is_control() { ' ' } else { c }).collect();
    let chars: Vec<char> = line.split_whitespace().collect::<Vec<_>>().join(" ").chars().collect();
    if chars.len() <= LONG {
        return chars.into_iter().collect();
    }
    let end = (1..LONG).rev().find(|i| !joined(&chars, *i)).unwrap_or(LONG);
    chars[..end].iter().collect::<String>().trim_end().to_string() + "…"
}

impl Chat {
    pub fn is_empty(&self) -> bool {
        self.turns.is_empty()
    }
    /// From its file. Whoever was writing then is not writing any more.
    pub fn settle(&mut self) {
        for s in self.turns.iter_mut().filter(|s| s.state == State::Coming) {
            s.state = State::Stopped;
        }
        // What was on a card then may not be right any more.
        self.interrupt("Smooth was closed before this was decided", self.used);
    }
    /// For another answer to the same question. What was done stays.
    fn make_room(&mut self) {
        while self.turns.last().is_some_and(|s| s.who == Who::Model && !s.parts.iter().any(|p| matches!(p, Piece::Call(_) | Piece::Deed(_)))) {
            self.turns.pop();
        }
    }
    fn head(&self) -> Head {
        Head { id: self.id, title: self.title.clone(), made: self.made, used: self.used, kept: self.kept }
    }
    /// A number for the next picture. One that is gone does not come back.
    fn next_picture(&self) -> u32 {
        self.turns.iter().flat_map(Said::pictures).max().map_or(1, |n| n.saturating_add(1))
    }
    /// What goes along with a question. An error is never told to the model as if it were an answer, and a question that got
    /// nothing but an error stays out with it: what the service does not take, such as a picture, would be in its way forever.
    /// The last question always goes along; that is the one being asked.
    pub fn sent(&self) -> Vec<&Said> {
        let failed = |s: &Said| s.who == Who::Model && matches!(s.state, State::Failed(_) | State::Refused) && s.silent();
        let all = &self.turns;
        let last = all.iter().rposition(Said::asks);
        let out = |i: usize| failed(&all[i]) || Some(i) != last && all[i].asks() && all.get(i + 1).is_some_and(failed);
        (0..all.len()).filter(|i| !out(*i)).map(|i| &all[i]).collect()
    }
    /// Whether the model has to read a picture.
    pub fn shows_pictures(&self) -> bool {
        self.sent().iter().any(|s| s.pictures().next().is_some())
    }
    /// All of it as a question. `picture` gives the bytes of one; one that is lost is left out. Without `tools` nothing is said about
    /// those that were used before: some services refuse that, and the names of workspaces stay here.
    pub fn ask(&self, system: String, tools: Vec<Tool>, picture: impl Fn(u32) -> Option<Arc<[u8]>>) -> Ask {
        let part = |p: &Piece| match p {
            Piece::Text(t) => Some(Part::Text(t.clone())),
            Piece::Picture(n) => picture(*n).map(|bytes| Part::Image { kind: "image/png", bytes }),
            Piece::Call(_) | Piece::Result(_) | Piece::Thought(_) | Piece::Deed(_) if tools.is_empty() => None,
            Piece::Call(c) => Some(Part::Call(c.clone())),
            Piece::Result(r) => Some(Part::Result(r.clone())),
            Piece::Thought(t) => Some(Part::Thought(t.clone())),
            Piece::Deed(d) => d.told().map(Part::Text),
        };
        let turns = self.sent().into_iter().map(|s| Turn { who: s.who, parts: s.parts.iter().filter_map(part).collect() });
        let turns = turns.filter(|t| !t.parts.is_empty()).collect();
        Ask { system, turns, tools }
    }
    /// About how many tokens it has: what the service said last, and an estimate for what came after.
    pub fn size(&self) -> u32 {
        let sent = self.sent();
        let (told, from) = sent.iter().enumerate().rev().find_map(|(i, s)| Some((s.size?, i + 1))).unwrap_or((0, 0));
        let tools = |s: &Said| {
            let of = |p: &Piece| match p {
                Piece::Call(c) => weight(&c.args, 0),
                Piece::Result(r) => weight(&r.text, 0),
                _ => 0,
            };
            s.parts.iter().map(of).fold(0, u32::saturating_add)
        };
        sent[from..].iter().map(|s| weight(&s.text(), s.pictures().count()).saturating_add(tools(s))).fold(told, u32::saturating_add)
    }
}

/// About how many tokens something is, rather too many than too few. Scripts differ a lot in that.
pub fn weight(text: &str, pictures: usize) -> u32 {
    /// Of one as big as they are sent.
    const PICTURE: f32 = 1600.0;
    let one = |c: char| match c as u32 {
        0..=0x7f => 0.3,
        0x80..=0x24f => 0.5,
        0x250..=0x8ff => 0.7,
        _ => 1.3,
    };
    (text.chars().map(one).sum::<f32>() + pictures as f32 * PICTURE).ceil() as u32
}

/// Whether there is room for one more question.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Room {
    Enough,
    /// Most of it is used.
    Little,
    None,
    /// This one message is more than the model takes, so that a new conversation would not help.
    TooLong,
    /// Nobody knows how much there is, but all of it is sent and paid for every time.
    Heavy,
}
/// `chat` and `draft` in tokens, `room` what the model takes. Without that nothing is made up.
pub fn room(chat: u32, draft: u32, room: Option<u32>) -> Room {
    const HEAVY: u32 = 50_000;
    let all = chat.saturating_add(draft);
    match room {
        None if all >= HEAVY && chat > 0 => Room::Heavy,
        None => Room::Enough,
        Some(r) if draft > r => Room::TooLong,
        Some(r) if all > r => Room::None,
        Some(r) if f64::from(all) >= 0.8 * f64::from(r) && chat > 0 => Room::Little,
        _ => Room::Enough,
    }
}

/// Why something cannot be sent. What was written stays where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Hurdle {
    /// The model is known not to read pictures, and there is one in the message.
    Picture,
    /// Or one further up in the conversation.
    OldPicture,
    Full,
    TooLong,
}
pub fn hurdle(chat: &Chat, text: &str, pictures: usize, model: Option<&Model>) -> Option<Hurdle> {
    if model.and_then(|m| m.images) == Some(false) {
        if pictures > 0 {
            return Some(Hurdle::Picture);
        }
        if chat.shows_pictures() {
            return Some(Hurdle::OldPicture);
        }
    }
    match room(chat.size(), weight(text, pictures), model.and_then(|m| m.room)) {
        Room::None => Some(Hurdle::Full),
        Room::TooLong => Some(Hurdle::TooLong),
        _ => None,
    }
}

/// When and where the chat was left.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Left {
    pub chat: u64,
    /// When the panel closed, or the answer ended if that came after.
    pub at: i64,
    /// In which session of Windows.
    pub session: String,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Opens {
    Same,
    New,
}
/// Which conversation is there when the chat opens. `wait`: after so many seconds it is a new one, if ever. `busy`: an answer is
/// still being written in the one that was left. Two times are compared, and no timer runs for it.
pub fn opens(left: Option<&Left>, now: i64, session: &str, wait: Option<i64>, busy: bool) -> Opens {
    match left {
        None => Opens::New,
        Some(l) if l.session != session => Opens::New,
        Some(_) if busy => Opens::Same,
        // A clock that was set back makes it negative. Then the same one is the smaller mistake: one click leads to another.
        Some(l) if wait.is_some_and(|w| now - l.at >= w) => Opens::New,
        Some(_) => Opens::Same,
    }
}

/// What the list shows of a conversation.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Head {
    pub id: u64,
    pub title: String,
    pub made: i64,
    pub used: i64,
    pub kept: bool,
}
/// The groups of the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Age {
    Today,
    Yesterday,
    Week,
    Older,
}
pub fn age(day: Date, today: Date) -> Age {
    match today.days() - day.days() {
        ..=0 => Age::Today,
        1 => Age::Yesterday,
        2..=6 => Age::Week,
        _ => Age::Older,
    }
}

/// The list as it is in its file. Each conversation has one of its own.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Index {
    pub chats: Vec<Head>,
    pub left: Option<Left>,
    /// The highest number that was ever given away.
    pub last: u64,
    /// Deleted, though their files may still be there: Windows does not delete what another program has open.
    pub gone: BTreeSet<u64>,
}
impl Index {
    /// From the conversations themselves, if the list is lost.
    pub fn rebuild<'a>(all: impl Iterator<Item = &'a Chat>) -> Index {
        let chats: Vec<Head> = all.filter(|c| c.id != DRAFT && !c.is_empty()).map(Chat::head).collect();
        Index { last: chats.iter().map(|c| c.id).max().unwrap_or(0), chats, ..Default::default() }
    }
    /// What is in the folder counts: an entry without a file goes, and a file without an entry gets one. The computer may have
    /// stopped between the two. Gives those without an entry: they have to be read, and are then `found`. What was deleted stays so,
    /// and is remembered until nothing is left of it. `folders`: those with pictures.
    pub fn mend(&mut self, files: &[u64], folders: &[u64]) -> Vec<u64> {
        self.gone.retain(|n| files.contains(n) || folders.contains(n));
        self.chats.retain(|h| files.contains(&h.id) && !self.gone.contains(&h.id));
        self.last = files.iter().chain(folders).copied().max().unwrap_or(0).max(self.last);
        files.iter().copied().filter(|n| *n != DRAFT && self.get(*n).is_none() && !self.gone.contains(n)).collect()
    }
    /// One that was not in the list. It may have been deleted while it was read.
    pub fn found(&mut self, c: &Chat) {
        if c.id != DRAFT && !c.is_empty() && self.get(c.id).is_none() && !self.gone.contains(&c.id) {
            self.put(c);
        }
    }
    pub fn get(&self, id: u64) -> Option<&Head> {
        self.chats.iter().find(|c| c.id == id)
    }
    /// The one that was used last.
    pub fn newest(&self) -> Option<&Head> {
        self.chats.iter().max_by_key(|c| (c.used, c.id))
    }
    /// The newest first.
    pub fn sorted(&self) -> Vec<&Head> {
        let mut all: Vec<_> = self.chats.iter().collect();
        all.sort_by_key(|c| std::cmp::Reverse((c.used, c.id)));
        all
    }
    fn put(&mut self, c: &Chat) {
        self.last = self.last.max(c.id);
        match self.chats.iter_mut().find(|h| h.id == c.id) {
            Some(h) => *h = c.head(),
            None => self.chats.push(c.head()),
        }
    }
}

/// The number of the conversation a file is of.
pub fn number(name: &str) -> Option<u64> {
    let n = name.strip_suffix(".json")?;
    n.bytes().all(|b| b.is_ascii_digit()).then(|| n.parse().ok()).flatten()
}

/// All conversations, with the one that is shown and the one in which an answer is being written. They can be two.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chats {
    pub index: Index,
    /// Those that were read: the shown one, the answering one, and where nothing is on the disk all of them.
    open: BTreeMap<u64, Chat>,
    shown: u64,
    /// The shown one is new because of the time that has passed, so the one before is offered.
    pub before: Option<u64>,
    /// The answer that is on its way: its number at the service, and the conversation that asked.
    answering: Option<(u64, u64)>,
    /// Where an answer came that nobody has seen.
    pub unseen: Option<u64>,
}
/// What an event has done.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Heard {
    /// It belongs to nothing that is still there.
    Nothing,
    More(u64),
    End(u64),
}

impl Chats {
    pub fn new(index: Index) -> Chats {
        Chats { index, ..Default::default() }
    }
    /// The one on the screen; an empty one before the first.
    pub fn shown(&self) -> &Chat {
        static NONE: Chat = Chat { id: DRAFT, title: String::new(), made: 0, used: 0, kept: false, turns: vec![] };
        self.open.get(&self.shown).unwrap_or(&NONE)
    }
    pub fn get(&self, id: u64) -> Option<&Chat> {
        self.open.get(&id)
    }
    /// The number of the answer that is on its way.
    pub fn turn(&self) -> Option<u64> {
        self.answering.map(|a| a.0)
    }
    /// The conversation in which one is being written.
    pub fn writing(&self) -> Option<u64> {
        self.answering.map(|a| a.1)
    }
    /// Whether that is the one on the screen.
    pub fn busy_here(&self) -> bool {
        self.writing().is_some_and(|id| id == self.shown)
    }
    /// An empty one. The one on the screen is enough if it is empty itself.
    pub fn begin(&mut self, now: i64) {
        self.expire(now);
        self.before = None;
        if self.open.get(&self.shown).is_some_and(Chat::is_empty) {
            return;
        }
        self.index.last += 1;
        self.shown = self.index.last;
        self.open.insert(self.shown, Chat { id: self.shown, made: now, used: now, ..Default::default() });
    }
    /// Shows one of the list. `read` gets it from its file, and `false` is said if it is not there any more.
    pub fn show(&mut self, id: u64, read: impl FnOnce(u64) -> Option<Chat>) -> bool {
        if !self.open.contains_key(&id) {
            let Some(mut c) = read(id).filter(|c| !c.is_empty()) else { return false };
            c.id = id;
            c.settle();
            self.index.put(&c);
            self.open.insert(id, c);
        }
        if self.shown != id {
            self.expire(self.get(self.shown).map_or(0, |c| c.used));
        }
        (self.shown, self.before) = (id, None);
        self.unseen.take_if(|u| *u == id);
        true
    }
    /// Gets one from its file without showing it: something has become of a command in it.
    pub fn bring(&mut self, id: u64, read: impl FnOnce(u64) -> Option<Chat>) -> bool {
        if !self.open.contains_key(&id) {
            let Some(mut c) = read(id).filter(|c| !c.is_empty() && self.index.get(id).is_some()) else { return false };
            c.id = id;
            c.settle();
            self.open.insert(id, c);
        }
        true
    }
    /// The panel opens: the same conversation as before, or a new one. One that cannot be read any more is as good as gone.
    pub fn arrive(&mut self, now: i64, session: &str, wait: Option<i64>, read: impl FnOnce(u64) -> Option<Chat>) {
        let left = self.index.left.clone();
        let busy = left.as_ref().is_some_and(|l| self.writing() == Some(l.chat));
        let same = opens(left.as_ref(), now, session, wait, busy) == Opens::Same;
        // An empty one that was left is as good as any new one.
        if let Some(l) = left.filter(|l| same && self.index.get(l.chat).is_some()) {
            if self.show(l.chat, read) {
                return;
            }
        }
        if self.shown().is_empty() && same && self.open.contains_key(&self.shown) {
            return;
        }
        self.begin(now);
        self.before = self.index.newest().map(|c| c.id);
    }
    /// The panel closes.
    pub fn leave(&mut self, now: i64, session: &str) {
        self.index.left = Some(Left { chat: self.shown, at: now, session: session.into() });
    }
    /// Nobody looks at the conversation on the screen any more, so what is asked there is off the table. Gives whether anything was.
    pub fn expire(&mut self, now: i64) -> bool {
        self.open.get_mut(&self.shown).is_some_and(|c| c.waiting().is_some() && c.interrupt("The user has left without an answer", now))
    }
    /// Takes one out for a moment, to do with it what needs all the rest. It has to be put back.
    pub fn take(&mut self, id: u64) -> Option<Chat> {
        self.open.remove(&id)
    }
    pub fn put(&mut self, c: Chat) {
        if !c.is_empty() {
            self.index.put(&c);
        }
        self.open.insert(c.id, c);
    }
    /// What was written goes into the conversation on the screen, and an answer is waited for. Gives the numbers the pictures get.
    pub fn say(&mut self, text: &str, pictures: usize, now: i64) -> Vec<u32> {
        if !self.open.contains_key(&self.shown) {
            self.begin(now);
        }
        self.before = None;
        let Some(c) = self.open.get_mut(&self.shown) else { return vec![] };
        let first = c.next_picture();
        let numbers: Vec<u32> = (0..pictures as u32).map(|n| first.saturating_add(n)).collect();
        c.interrupt("The user has written a new message instead", now);
        let text = Some(text.trim_end()).filter(|t| !t.trim().is_empty());
        let parts = numbers.iter().map(|n| Piece::Picture(*n)).chain(text.map(|t| Piece::Text(t.into()))).collect();
        if c.is_empty() {
            (c.title, c.made) = (title(text.unwrap_or("")), now);
        }
        c.turns.push(Said::new(Who::User, parts, now));
        c.used = now;
        self.index.put(c);
        numbers
    }
    /// The last question is being asked; `turn` is the number of its answer. What came of it before makes room.
    pub fn answer(&mut self, turn: u64, now: i64) {
        self.answer_in(self.shown, turn, now);
    }
    /// The same in any conversation: after a tool was used the AI goes on, whoever is looking.
    pub fn answer_in(&mut self, id: u64, turn: u64, now: i64) {
        let Some(c) = self.open.get_mut(&id) else { return };
        c.make_room();
        c.turns.push(Said { state: State::Coming, ..Said::new(Who::Model, vec![], now) });
        c.used = now;
        self.answering = Some((turn, c.id));
    }
    /// Takes the last question back into the field, with what came of it: its words and the numbers of its pictures.
    pub fn take_back(&mut self) -> Option<(String, Vec<u32>)> {
        if self.busy_here() {
            return None;
        }
        let c = self.open.get_mut(&self.shown)?;
        let at = c.turns.iter().rposition(Said::asks)?;
        // What was done cannot be taken back with the question.
        if c.turns[at..].iter().any(|s| s.deeds().next().is_some()) {
            return None;
        }
        let s = c.turns.drain(at..).next()?;
        if c.is_empty() {
            // It is not in the list while there is nothing in it.
            self.index.chats.retain(|h| h.id != c.id);
        }
        Some((s.text(), s.pictures().collect()))
    }
    /// A piece of the answer goes to the conversation that asked, whichever is on the screen. `seen`: it is on the screen now.
    /// Of an answer that ends unseen the time counts from its end.
    pub fn hear(&mut self, turn: u64, e: &Event, now: i64, seen: bool) -> Heard {
        let Some((_, id)) = self.answering.filter(|a| a.0 == turn) else { return Heard::Nothing };
        let Some(c) = self.open.get_mut(&id) else { return Heard::Nothing };
        let Some(s) = c.turns.last_mut().filter(|s| s.state == State::Coming) else { return Heard::Nothing };
        match e {
            Event::Text(t) => match s.parts.last_mut() {
                Some(Piece::Text(all)) => all.push_str(t),
                _ => s.parts.push(Piece::Text(t.clone())),
            },
            Event::Call(c) => s.parts.push(Piece::Call(c.clone())),
            Event::Thought(t) => s.parts.push(Piece::Thought(t.clone())),
            Event::Used { input, output } => s.size = Some(input.saturating_add(*output)),
            Event::End(why) => {
                let state = match why {
                    Why::Done | Why::Calls if s.silent() && !matches!(s.parts.last(), Some(Piece::Call(_))) => State::Failed(Failure::new(Fault::Strange)),
                    Why::Done | Why::Calls => State::Whole,
                    Why::Long => State::Long,
                    Why::Refused => State::Refused,
                    Why::Cut => State::Failed(Failure::new(Fault::Offline)),
                    Why::Failed(f) => State::Failed(f.clone()),
                };
                if state != State::Whole {
                    c.interrupt("The answer was not complete", now);
                }
                self.end(state, now, seen);
                return Heard::End(id);
            }
        }
        Heard::More(id)
    }
    /// Nothing more comes: somebody has pressed Stop, or the key is another one. Gives the conversation it was in.
    pub fn stop(&mut self, now: i64, seen: bool) -> Option<u64> {
        let id = self.writing()?;
        self.end(State::Stopped, now, seen);
        self.unseen.take_if(|u| *u == id);
        Some(id)
    }
    /// It was never asked.
    pub fn fail(&mut self, f: Failure, now: i64) {
        self.fail_in(self.shown, f, now);
    }
    pub fn fail_in(&mut self, id: u64, f: Failure, now: i64) {
        if let Some(c) = self.open.get_mut(&id) {
            c.make_room();
            c.turns.push(Said { state: State::Failed(f), ..Said::new(Who::Model, vec![], now) });
        }
    }
    fn end(&mut self, state: State, now: i64, seen: bool) {
        let Some((_, id)) = self.answering.take() else { return };
        if let Some(c) = self.open.get_mut(&id) {
            if let Some(s) = c.turns.last_mut().filter(|s| s.state == State::Coming) {
                (s.state, s.at) = (state, now);
            }
            c.used = now;
            self.index.put(c);
        }
        if !seen {
            self.unseen = Some(id);
            if let Some(l) = self.index.left.as_mut().filter(|l| l.chat == id) {
                l.at = l.at.max(now);
            }
        }
    }
    pub fn star(&mut self, id: u64) {
        if let Some(h) = self.index.chats.iter_mut().find(|h| h.id == id) {
            h.kept = !h.kept;
            if let Some(c) = self.open.get_mut(&id) {
                c.kept = h.kept;
            }
        }
    }
    /// Deletes one for good. Gives the number of the answer that was being written in it, which has to be stopped. A late piece of
    /// it finds nothing any more.
    pub fn forget(&mut self, id: u64, now: i64) -> Option<u64> {
        self.index.chats.retain(|h| h.id != id);
        self.index.gone.insert(id);
        self.open.remove(&id);
        self.before.take_if(|b| *b == id);
        self.unseen.take_if(|u| *u == id);
        let turn = self.answering.take_if(|a| a.1 == id).map(|a| a.0);
        if self.shown == id {
            self.begin(now);
        }
        turn
    }
    /// Those that have to go: too many, or not used for `days`. Never one with a star, on the screen, or in which an answer is
    /// being written.
    pub fn old(&self, now: i64, days: Option<u32>) -> Vec<u64> {
        let free: Vec<_> = self.index.sorted().into_iter().filter(|h| !h.kept && h.id != self.shown && Some(h.id) != self.writing()).collect();
        let held = self.index.chats.iter().filter(|h| !h.kept).count() - free.len();
        let late = |h: &Head| days.is_some_and(|d| now - h.used > i64::from(d) * 86400);
        free.iter().enumerate().filter(|(i, h)| held + i >= MOST || late(h)).map(|(_, h)| h.id).collect()
    }
    /// The files are gone: what was not read from them is, too.
    pub fn only_open(&mut self) {
        let index = &mut self.index;
        index.gone.extend(index.chats.iter().map(|h| h.id).filter(|id| !self.open.contains_key(id)));
        index.chats.retain(|h| self.open.contains_key(&h.id));
    }
    /// Lets go of what is on the disk and not needed now. `unwritten` are not there yet, and nobody else has them.
    pub fn close_others(&mut self, unwritten: &BTreeSet<u64>) {
        let keep = [Some(self.shown), self.writing()];
        self.open.retain(|id, _| keep.contains(&Some(*id)) || unwritten.contains(id));
    }
    pub fn open(&self) -> impl Iterator<Item = &Chat> {
        self.open.values()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const WAIT: Option<i64> = Some(15 * 60);
    fn left(at: i64) -> Option<Left> {
        Some(Left { chat: 1, at, session: "a".into() })
    }
    fn none(_: u64) -> Option<Chat> {
        None
    }
    fn word(s: &str) -> Event {
        Event::Text(s.into())
    }
    /// One conversation with an answer, left at 1000 in session "a".
    fn talked() -> Chats {
        let mut c = Chats::default();
        c.arrive(900, "a", WAIT, none);
        c.say("Why?", 0, 910);
        c.answer(1, 910);
        c.hear(1, &word("Because."), 915, true);
        c.hear(1, &Event::End(Why::Done), 920, true);
        c.leave(1000, "a");
        c
    }
    #[test]
    fn a_quarter_of_an_hour_makes_a_new_conversation() {
        let l = left(1000);
        let at = |now, wait, busy| opens(l.as_ref(), now, "a", wait, busy);
        assert_eq!(at(1000 + 5 * 60, WAIT, false), Opens::Same);
        assert_eq!(at(1000 + 14 * 60 + 59, WAIT, false), Opens::Same);
        assert_eq!(at(1000 + 15 * 60, WAIT, false), Opens::New);
        assert_eq!(at(1000 + 3 * 3600, WAIT, true), Opens::Same, "an answer is still coming");
        assert_eq!(at(1000 + 30 * 86400, None, false), Opens::Same, "the rule is off");
        assert_eq!(at(400, WAIT, false), Opens::Same, "the clock was set back");
        assert_eq!(opens(None, 0, "a", WAIT, false), Opens::New);
    }
    #[test]
    fn after_a_start_of_windows_it_is_always_a_new_one() {
        for wait in [WAIT, None] {
            assert_eq!(opens(left(1000).as_ref(), 1120, "b", wait, false), Opens::New);
        }
        let mut c = talked();
        c.arrive(1120, "b", None, none);
        assert!(c.shown().is_empty() && c.before == Some(1));
    }
    #[test]
    fn after_a_while_the_last_one_is_offered_until_something_is_said() {
        let mut c = talked();
        c.arrive(1060, "a", WAIT, none);
        assert_eq!((c.shown().id, c.before), (1, None));
        c.leave(1000, "a");
        c.arrive(1900, "a", WAIT, none);
        assert!(c.shown().is_empty());
        assert_eq!(c.before, Some(1));
        // Closed and opened again without a word, it is still there.
        c.leave(1910, "a");
        c.arrive(1920, "a", WAIT, none);
        assert_eq!((c.shown().is_empty(), c.before, c.index.chats.len()), (true, Some(1), 1));
        c.say("Next", 0, 1930);
        assert_eq!((c.before, c.index.chats.len()), (None, 2));
    }
    #[test]
    fn one_begun_by_hand_stays_and_is_not_listed_while_it_is_empty() {
        let mut c = talked();
        c.begin(1000);
        let id = c.shown().id;
        c.begin(1001);
        assert_eq!(c.shown().id, id, "one empty one is enough");
        c.leave(1010, "a");
        c.arrive(1020, "a", WAIT, none);
        assert_eq!((c.shown().id, c.before, c.index.chats.len()), (id, None, 1));
    }
    #[test]
    fn after_a_restart_of_smooth_the_same_rule_counts() {
        let c = talked();
        let (index, file) = (c.index.clone(), c.shown().clone());
        let read = |id| (id == 1).then(|| file.clone());
        let mut c = Chats::new(index.clone());
        c.arrive(1300, "a", WAIT, read);
        assert_eq!(c.shown().turns.len(), 2);
        let mut c = Chats::new(index.clone());
        c.arrive(1900, "a", WAIT, read);
        assert!(c.shown().is_empty() && c.before == Some(1) && c.shown().id == 2);
        // Its file is gone.
        let mut c = Chats::new(index);
        c.arrive(1300, "a", WAIT, none);
        assert!(c.shown().is_empty());
    }
    #[test]
    fn a_deleted_one_is_not_opened_again() {
        let mut c = talked();
        c.forget(1, 1010);
        c.arrive(1020, "a", WAIT, |_| panic!("nobody asks for it"));
        assert!(c.shown().is_empty() && c.before.is_none() && c.index.chats.is_empty());
    }
    #[test]
    fn an_answer_that_ends_later_counts_from_its_end() {
        let mut c = talked();
        c.say("And then?", 0, 1000);
        c.answer(2, 1000);
        c.leave(1001, "a");
        assert_eq!(c.hear(2, &word("So"), 1500, false), Heard::More(1));
        assert_eq!(c.hear(2, &Event::End(Why::Done), 1600, false), Heard::End(1));
        assert_eq!((c.index.left.as_ref().unwrap().at, c.unseen), (1600, Some(1)));
        c.arrive(1600 + 899, "a", WAIT, none);
        assert_eq!((c.shown().id, c.unseen), (1, None));
    }
    #[test]
    fn an_answer_lands_where_it_was_asked() {
        let mut c = talked();
        c.say("Long one", 0, 1000);
        c.answer(7, 1000);
        c.begin(1001);
        assert!(!c.busy_here() && c.writing() == Some(1));
        assert_eq!(c.hear(6, &word("no"), 1002, false), Heard::Nothing, "of another answer");
        c.hear(7, &word("He"), 1002, false);
        c.close_others(&BTreeSet::new());
        c.hear(7, &word("re"), 1003, false);
        c.hear(7, &Event::End(Why::Done), 1004, false);
        assert!(c.shown().is_empty());
        assert_eq!(c.get(1).unwrap().turns[3].text(), "Here");
        assert_eq!(c.hear(7, &word("late"), 1005, false), Heard::Nothing);
    }
    #[test]
    fn a_deleted_one_does_not_come_back_with_its_answer() {
        let mut c = talked();
        c.say("Long one", 0, 1000);
        c.answer(7, 1000);
        assert_eq!(c.forget(1, 1001), Some(7));
        assert_eq!(c.hear(7, &word("He"), 1002, true), Heard::Nothing);
        assert_eq!(c.hear(7, &Event::End(Why::Done), 1003, true), Heard::Nothing);
        assert!(c.index.chats.is_empty() && c.get(1).is_none() && c.shown().is_empty());
        assert_ne!(c.shown().id, 1, "a number is used once");
    }
    #[test]
    fn errors_are_never_told_to_the_model() {
        let mut c = talked();
        let texts = |c: &Chats| c.shown().ask("s".into(), vec![], |_| None).turns.iter().map(|t| (t.who, t.parts.len())).collect::<Vec<_>>();
        c.say("Look", 1, 1000);
        c.answer(2, 1000);
        let f = Failure { fault: Fault::Question, said: "no pictures here".into() };
        c.hear(2, &Event::End(Why::Failed(f.clone())), 1001, true);
        assert_eq!(c.shown().turns.last().unwrap().state, State::Failed(f));
        assert!(c.shown().shows_pictures(), "asked again, it goes along");
        c.say("Then without", 0, 1002);
        assert_eq!(texts(&c), [(Who::User, 1), (Who::Model, 1), (Who::User, 1)]);
        assert!(!c.shown().shows_pictures());
        // What came before the line broke is an answer.
        c.answer(3, 1003);
        c.hear(3, &word("Half"), 1004, true);
        c.hear(3, &Event::End(Why::Cut), 1005, true);
        assert_eq!(texts(&c).len(), 4);
    }
    #[test]
    fn one_that_was_stopped_keeps_what_was_there() {
        let mut c = talked();
        c.say("Go on", 0, 1000);
        c.answer(2, 1000);
        c.hear(2, &word("One"), 1001, true);
        assert_eq!(c.stop(1002, false), Some(1));
        let last = c.shown().turns.last().unwrap();
        assert_eq!((last.text().as_str(), &last.state, c.unseen), ("One", &State::Stopped, None));
        assert_eq!(c.stop(1003, true), None);
        assert_eq!(c.hear(2, &word("Two"), 1004, true), Heard::Nothing);
    }
    #[test]
    fn a_question_can_be_asked_again_or_taken_back() {
        let mut c = talked();
        assert_eq!(c.say("Look", 2, 1000), [1, 2]);
        c.answer(2, 1000);
        assert_eq!(c.take_back(), None, "not while it is being answered");
        c.stop(1001, true);
        c.answer(3, 1002);
        assert_eq!(c.shown().turns.len(), 4, "the answer before makes room");
        c.stop(1003, true);
        assert_eq!(c.take_back(), Some(("Look".into(), vec![1, 2])));
        assert_eq!(c.shown().turns.len(), 2);
        assert_eq!(c.take_back(), Some(("Why?".into(), vec![])));
        assert!(c.index.chats.is_empty());
    }
    #[test]
    fn an_answer_without_a_word_is_an_error() {
        let mut c = talked();
        c.say("Hm", 0, 1000);
        c.answer(2, 1000);
        c.hear(2, &Event::End(Why::Done), 1001, true);
        assert!(matches!(c.shown().turns.last().unwrap().state, State::Failed(_)));
    }
    #[test]
    fn of_too_many_the_oldest_go_but_not_those_with_a_star() {
        let head = |id: u64| Head { id, used: id as i64, kept: id == 1, ..Default::default() };
        let mut c = Chats::new(Index { chats: (1..=201).map(head).collect(), last: 201, ..Default::default() });
        assert!(c.old(300, None).is_empty(), "the one with the star is on top");
        c.begin(300);
        c.say("x", 0, 300);
        assert_eq!(c.old(300, None), [2]);
        // And those nobody has used for a month.
        assert_eq!(c.old(30 * 86400 + 200, Some(30)).len(), 198);
        assert!(c.old(i64::MAX / 2, Some(30)).iter().all(|id| *id != 1 && *id != 202));
    }
    #[test]
    fn titles() {
        assert_eq!(title(""), "");
        assert_eq!(title(" \n\n  Two   words \nmore"), "Two words");
        let long = title(&"word ".repeat(2000));
        assert!(long.ends_with('…') && long.chars().count() <= 60, "{long}");
        let family = "👨‍👩‍👧".repeat(40);
        let cut = title(&family);
        assert_eq!(cut.trim_end_matches('…').chars().count() % 5, 0, "{cut}");
        let mut c = Chats::default();
        c.begin(0);
        c.say("", 1, 0);
        assert_eq!((c.shown().title.as_str(), c.index.chats.len()), ("", 1));
    }
    #[test]
    fn the_size_is_what_the_service_said_and_a_guess_for_the_rest() {
        let mut c = talked();
        assert!(c.shown().size() > 2);
        c.say("Go on", 0, 1000);
        c.answer(2, 1000);
        c.hear(2, &word("One"), 1001, true);
        c.hear(2, &Event::Used { input: 700, output: 300 }, 1001, true);
        c.hear(2, &Event::End(Why::Done), 1002, true);
        assert_eq!(c.shown().size(), 1000);
        c.say(&"x".repeat(1000), 1, 1003);
        assert!((2850..3000).contains(&c.shown().size()), "{}", c.shown().size());
        assert!(weight("世界", 0) > weight("ab", 0));
    }
    #[test]
    fn how_much_room_there_is() {
        assert_eq!(room(700, 10, Some(1000)), Room::Enough);
        assert_eq!(room(795, 5, Some(1000)), Room::Little);
        assert_eq!(room(990, 11, Some(1000)), Room::None);
        assert_eq!(room(990, 1001, Some(1000)), Room::TooLong);
        assert_eq!(room(0, 900, Some(1000)), Room::Enough, "a new conversation would not help");
        // Without a number there is no limit, only a word about it.
        assert_eq!([room(10, 10, None), room(60_000, 1, None), room(0, 60_000, None), room(u32::MAX, 9, None)], [Room::Enough, Room::Heavy, Room::Enough, Room::Heavy]);
    }
    #[test]
    fn what_cannot_be_sent_is_known_before() {
        let c = talked();
        let model = |images, room| Model { images, room, ..Default::default() };
        let of = |pictures, m: Option<Model>| hurdle(c.shown(), "Hi", pictures, m.as_ref());
        assert_eq!(of(1, Some(model(Some(false), None))), Some(Hurdle::Picture));
        assert_eq!([of(0, Some(model(Some(false), None))), of(1, Some(model(Some(true), None))), of(1, Some(model(None, None))), of(1, None)], [None; 4]);
        assert_eq!(of(0, Some(model(None, Some(3)))), Some(Hurdle::Full));
        assert_eq!(of(1, Some(model(None, Some(100)))), Some(Hurdle::TooLong));
        let mut c = c.clone();
        c.say("", 1, 1000);
        assert_eq!(hurdle(c.shown(), "Hi", 0, Some(&model(Some(false), None))), Some(Hurdle::OldPicture));
    }
    #[test]
    fn a_file_reads_as_it_was_written_and_nobody_writes_in_it_any_more() {
        let mut c = talked();
        c.say("Look", 1, 1000);
        c.answer(2, 1000);
        c.hear(2, &word("One"), 1001, true);
        let text = serde_json::to_string(c.shown()).unwrap();
        let mut back: Chat = serde_json::from_str(&text).unwrap();
        assert_eq!(&back, c.shown());
        back.settle();
        assert_eq!(back.turns.last().unwrap().state, State::Stopped);
    }
    #[test]
    fn a_file_from_the_future_or_a_damaged_one_gives_what_can_be_read() {
        let path = std::env::temp_dir().join(format!("smooth-chat-{}.json", std::process::id()));
        std::fs::write(&path, r#"{"id":3,"new":1,"turns":[{"who":"user","parts":[{"text":"a"}]},{"who":"model","parts":[{"hologram":1}]},{"who":"user","parts":[{"text":"b"}],"state":"whole"}]}"#)
            .unwrap();
        let c: Chat = crate::store::load(&path);
        assert_eq!((c.id, c.turns.iter().map(Said::text).collect::<Vec<_>>()), (3, vec!["a".into(), "b".into()]));
        std::fs::write(&path, "{\"id\":3,\"tur").unwrap();
        assert!(crate::store::load::<Chat>(&path).is_empty());
        let _ = (std::fs::remove_file(&path), std::fs::remove_file(path.with_extension("bad")));
    }
    #[test]
    fn a_lost_list_is_made_again_from_the_files() {
        let c = talked();
        let made = Index::rebuild([c.shown(), &Chat::default(), &Chat { id: 9, ..Default::default() }].into_iter());
        assert_eq!((made.chats.clone(), made.last), (c.index.chats.clone(), 1));
        assert_eq!(["17.json", "index.json", "1a.json", ".json", "+1.json", "99999999999999999999.json", "17"].map(number), [Some(17), None, None, None, None, None, None]);
    }
    #[test]
    fn the_list_goes_by_days() {
        let today = Date::new(2027, 1, 2);
        assert_eq!([0, 1, 2, 6, 7, -1].map(|n| age(today.add(-n), today)), [Age::Today, Age::Yesterday, Age::Week, Age::Week, Age::Older, Age::Today]);
    }
    #[test]
    fn the_list_follows_what_is_in_the_folder() {
        let chat = |id: u64| Chat { id, title: format!("{id}"), turns: vec![Said::new(Who::User, vec![Piece::Text("a".into())], 1)], ..Default::default() };
        let mut i = Index::rebuild([chat(1), chat(2)].iter());
        assert_eq!(i.mend(&[DRAFT, 2, 7, 9], &[]), [7, 9]);
        i.found(&chat(7));
        assert_eq!(i.chats.iter().map(|h| h.id).collect::<Vec<_>>(), [2, 7]);
        assert_eq!(i.last, 9, "a number that is taken on the disk is not given away again");
        let mut all = Index::default();
        assert_eq!((all.mend(&[3, 4], &[]), all.last), (vec![3, 4], 4), "also when the list is lost");
    }
    #[test]
    fn what_was_deleted_does_not_come_back_with_its_file() {
        let chat = |id: u64| Chat { id, turns: vec![Said::new(Who::User, vec![Piece::Text("a".into())], 1)], ..Default::default() };
        let mut c = Chats::new(Index::rebuild([chat(1), chat(2)].iter()));
        c.forget(1, 5);
        let mut i: Index = serde_json::from_str(&serde_json::to_string(&c.index).unwrap()).unwrap();
        assert!(i.mend(&[1, 2], &[1]).is_empty());
        i.found(&chat(1));
        assert!(i.get(1).is_none() && i.gone.contains(&1));
        i.mend(&[2], &[1]);
        assert!(i.gone.contains(&1), "its pictures are still there");
        i.mend(&[2], &[]);
        assert!(i.gone.is_empty() && i.get(2).is_some());
    }
    #[test]
    fn what_is_not_written_yet_is_not_let_go_of() {
        let mut c = Chats::default();
        for text in ["a", "b", "c"] {
            c.begin(1);
            c.say(text, 0, 1);
        }
        c.close_others(&BTreeSet::from([1]));
        assert!(c.get(1).is_some() && c.get(2).is_none() && c.get(3).is_some());
        c.close_others(&BTreeSet::new());
        assert!(c.get(1).is_none());
    }
}
