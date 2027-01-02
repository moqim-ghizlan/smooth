//! The conversation with an AI, the field below it, and the list of the conversations before.
use crate::chat::{units, Do, Note};
use crate::state::*;
use crate::ui::*;
use smooth_compose::painter::Shared;
use smooth_compose::{Look, Passage};
use smooth_core::ai::commands::{run_id, Command, Warning};
use smooth_core::ai::{Fault, Who};
use smooth_core::chat::{age, Age, Head, Hurdle, Room, Said, State as Came, DRAFT};
use smooth_core::color::{Color, Palette};
use smooth_core::date::Date;
use smooth_core::deeds::{Card, Deal, Deed, Mark as Row, Stand};
use smooth_core::edits::Kind as Does;
use smooth_core::i18n::{comma, pair, plural, tr};
use smooth_core::marks::{read, rtl, Block, Mark, Rich};
use smooth_core::runs::Live;
use smooth_core::select::{Kind as Sort, Piece};
use smooth_core::slides::{Line, Scene};
use smooth_core::steps::{plainly, Shell, Step, What as Doing};
use smooth_core::workspaces::Workspace;
use smooth_core::{rect, Rect};
use std::cell::RefCell;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

pub mod picked;

const PAD: f32 = 16.0;
const HEAD: f32 = 34.0;
const TEXT: f32 = 14.0;
const CODE: f32 = 12.5;
const SMALL: f32 = 12.0;
/// The line with the time of a message.
const WHEN: f32 = 18.0;
/// Below the text in the field: the model, and the button that sends.
const FOOT: f32 = 34.0;
const THUMB: f32 = 52.0;
/// So many lines the field gets high, before it scrolls.
const LINES: f32 = 6.0;
const LINE: f32 = 19.0;
const ROW: f32 = 46.0;
const GROUP: f32 = 30.0;
/// Around what somebody has written.
const ROUND: f32 = 14.0;
const PICTURE: (f32, f32) = (112.0, 84.0);
/// A line about what was done.
const DEED: f32 = 34.0;
/// The pieces of code in an answer are counted from 0, and what commands have written from here.
const OUTPUTS: usize = 1 << 20;

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let (w, h) = if st.cfg.chat.large { (640.0f32, 760.0f32) } else { (420.0, 560.0) };
    (w.min(ctx.w - 24.0), h.min(ctx.h - 90.0))
}

// A message, laid out once and kept until it is another one.

#[derive(Default)]
pub struct Laid {
    /// The conversation, the width and the typeface it was laid out for, and whether the page is mirrored.
    key: (u64, u32, String, bool),
    all: Vec<Message>,
}
struct Message {
    stamp: u64,
    parts: Vec<(Rect, Part)>,
    /// What of it can be selected, each with the part that shows it.
    pieces: Vec<(usize, Piece)>,
    h: f32,
}
impl Message {
    /// With what is free below it. Of what cannot be seen nothing is left at all.
    fn room(&self) -> f32 {
        if self.h > 0.0 {
            self.h + GAP
        } else {
            0.0
        }
    }
}
enum Part {
    Plate,
    /// Behind a command.
    Well,
    Text {
        p: Passage,
        tone: Tone,
        links: Vec<(Vec<Rect>, String)>,
        /// Code within a line has a light ground.
        codes: Vec<Rect>,
    },
    Sign(String),
    Bar,
    Rule,
    Code {
        p: Passage,
        name: String,
        text: String,
        nth: usize,
    },
    Picture(u32),
    /// Nothing has come yet.
    Wait,
    Copy,
    Again,
    Edit,
    /// What was done for the AI, by its number.
    Deed(u32),
    /// Around what has to be read before something is done, with all of it in words.
    Card(String),
    Icon(char, Tone),
    /// When it was said. `ends`: on the side where lines end.
    When {
        text: String,
        ends: bool,
    },
    /// Ask the AI what it makes of what has come since.
    Go,
    /// The buttons of a card. They say what happens.
    Answers(u32, Deal),
}
#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Plain,
    Dim,
    Good,
    Warn,
    Bad,
}
impl Tone {
    fn of(self, c: &Palette) -> Color {
        match self {
            Tone::Plain => c.text,
            Tone::Dim => c.dim,
            Tone::Good => c.good,
            Tone::Warn => c.warn,
            Tone::Bad => c.bad,
        }
    }
}

/// Puts the parts of a message below each other.
struct Build<'a> {
    sh: &'a Shared,
    st: &'a State,
    parts: Vec<(Rect, Part)>,
    pieces: Vec<(usize, Piece)>,
    y: f32,
}
impl Build<'_> {
    fn text(&self, rich: &Rich, size: f32, weight: u16, w: f32, tone: Tone) -> Option<Part> {
        let looks: Vec<(Range<u32>, Look)> = rich
            .marks
            .iter()
            .map(|(r, m)| {
                let look = match m {
                    Mark::Bold => Look::Bold,
                    Mark::Italic => Look::Italic,
                    Mark::Code => Look::Code,
                    Mark::Link(_) => Look::Link,
                };
                (r.clone(), look)
            })
            .collect();
        let p = self.sh.passage(&rich.text, size, weight, w, rtl(&rich.text).unwrap_or(self.st.rtl), false, &looks).ok()?;
        // Where things are on a mirrored page counts from the other side.
        let turn = |b: Rect| if self.st.rtl { rect(w - b.right(), b.y, b.w, b.h) } else { b };
        let places = |r: &Range<u32>| p.boxes(r.clone()).into_iter().map(turn).collect::<Vec<_>>();
        let links = rich.marks.iter().filter_map(|(r, m)| if let Mark::Link(to) = m { Some((places(r), to.clone())) } else { None }).collect();
        let codes = rich.marks.iter().filter(|m| m.1 == Mark::Code).flat_map(|m| places(&m.0)).collect();
        Some(Part::Text { p, tone, links, codes })
    }
    fn put(&mut self, x: f32, w: f32, part: Option<Part>) {
        let Some(part) = part else { return };
        let h = if let Part::Text { p, .. } = &part { p.height } else { 0.0 };
        self.parts.push((rect(x, self.y, w, h), part));
        self.y += h;
    }
    fn plain(&mut self, text: &str, size: f32, w: f32, tone: Tone) {
        let rich = Rich { text: text.into(), marks: vec![] };
        let part = self.text(&rich, size, 400, w, tone);
        self.put(0.0, w, part);
    }
    fn block(&mut self, b: &Block, w: f32, nth: &mut usize) {
        match b {
            Block::Text(t) => {
                let part = self.text(t, TEXT, 400, w, Tone::Plain);
                self.put(0.0, w, part);
            }
            Block::Head(level, t) => {
                let part = self.text(t, [18.0, 16.0, 14.5][usize::from(*level).clamp(1, 3) - 1], 600, w, Tone::Plain);
                self.put(0.0, w, part);
            }
            Block::Item { depth, sign, text } => {
                let x = f32::from(*depth) * 20.0;
                self.parts.push((rect(x, self.y, 20.0, LINE), Part::Sign(sign.clone())));
                let part = self.text(text, TEXT, 400, w - x - 26.0, Tone::Plain);
                self.put(x + 26.0, w - x - 26.0, part);
            }
            Block::Quote(t) => {
                let (from, part) = (self.y, self.text(t, TEXT, 400, w - 14.0, Tone::Dim));
                self.put(14.0, w - 14.0, part);
                self.parts.push((rect(0.0, from, 3.0, self.y - from), Part::Bar));
            }
            Block::Rule => {
                self.parts.push((rect(0.0, self.y + 4.0, w, 1.0), Part::Rule));
                self.y += 9.0;
            }
            Block::Code { name, text } => {
                // Code is read from the left in every language.
                let Ok(p) = self.sh.passage(text, CODE, 400, w - 24.0, false, true, &[]) else { return };
                let h = 32.0 + p.height + 10.0;
                self.parts.push((rect(0.0, self.y, w, h), Part::Code { p, name: name.clone(), text: text.clone(), nth: *nth }));
                *nth += 1;
                self.y += h;
            }
        }
    }
    /// When it was said, on a line of its own or what is left of one.
    fn when(&mut self, s: &Said, x: f32, w: f32, h: f32, ends: bool) {
        let text = moment(self.st, s.at);
        if !text.is_empty() {
            self.parts.push((rect(x, self.y, w - x, h), Part::When { text, ends }));
            self.y += h;
        }
    }
    fn button(&mut self, x: f32, part: Part) {
        self.parts.push((rect(x, self.y, 26.0, 26.0), part));
    }
}

/// Where the text of a block of code is in it.
fn code_in(r: Rect, p: &Passage) -> Rect {
    rect(r.x + 12.0, r.y + 32.0, r.w - 24.0, p.height)
}
/// The time of a message, with the day if that is another one.
fn moment(st: &State, at: i64) -> String {
    if at <= 0 {
        return String::new();
    }
    let here = smooth_platform::util::to_local(at);
    let (day, clock) = (Date::of(here), st.clock(smooth_core::date::minutes(here)));
    if day == st.today() {
        clock
    } else {
        format!("{} {clock}", smooth_platform::util::short_date(day))
    }
}

/// What somebody has written: on the side where lines end, in a shape of its own, and just as it was written.
fn asked(b: &mut Build, s: &Said, w: f32, last: bool) {
    let pictures: Vec<u32> = s.pictures().collect();
    for row in pictures.chunks((((w * 0.84 + 6.0) / (PICTURE.0 + 6.0)) as usize).max(1)) {
        let mut x = w - row.len() as f32 * (PICTURE.0 + 6.0) + 6.0;
        for n in row {
            b.parts.push((rect(x, b.y, PICTURE.0, PICTURE.1), Part::Picture(*n)));
            x += PICTURE.0 + 6.0;
        }
        b.y += PICTURE.1 + 6.0;
    }
    let text = s.text();
    let (mut left, mut h) = (w, 0.0);
    if !text.trim().is_empty() {
        let rich = Rich { text, marks: vec![] };
        let most = w * 0.84 - 24.0;
        if let Some(Part::Text { p, .. }) = b.text(&rich, TEXT, 400, most, Tone::Plain) {
            let need = (p.used.ceil() + 1.0).min(most);
            left = w - need - 24.0;
            h = p.height + 18.0;
            b.parts.push((rect(left, b.y, need + 24.0, h), Part::Plate));
            if let Some(part) = b.text(&rich, TEXT, 400, need, Tone::Plain) {
                b.parts.push((rect(left + 12.0, b.y + 9.0, need, p.height), part));
                picked::note(b, b.parts.len() - 1, 0, Sort::Written, rich.text);
            }
        }
    }
    if last {
        let y = b.y;
        b.y += (h - 26.0).max(0.0);
        b.button((left - 30.0).max(0.0), Part::Edit);
        b.y = y + h.max(26.0);
    } else {
        b.y += h;
    }
    b.y += 2.0;
    b.when(s, 0.0, w, WHEN, true);
}
fn answered(b: &mut Build, s: &Said, w: f32, last: bool, pictures: bool, goes: bool) {
    let coming = s.state == Came::Coming;
    let blocks = read(&s.text(), coming);
    let mut nth = 0;
    for (i, block) in blocks.iter().enumerate() {
        if i > 0 {
            let list = matches!((&blocks[i - 1], block), (Block::Item { .. }, Block::Item { .. }));
            b.y += if list { 4.0 } else { 9.0 };
        }
        let from = b.parts.len();
        b.block(block, w, &mut nth);
        picked::note_block(b, from, i, block);
    }
    for d in s.deeds() {
        b.y += if b.y > 0.0 { 8.0 } else { 0.0 };
        match &d.card {
            Some(c) if d.stand == Stand::Waiting => card(b, d, c, w),
            _ => {
                b.parts.push((rect(0.0, b.y, w, DEED), Part::Deed(d.no)));
                b.y += DEED;
                if b.st.chat.unfolded.contains(&(b.st.chat.all.shown().id, d.no)) {
                    b.y += 4.0;
                    // All of what the service was told, and nothing else.
                    let text = [d.name.as_str(), d.report.as_deref().unwrap_or("")].join("\n\n");
                    let (from, output) = (b.parts.len(), Block::Code { name: tr("What the AI knows of it").into(), text: plainly(text.trim_end()) });
                    b.block(&output, w, &mut (OUTPUTS + d.no as usize));
                    picked::note_block(b, from, OUTPUTS + d.no as usize, &output);
                }
            }
        }
    }
    if coming {
        if blocks.is_empty() {
            b.parts.push((rect(0.0, b.y, 40.0, LINE), Part::Wait));
            b.y += LINE;
        }
        return;
    }
    let done = s.deeds().next().is_some();
    let gap = if blocks.is_empty() && !done { 0.0 } else { 8.0 };
    let (says, tone) = match &s.state {
        Came::Stopped => (tr("Stopped"), Tone::Dim),
        Came::Long => (tr("The model had no room for the rest"), Tone::Dim),
        Came::Refused => (tr("The service does not answer this"), Tone::Dim),
        Came::Halted => (tr("Stopped: the AI went round in circles"), Tone::Dim),
        Came::Failed(f) => (f.fault.text(), Tone::Bad),
        Came::Whole | Came::Coming => ("", Tone::Dim),
    };
    if !says.is_empty() {
        b.y += gap;
        b.plain(says, 13.0, w, tone);
    }
    if let Came::Failed(f) = &s.state {
        if f.fault == Fault::Question && pictures {
            b.y += 3.0;
            b.plain(tr("Perhaps this model cannot see pictures"), SMALL, w, Tone::Dim);
        }
        if !f.said.is_empty() {
            b.y += 3.0;
            b.plain(&f.said, SMALL, w, Tone::Dim);
        }
    }
    if done {
        // What was done is not done again, and the words before it lead to it.
        b.y += 4.0;
        if goes {
            b.parts.push((rect(0.0, b.y, w, 30.0), Part::Go));
            b.y += 34.0;
        }
        return b.when(s, 0.0, w, WHEN, false);
    }
    b.y += 4.0;
    let mut x = -6.0;
    if !s.silent() {
        b.button(x, Part::Copy);
        x += 28.0;
    }
    if last {
        b.button(x, Part::Again);
        x += 28.0;
    }
    if s.at > 0 {
        let (x, h) = if x > 0.0 { (x + 4.0, 26.0) } else { (0.0, WHEN) };
        b.when(s, x, w, h, false);
    } else if x > 0.0 {
        b.y += 26.0;
    }
}

/// What is done, in a word.
fn verb(d: Deal) -> (char, &'static str) {
    match d {
        Deal::List | Deal::Read | Deal::Status => (g::SEE, tr("Read by the AI")),
        Deal::Create => (g::ADD, tr("New workspace")),
        Deal::Change => (g::EDIT, tr("Edit")),
        Deal::Copy => (g::COPY, tr("Duplicate")),
        Deal::Delete => (g::DELETE, tr("Delete")),
        Deal::Start => (g::PLAY, tr("Start")),
        Deal::Stop => (g::STOP, tr("Stop")),
        Deal::Close => (g::CLOSE, tr("Close everything")),
        Deal::Force => (g::STOP, tr("End")),
        Deal::Command => (g::CODE, tr("Command")),
        Deal::Output => (g::SEE, tr("Read by the AI")),
        Deal::Halt => (g::STOP, tr("Stop")),
        Deal::Unclear => (g::INFO, tr("Assistant")),
    }
}
/// Why a command should be read twice. That there is no reason is never said, as it would not be true.
pub fn warning(w: Warning) -> &'static str {
    match w {
        Warning::Ruins => tr("Can make this computer unusable"),
        Warning::DeletesAll => tr("Deletes files and folders with all that is in them"),
        Warning::Deletes => tr("Deletes files"),
        Warning::Loses => tr("Can lose work or publish it"),
        Warning::Unseen => tr("Runs code that cannot be seen here"),
        Warning::Internet => tr("Talks to the internet"),
        Warning::Installs => tr("Installs code from the internet"),
        Warning::Settings => tr("Changes the settings of Windows"),
        Warning::Later => tr("Starts something later"),
        Warning::Ends => tr("Ends programs or turns the computer off"),
        Warning::Overwrites => tr("Can write over files"),
        Warning::Odd => tr("Something in it is made to be overlooked"),
        Warning::Local => tr("Runs a program from this folder"),
    }
}
/// A command, whole and just as it will run, with what speaks against it. What the AI says about it comes last, and as its words.
fn proposed(b: &mut Build, d: &Deed, c: &Command, warnings: &[Warning], w: f32) {
    const IN: f32 = 14.0;
    let (from, place, inner) = (b.y, b.parts.len(), w - 2.0 * IN);
    b.y += 12.0;
    let all = RefCell::new(vec![]);
    let line = |b: &mut Build, x: f32, text: String, size: f32, weight: u16, tone: Tone| {
        let part = b.text(&Rich { text: text.clone(), marks: vec![] }, size, weight, inner - x, tone);
        b.put(IN + x, inner - x, part);
        all.borrow_mut().push(text);
    };
    b.parts.push((rect(IN, b.y, 18.0, 20.0), Part::Icon(g::SHIELD, Tone::Warn)));
    line(b, 26.0, tr("The AI wants to run a command").into(), 15.0, 600, Tone::Plain);
    b.y += 5.0;
    line(b, 0.0, tr("Read all of it first: it can do anything you can do on this computer").into(), 12.5, 400, Tone::Warn);
    b.y += 8.0;
    let text = plainly(&c.line);
    if let Ok(p) = b.sh.passage(&text, CODE, 400, inner - 20.0, false, true, &[]) {
        let h = p.height;
        b.parts.push((rect(IN, b.y, inner, h + 16.0), Part::Well));
        b.y += 8.0;
        b.put(IN + 10.0, inner - 20.0, Some(Part::Text { p, tone: Tone::Plain, links: vec![], codes: vec![] }));
        b.y += 8.0;
    }
    all.borrow_mut().push(text);
    b.y += 8.0;
    for w in warnings {
        b.parts.push((rect(IN, b.y, 16.0, 17.0), Part::Icon(g::WARNING, Tone::Bad)));
        line(b, 24.0, warning(*w).into(), 13.0, 600, Tone::Bad);
        b.y += 3.0;
    }
    if smooth_core::secrets::looks_secret(&c.line) {
        line(b, 0.0, tr("There may be a password in it").into(), SMALL, 400, Tone::Warn);
    }
    let folder = if c.folder.is_empty() { std::env::var("USERPROFILE").unwrap_or_default() } else { c.folder.clone() };
    line(b, 0.0, pair(tr("Folder"), plainly(&folder)), 12.5, 400, Tone::Plain);
    let mut how = vec![if c.shell == Shell::Cmd { "cmd" } else { "PowerShell" }];
    how.extend(c.shown.then(|| tr("In a window of its own")));
    line(b, 0.0, how.join(comma()), 12.5, 400, Tone::Dim);
    if !c.why.is_empty() {
        b.y += 5.0;
        line(b, 0.0, pair(tr("What the AI says about it"), plainly(&c.why)), SMALL, 400, Tone::Dim);
    }
    b.y += 12.0;
    b.parts.push((rect(IN, b.y, inner, 32.0), Part::Answers(d.no, Deal::Command)));
    b.y += 32.0 + 12.0;
    b.parts.insert(place, (rect(0.0, from, w, b.y - from), Part::Card(all.borrow().join("\n"))));
}
/// All that has to be known before the click. It comes from what was checked, never from what the AI says about it, and nothing of it
/// is cut, however long that gets.
fn card(b: &mut Build, d: &Deed, card: &Card, w: f32) {
    if let Some(c) = &card.command {
        return proposed(b, d, c, &card.warnings, w);
    }
    const IN: f32 = 14.0;
    let (from, place, inner) = (b.y, b.parts.len(), w - 2.0 * IN);
    b.y += 12.0;
    let all = RefCell::new(vec![]);
    let line = |b: &mut Build, x: f32, text: String, size: f32, weight: u16, tone: Tone| {
        let part = b.text(&Rich { text: text.clone(), marks: vec![] }, size, weight, inner - x, tone);
        b.put(IN + x, inner - x, part);
        all.borrow_mut().push(text);
    };
    b.parts.push((rect(IN, b.y, 18.0, 20.0), Part::Icon(g::SHIELD, Tone::Warn)));
    line(b, 26.0, pair(verb(card.deal).1, plainly(&card.name())), 15.0, 600, Tone::Plain);
    b.y += 5.0;
    let whole = matches!(card.deal, Deal::Create | Deal::Change | Deal::Copy | Deal::Start);
    let w = card.now.as_ref().or(card.was.as_ref());
    if whole && w.is_some_and(|w| !w.steps.is_empty()) {
        line(b, 0.0, tr("Read all of it first: it can do anything you can do on this computer").into(), 12.5, 400, Tone::Warn);
        b.y += 3.0;
    }
    if card.deal == Deal::Force {
        line(b, 0.0, tr("What is not saved in it is lost").into(), 12.5, 400, Tone::Warn);
    }
    let was = card.was.as_ref().filter(|_| matches!(card.deal, Deal::Change | Deal::Copy));
    let moved = |of: fn(&Workspace) -> &str| {
        let now = plainly(of(w?));
        match was.map(|w| plainly(of(w))).filter(|a| *a != now) {
            Some(a) => Some((format!("{} → {}", if a.is_empty() { "–" } else { &a }, if now.is_empty() { "–" } else { &now }), true)),
            None => (!now.is_empty()).then_some((now, false)),
        }
    };
    if let Some((t, _)) = moved(|w| &w.name).filter(|m| m.1) {
        line(b, 0.0, pair(tr("Name"), t), 12.5, 400, Tone::Plain);
    }
    if let Some((t, new)) = moved(|w| &w.folder).filter(|_| card.deal != Deal::Force) {
        line(b, 0.0, pair(tr("Folder"), t), 12.5, 400, if new { Tone::Plain } else { Tone::Dim });
    }
    if let Some(w) = w.filter(|w| !w.windows.is_empty() && card.deal != Deal::Force) {
        line(b, 0.0, plural(w.windows.len() as u64, "window", "windows"), 12.5, 400, Tone::Dim);
    }
    for (mark, s) in card.rows().into_iter().filter(|_| card.deal != Deal::Force) {
        b.y += 9.0;
        let (sign, tone) = match mark {
            Row::Same => (None, Tone::Dim),
            Row::New => (Some("+"), Tone::Good),
            Row::Gone => (Some("−"), Tone::Bad),
        };
        let mut x = 0.0;
        if card.deal == Deal::Change {
            if let Some(part) = sign.and_then(|t| b.text(&Rich { text: t.into(), marks: vec![] }, 15.0, 600, 14.0, tone)) {
                b.parts.push((rect(IN, b.y - 1.0, 14.0, 20.0), part));
            }
            x = 16.0;
        }
        b.parts.push((rect(IN + x, b.y, 16.0, 18.0), Part::Icon(super::runs::sign(s), tone)));
        x += 24.0;
        // Of what goes with the whole of it, the name is enough.
        let (title, what) = (plainly(&s.title()), s.whole());
        if title != what || !whole {
            line(b, x, title, 13.0, 600, if mark == Row::Gone { Tone::Dim } else { Tone::Plain });
        }
        if !whole {
            continue;
        }
        // A command is read from the left in every language.
        if let Ok(p) = b.sh.passage(&what, CODE, 400, inner - x, false, true, &[]) {
            let tone = if mark == Row::Gone { Tone::Dim } else { Tone::Plain };
            b.put(IN + x, inner - x, Some(Part::Text { p, tone, links: vec![], codes: vec![] }));
        }
        let of = if mark == Row::Gone { card.was.as_ref() } else { w };
        all.borrow_mut().push(what);
        line(b, x, details(of, s), SMALL, 400, Tone::Dim);
        if secret(s) {
            line(b, x, tr("There may be a password in it").into(), SMALL, 400, Tone::Warn);
        }
    }
    if card.deal == Deal::Change && b.st.live(d.id).is_some_and(Live::alive) {
        b.y += 9.0;
        line(b, 0.0, tr("Takes effect at the next start").into(), 12.5, 400, Tone::Dim);
    }
    b.y += 12.0;
    b.parts.push((rect(IN, b.y, inner, 32.0), Part::Answers(d.no, card.deal)));
    b.y += 32.0 + 12.0;
    b.parts.insert(place, (rect(0.0, from, inner + 2.0 * IN, b.y - from), Part::Card(all.borrow().join("\n"))));
}
fn secret(s: &Step) -> bool {
    !Workspace { steps: vec![s.clone()], ..Default::default() }.secrets().is_empty()
}
/// How a step is started, and where.
fn details(w: Option<&Workspace>, s: &Step) -> String {
    let mut v: Vec<String> = Does::of(&s.what).map(|k| super::edits::kind_name(k).to_string()).into_iter().collect();
    match &s.what {
        Doing::Run { shell, shown, .. } => {
            v.extend(match shell {
                Shell::PowerShell => Some("PowerShell".to_string()),
                Shell::Cmd => Some("cmd".to_string()),
                Shell::None => None,
            });
            v.extend(shown.then(|| tr("In a window of its own").to_string()));
        }
        Doing::Port { within, .. } => v.push(pair(tr("Seconds"), within)),
        _ => {}
    }
    if let Some(f) = w.filter(|_| s.folder.is_some()).map(|w| w.folder_of(s)).filter(|f| !f.is_empty()) {
        v.push(pair(tr("Folder"), plainly(&f)));
    }
    if s.waits != s.what.waits() {
        v.push(if s.waits { tr("The next step waits for it") } else { tr("The next step does not wait") }.into());
    }
    v.join(comma())
}

/// Lays out what is new, and says how high all of it is.
fn lay(st: &State, sh: &Shared, w: f32) -> f32 {
    let (chat, busy) = (st.chat.all.shown(), st.chat.all.busy_here());
    let mut laid = st.chat.laid.borrow_mut();
    let key = (chat.id, w.to_bits(), st.cfg.look.font.clone(), st.rtl);
    if laid.key != key {
        *laid = Laid { key, all: vec![] };
    }
    laid.all.truncate(chat.turns.len());
    let question = chat.turns.iter().rposition(Said::asks).filter(|n| !chat.turns[*n..].iter().any(|s| s.deeds().next().is_some()));
    let pending = !busy && chat.pending();
    let goes = |n: usize| pending && n + 2 == chat.turns.len();
    for (n, s) in chat.turns.iter().enumerate() {
        let last = !busy && if s.who == Who::User { question == Some(n) } else { n + 1 == chat.turns.len() };
        let deeds: Vec<_> = s.deeds().map(|d| (d.no, format!("{:?}", d.stand), d.card.is_some() && st.live(d.id).is_some_and(Live::alive))).collect();
        let mut hash = DefaultHasher::new();
        deeds.hash(&mut hash);
        let open: Vec<_> = s.deeds().filter(|d| st.chat.unfolded.contains(&(chat.id, d.no))).map(|d| (d.no, &d.report)).collect();
        (open, goes(n)).hash(&mut hash);
        (s.text(), s.pictures().collect::<Vec<_>>(), format!("{:?}", s.state), last, smooth_core::i18n::tr("Stopped"), moment(st, s.at)).hash(&mut hash);
        let stamp = hash.finish();
        if laid.all.get(n).is_some_and(|m| m.stamp == stamp) {
            continue;
        }
        let mut b = Build { sh, st, parts: vec![], pieces: vec![], y: 0.0 };
        match s.who {
            // What a tool has said is for the AI. What was done is there to be seen already.
            Who::User if !s.asks() => {}
            Who::User => asked(&mut b, s, w, last),
            Who::Model => answered(&mut b, s, w, last, n > 0 && chat.turns[n - 1].pictures().next().is_some(), goes(n)),
        }
        let m = Message { stamp, h: b.y, parts: b.parts, pieces: b.pieces };
        if n < laid.all.len() {
            laid.all[n] = m;
        } else {
            laid.all.push(m);
        }
    }
    laid.all.iter().map(Message::room).sum::<f32>() + TOP
}
/// The question nothing has answered yet, and how far down it begins.
fn newest(st: &State) -> Option<(u64, f32)> {
    let chat = st.chat.all.shown();
    chat.turns.last().filter(|s| s.state == Came::Coming && s.silent())?;
    let n = chat.turns.len().checked_sub(2).filter(|n| chat.turns[*n].asks())?;
    let mut hash = DefaultHasher::new();
    (chat.id, n, chat.turns[n].at).hash(&mut hash);
    Some((hash.finish(), TOP + st.chat.laid.borrow().all.iter().take(n).map(Message::room).sum::<f32>()))
}
const TOP: f32 = 4.0;
const GAP: f32 = 14.0;
/// Free on the side where the mark of the list is.
const EDGE: f32 = 8.0;

/// The text of the field over its lines. Whoever finds places in it lays it out the same way.
pub fn written(sh: &Shared, mirrored: bool, text: &str, w: f32) -> Option<Passage> {
    sh.passage(text, TEXT, 400, w, rtl(text).unwrap_or(mirrored), false, &[]).ok()
}

/// What has to be said about the next question, whether it stands in the way, and what can be done about it.
type Notice = (&'static str, bool, Option<(&'static str, Act)>);
fn notice(st: &State) -> Option<Notice> {
    let (c, model, text) = (&st.chat, st.model(), st.draft(Field::Chat));
    let new = || Some((tr("New conversation"), Act::Chat(Do::New)));
    let other = || Some((tr("Model"), models(st)));
    if !st.assistant.ready {
        // An empty chat says so in its middle.
        let says = || (tr(super::slash::KEYLESS), false, Some((tr("Settings"), Act::Open(What::Settings(Page::Assistant)))));
        return (!c.all.shown().is_empty()).then(says);
    }
    if st.cfg.assistant.model.is_empty() {
        return Some((tr("Choose a model first"), true, other()));
    }
    match c.hurdle(text, model) {
        Some(Hurdle::Picture) => return Some((tr("This model cannot see pictures"), true, other())),
        Some(Hurdle::OldPicture) => return Some((tr("This model cannot see pictures"), true, new())),
        Some(Hurdle::Full) => return Some((tr("The model can take no more of this conversation"), true, new())),
        Some(Hurdle::TooLong) => return Some((tr("This is too long for the model"), true, None)),
        None => {}
    }
    match c.note {
        Some(Note::Cut) => return Some((tr("The end of the text did not fit"), true, None)),
        Some(Note::Unread) => return Some((tr("Windows could not read this picture"), true, None)),
        Some(Note::Many) => return Some((tr("No more than four pictures at once"), true, None)),
        None => {}
    }
    if let Some(id) = c.all.writing().filter(|_| !c.all.busy_here()) {
        return Some((tr("An answer is being written in another conversation"), false, Some((tr("Open"), Act::Chat(Do::Show(id))))));
    }
    match c.room(text, model) {
        Room::Little => Some((tr("This conversation is getting too long for the model"), false, new())),
        Room::Heavy => Some((tr("All of this long conversation is sent and paid for with every question"), false, new())),
        _ if st.offers().commands && !st.has_tools() => Some((tr("This model can chat, but not run commands"), false, other())),
        _ if st.cfg.assistant.workspaces && !st.has_tools() => Some((tr("This model can chat, but not manage workspaces"), false, other())),
        _ => None,
    }
}
/// Where another model is chosen: in the menu, if the service has told which ones there are.
fn models(st: &State) -> Act {
    Act::Open(if st.assistant.models.is_empty() { What::Settings(Page::Assistant) } else { What::Menu(Menu::Model) })
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let chats = &st.chat;
    let mut a = ui.p.area().inset(PAD, PAD);
    let mut head = a.cut_top(HEAD);
    head.y -= 4.0;
    ui.icon_button(head.cut_left(30.0).center(30.0, 30.0), if chats.list { g::BACK } else { g::LIST }, if chats.list { tr("Back") } else { tr("Conversations") }, Act::Chat(Do::List));
    ui.icon_button(head.cut_right(30.0).center(30.0, 30.0), g::CLOSE, tr("Close"), Act::Close);
    let (glyph, size) = if st.cfg.chat.large { (g::NARROWER, tr("Small")) } else { (g::WIDER, tr("Large")) };
    ui.icon_button(head.cut_right(30.0).center(30.0, 30.0), glyph, size, Act::Chat(Do::Large));
    ui.icon_button(head.cut_right(30.0).center(30.0, 30.0), g::ADD, tr("New conversation"), Act::Chat(Do::New));
    let chat = chats.all.shown();
    let title = match chat.title.as_str() {
        _ if chats.list => tr("Conversations"),
        // A picture alone has no words to be called by.
        "" => tr("Chat"),
        t => t,
    };
    let named = head.inset(8.0, 0.0);
    let w = (ui.p.measure(title, 15.0, 600).ceil() + 2.0).min(named.w);
    let key = if chats.list { "title:".into() } else { title_of(chat.id) };
    ui.out.sprites.push(Sprite { key, r: rect(named.x, named.y, w, named.h), draw: Drawn::Title(title.into(), c.text), badge: None, magnify: false });
    ui.out.scene = Some(if chats.list { Scene::List } else { Scene::Talk { id: chat.id, fresh: chat.is_empty(), chosen: chats.chosen == Some(chat.id) } });

    if chats.list {
        let rows = listed(st);
        if rows.is_empty() {
            return ui.empty(a, g::CHAT, tr("Nothing here yet"), "");
        }
        ui.out.body = Some((a, rows.iter().map(|r| if r.is_ok() { ROW } else { GROUP }).sum()));
        return;
    }

    field(ui, &mut a);
    a.cut_bottom(10.0);
    super::slash::above(ui, &mut a);
    if let Some((says, bad, does)) = notice(st) {
        let button = does.map(|(label, act)| (label, act, (ui.p.measure(label, 13.0, 600) + 28.0).min(a.w * 0.5)));
        let w = a.w - 46.0 - button.as_ref().map_or(0.0, |b| b.2 + 8.0);
        let h = ui.p.shared().measure(says, 12.5, 400, Some(w)).1.ceil();
        let r = a.cut_bottom((h + 16.0).max(40.0));
        ui.plate(r, 12.0, c.card);
        ui.p.icon(g::INFO, rect(r.x + 10.0, r.y, 18.0, r.h), 14.0, if bad { c.warn } else { c.dim });
        ui.para(says, rect(r.x + 36.0, r.cy() - h / 2.0, w, h), 12.5, c.text);
        if let Some((label, act, w)) = button {
            ui.button(rect(r.right() - w - 5.0, r.cy() - 15.0, w, 30.0), None, label, Kind::Normal, act);
        }
        a.cut_bottom(10.0);
    }
    if chat.is_empty() {
        ui.out.body = Some((a, a.h));
        return;
    }
    ui.out.body = Some((a, lay(st, ui.p.shared(), a.w - EDGE)));
    ui.out.end = true;
    ui.out.rise = newest(st);
}

/// The name of a conversation is a part of its own, so that it can come out of the list.
pub fn title_of(id: u64) -> String {
    format!("title:{id}")
}
/// Before the first question.
fn welcome(ui: &mut Ui, a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let r = a.center(a.w - 20.0, 130.0);
    ui.p.icon(g::CHAT, rect(r.x, r.y, r.w, 30.0), 26.0, c.faint);
    let sub = if st.chat.passing { tr("Stays only until Smooth ends") } else { "" };
    ui.center(sub, rect(r.x, r.y + 38.0, r.w, 18.0), 12.0, 400, c.faint);
    let Some(h) = st.chat.all.before.and_then(|id| st.chat.all.index.get(id)) else { return };
    let label = tr("Go on with the last one");
    let w = (ui.p.measure(label, 13.0, 600) + 44.0).min(r.w);
    let s = ui.button(rect(r.cx() - w / 2.0, r.y + 66.0, w, 32.0), None, label, Kind::Normal, Act::Chat(Do::Show(h.id)));
    s.detail = h.title.clone();
    ui.center(&h.title, rect(r.x, r.y + 102.0, r.w, 18.0), 12.0, 400, c.dim);
}

/// What is being written, with its pictures, at the lower end of `a`.
fn field(ui: &mut Ui, a: &mut Rect) {
    let (st, c) = (ui.st, ui.c);
    let chats = &st.chat;
    let on = st.field == Some(Field::Chat);
    let empty = Default::default();
    let t = st.drafts.get(&Field::Chat).unwrap_or(&empty);
    let text = if on { t.display_text() } else { t.text.clone() };
    let w = a.w - 28.0;
    let Some(p) = written(ui.p.shared(), st.rtl, &text, w) else { return };
    let seen = p.height.clamp(LINE, LINE * LINES);
    let pictures = if chats.pictures.is_empty() && chats.loading == 0 { 0.0 } else { THUMB + 10.0 };
    let r = a.cut_bottom(10.0 + pictures + seen + 6.0 + FOOT);
    ui.plate(r, ROUND, if on { c.raised } else { c.well });
    if on && c.edge.is_some() {
        ui.chosen(r, ROUND, 0.0);
    }
    let s = ui.spot(r, tr("Ask something"), ROUND, Act::Field(Field::Chat));
    (s.role, s.glow) = (Role::Field, None);
    let mut q = r.inset(14.0, 10.0);
    if pictures > 0.0 {
        let mut row = q.cut_top(pictures);
        for n in &chats.pictures {
            let b = row.cut_left(THUMB + 8.0);
            let b = rect(b.x, b.y, THUMB, THUMB);
            picture(ui, (DRAFT, *n), b);
            let x = rect(b.right() - 19.0, b.y + 1.0, 18.0, 18.0);
            ui.p.fill(x, 9.0, c.solid);
            ui.p.icon(g::CLOSE, x, 9.0, c.text);
            let s = ui.spot(x, tr("Remove"), 9.0, Act::Chat(Do::Drop(*n)));
            (s.tip, s.detail) = (Some(tr("Remove").into()), tr("Picture").into());
        }
        for _ in 0..chats.loading {
            let b = row.cut_left(THUMB + 8.0);
            ui.plate(rect(b.x, b.y, THUMB, THUMB), 10.0, c.track);
        }
    }
    let a = rect(q.x, q.y, w, seen);
    // Keep the caret in view.
    let (x, y, h) = p.caret(units(&text, if on { t.display_caret() } else { t.caret }));
    let h = if h > 0.0 { h } else { LINE };
    let top = chats.top.get().clamp((y + h - seen).max(0.0), y.max(0.0)).clamp(0.0, (p.height - seen).max(0.0));
    chats.top.set(top);
    let whole = rect(a.x, a.y - top, w, p.height);
    ui.out.edits.push((Field::Chat, whole, TEXT));
    ui.p.clip(a.inset(-2.0, -1.0));
    if text.is_empty() {
        ui.text(if st.assistant.ready { tr("Ask something") } else { tr("Type / for a command") }, a, TEXT, 400, c.faint);
    }
    let unit = |r: (usize, usize)| units(&text, r.0)..units(&text, r.1);
    let preedit = on.then(|| t.preedit_range()).flatten();
    if on && preedit.is_none() {
        for b in ui.p.places(&p, whole, unit(t.selection())) {
            ui.p.fill(b, 3.0, c.accent.alpha(0.35));
        }
    }
    ui.p.passage(&p, whole, c.text, c.accent);
    for b in preedit.map(|r| ui.p.places(&p, whole, unit(r))).unwrap_or_default() {
        ui.p.fill(rect(b.x, b.bottom() - 2.0, b.w.max(2.0), 1.5), 0.75, c.accent.alpha(0.85));
    }
    let x = if ui.p.mirrored() { w - x - 1.6 } else { x };
    super::slash::ghost(ui, &text, rect(a.x, a.y + y - top, w, h), x, rtl(&text).unwrap_or(st.rtl) != st.rtl);
    ui.p.unclip();
    if on {
        ui.out.caret = Some(rect(a.x + x, a.y + y - top, 1.6, h));
    }

    let mut foot = rect(r.x + 6.0, r.bottom() - FOOT - 2.0, r.w - 12.0, FOOT);
    let b = foot.cut_right(32.0).center(30.0, 30.0);
    if chats.all.busy_here() {
        ui.p.fill(b, 15.0, c.accent);
        ui.p.icon(g::STOP, b, 12.0, c.on_accent);
        ui.spot(b, tr("Stop"), 15.0, Act::Chat(Do::Stop)).tip = Some(tr("Stop").into());
    } else {
        let can = st.can_go();
        if can {
            ui.p.fill(b, 15.0, c.accent);
        } else {
            ui.plate(b, 15.0, c.track);
        }
        ui.p.icon(g::SEND, b, 14.0, if can { c.on_accent } else { c.faint });
        ui.spot(b, tr("Send"), 15.0, Act::Chat(Do::Send)).tip = Some(tr("Send").into());
    }
    if chats.away {
        ui.icon_button(foot.cut_right(32.0).center(28.0, 28.0), g::DOWN, tr("To the end"), Act::Chat(Do::End));
    }
    let name = st.model().map_or(st.cfg.assistant.model.as_str(), |m| &m.name);
    if !name.is_empty() {
        let w = (ui.p.measure(name, SMALL, 400) + 18.0).min(foot.w - 8.0);
        let b = rect(foot.x, foot.cy() - 12.0, w, 24.0);
        ui.text(name, b.inset(8.0, 0.0), SMALL, 400, c.dim);
        ui.spot(b, tr("Model"), 12.0, models(st)).detail = name.into();
    }
}

fn picture(ui: &mut Ui, key: (u64, u32), r: Rect) {
    match ui.st.chat.looks.get(&key) {
        Some(b) => ui.p.image(b, r, 10.0, 1.0),
        None => {
            ui.plate(r, 10.0, ui.c.track);
            ui.p.icon(g::PICTURE, r, 16.0, ui.c.faint);
        }
    }
}

/// The list, with the names of its groups between.
fn listed(st: &State) -> Vec<Result<&Head, Age>> {
    let today = st.today();
    let mut out = vec![];
    let mut last = None;
    let of = |h: &Head| age(Date::of(smooth_platform::util::to_local(h.used)), today);
    for h in st.chat.all.index.sorted() {
        let now = of(h);
        if last != Some(now) {
            out.push(Err(now));
            last = Some(now);
        }
        out.push(Ok(h));
    }
    out
}

pub fn body(ui: &mut Ui) {
    let st = ui.st;
    let a = ui.p.area();
    if st.chat.list {
        return list(ui, a);
    }
    if st.chat.all.shown().is_empty() {
        return if st.assistant.ready { welcome(ui, a) } else { super::slash::keyless(ui, a) };
    }
    lay(st, ui.p.shared(), a.w - EDGE);
    let laid = st.chat.laid.borrow();
    let chat = st.chat.all.shown();
    let mut y = TOP;
    for (n, (m, s)) in laid.all.iter().zip(&chat.turns).enumerate() {
        // All of it in one piece, for those who have it read to them.
        let s_text = s.text();
        if !s_text.is_empty() && s.state != Came::Coming {
            let spot = ui.spot(rect(0.0, y, a.w - EDGE, m.h), &s_text, 0.0, Act::None);
            (spot.glow, spot.detail) = (None, moment(st, s.at));
        }
        for (i, (r, part)) in m.parts.iter().enumerate() {
            paint(ui, r.offset(0.0, y), part, n, s, chat.id, picked::marked(st, n, m, i));
        }
        y += m.room();
    }
}

/// `marked`: what is selected of its text.
fn paint(ui: &mut Ui, r: Rect, part: &Part, n: usize, s: &Said, id: u64, marked: Option<Range<u32>>) {
    let (st, c) = (ui.st, ui.c);
    let copied = |piece: Option<usize>| st.chat.copied == Some((n, piece));
    let small = |ui: &mut Ui, r: Rect, glyph: char, label: &str, act: Act| {
        ui.p.icon(glyph, r, 13.0, c.faint);
        ui.spot(r, label, r.h / 2.0, act).tip = Some(label.to_string());
    };
    match part {
        Part::Plate => ui.plate(r, ROUND, c.track),
        Part::Well => ui.plate(r, 10.0, c.well),
        Part::Go => {
            let w = (ui.p.measure(tr("Continue"), 13.0, 600) + 32.0).min(r.w);
            ui.button(rect(r.x, r.y, w, r.h), None, tr("Continue"), Kind::Primary, Act::Chat(Do::Again));
        }
        Part::Text { p, tone, links, codes } => {
            for b in codes {
                ui.p.fill(b.offset(r.x, r.y).inset(-2.0, 1.0), 4.0, c.track);
            }
            picked::light(ui, p, r, marked);
            ui.p.passage(p, r, tone.of(&c), c.accent);
            for (boxes, to) in links {
                for b in boxes {
                    // Where it really leads is there to be read before the click.
                    let s = ui.spot(b.offset(r.x, r.y), to, 4.0, Act::Url(to.clone()));
                    s.tip = Some(to.clone());
                }
            }
        }
        Part::When { text, ends: true } => ui.right(text, r, 11.5, 400, c.faint),
        Part::When { text, .. } => ui.text(text, r, 11.5, 400, c.faint),
        Part::Sign(t) => ui.right(t, r, TEXT, 400, c.dim),
        Part::Bar => ui.p.fill(r, 1.5, c.line),
        Part::Rule => ui.p.fill(r, 0.5, c.line),
        Part::Code { p, name, text, nth } => {
            ui.plate(r, 12.0, c.well);
            ui.text(name, rect(r.x + 12.0, r.y + 4.0, r.w - 50.0, 24.0), 11.5, 400, c.faint);
            let done = copied(Some(*nth));
            small(
                ui,
                rect(r.right() - 30.0, r.y + 3.0, 26.0, 26.0),
                if done { g::CHECK } else { g::COPY },
                if done { tr("Copied") } else { tr("Copy") },
                Act::Chat(Do::Copy(n, Some(*nth), text.clone())),
            );
            let inner = code_in(r, p);
            picked::light(ui, p, inner, marked);
            ui.p.passage(p, inner, c.text, c.accent);
        }
        Part::Picture(p) => picture(ui, (id, *p), r),
        Part::Wait => ui.out.wait = Some(rect(r.x + 2.0, r.cy() - 3.0, 26.0, 6.0)),
        Part::Copy => {
            let done = copied(None);
            small(ui, r, if done { g::CHECK } else { g::COPY }, if done { tr("Copied") } else { tr("Copy") }, Act::Chat(Do::Copy(n, None, s.text())))
        }
        Part::Again => small(ui, r, g::REFRESH, tr("Try again"), Act::Chat(Do::Again)),
        Part::Edit => small(ui, r, g::EDIT, tr("Change the question"), Act::Chat(Do::Edit)),
        Part::Deed(no) => {
            if let Some(d) = s.deeds().find(|d| d.no == *no) {
                deed(ui, r, d);
            }
        }
        Part::Card(all) => {
            ui.plate(r, ROUND, c.card);
            ui.chosen(r, ROUND, 0.0);
            ui.spot(r, all, ROUND, Act::None).glow = None;
            // It is read from its beginning, and a long one ends further down with its buttons.
            ui.out.centre = Some(rect(r.x, r.y, r.w, 40.0));
        }
        Part::Icon(glyph, tone) => ui.p.icon(*glyph, r, 14.0, tone.of(&c)),
        Part::Answers(no, deal) => answers(ui, r, (id, *no), *deal),
    }
}
/// What was done for the AI, or not, and how it stands now. That comes from Smooth, whatever the AI says about it.
fn deed(ui: &mut Ui, r: Rect, d: &Deed) {
    let (st, c) = (ui.st, ui.c);
    let (glyph, label) = verb(d.deal);
    // Only the last start has anything to do with what runs now.
    let last = st.chat.all.shown().turns.iter().flat_map(Said::deeds).filter(|o| o.deal == Deal::Start && o.id == d.id).map(|o| o.no).max();
    let live = st.live(d.id).filter(|_| d.deal == Deal::Start && last == Some(d.no));
    if d.deal == Deal::Command {
        return commanded(ui, r, d);
    }
    let (says, tone) = match d.stand {
        Stand::Running => (String::new(), Tone::Dim),
        Stand::Done => match live {
            Some(l) => (super::runs::summary(l), if l.failed().is_some() || l.resists() { Tone::Warn } else { Tone::Good }),
            None if matches!(d.deal, Deal::List | Deal::Read | Deal::Status | Deal::Output) => (String::new(), Tone::Dim),
            None => (tr("Finished").into(), Tone::Dim),
        },
        Stand::Waiting => (tr("Waiting for your answer").into(), Tone::Warn),
        Stand::Refused | Stand::Expired => (tr("Not accepted").into(), Tone::Dim),
        Stand::Failed => (tr("That did not work").into(), Tone::Warn),
        Stand::Undone => (tr("Undone").into(), Tone::Dim),
    };
    let what = if d.name.is_empty() { label.to_string() } else { pair(label, plainly(&d.name)) };
    ui.plate(r, 10.0, c.card);
    let s = ui.spot(r, &what, 10.0, Act::None);
    (s.glow, s.detail) = (None, says.clone());
    let mut q = r.inset(10.0, 0.0);
    ui.p.icon(glyph, q.cut_left(16.0), 13.0, c.dim);
    q.cut_left(8.0);
    let does = if d.undoable(&st.workspaces, smooth_platform::util::now()) { Some((tr("Undo"), Act::Chat(Do::Undo(d.no)))) } else { live.map(|_| (tr("Open"), Act::Open(What::Run(d.id)))) };
    if let Some((label, act)) = does {
        let w = (ui.p.measure(label, 13.0, 600) + 24.0).min(q.w * 0.4);
        ui.button(q.cut_right(w).center(w, 26.0), None, label, Kind::Normal, act).detail = plainly(&d.name);
        q.cut_right(8.0);
    }
    if !says.is_empty() {
        let w = (ui.p.measure(&says, SMALL, 400) + 2.0).min(q.w * 0.5);
        ui.right(&says, q.cut_right(w), SMALL, 400, tone.of(&c));
        q.cut_right(8.0);
    }
    ui.text(&what, q, 13.0, 400, c.text);
}
/// How a command is doing. A click shows what the AI was told.
fn commanded(ui: &mut Ui, r: Rect, d: &Deed) {
    let (st, c) = (ui.st, ui.c);
    let live = st.live(run_id(st.chat.all.shown().id, d.no)).filter(|l| l.alive());
    let (says, tone) = match d.stand {
        Stand::Running => live.map_or((tr("Finished").to_string(), Tone::Dim), |l| (super::runs::summary(l), if l.resists() { Tone::Warn } else { Tone::Good })),
        Stand::Waiting => (tr("Waiting for your answer").into(), Tone::Warn),
        Stand::Refused | Stand::Expired => (tr("Not accepted").into(), Tone::Dim),
        Stand::Failed => (tr("That did not work").into(), Tone::Warn),
        Stand::Done | Stand::Undone => (tr("Finished").into(), Tone::Dim),
    };
    let what = plainly(&d.name.split_whitespace().collect::<Vec<_>>().join(" "));
    ui.plate(r, 10.0, c.card);
    ui.spot(r, &what, 10.0, Act::Chat(Do::Unfold(d.no))).detail = says.clone();
    let mut q = r.inset(10.0, 0.0);
    ui.p.icon(g::CODE, q.cut_left(16.0), 13.0, c.dim);
    q.cut_left(8.0);
    if let Some(l) = live {
        let (label, act) = if l.resists() { (tr("End"), Act::Open(What::Menu(Menu::EndRun(l.workspace.id)))) } else { (tr("Stop"), Act::Chat(Do::Halt(d.no))) };
        let w = (ui.p.measure(label, 13.0, 600) + 24.0).min(q.w * 0.4);
        ui.button(q.cut_right(w).center(w, 26.0), None, label, Kind::Normal, act).detail.clone_from(&what);
        q.cut_right(8.0);
    }
    let w = (ui.p.measure(&says, SMALL, 400) + 2.0).min(q.w * 0.5);
    ui.right(&says, q.cut_right(w), SMALL, 400, tone.of(&c));
    q.cut_right(8.0);
    ui.text(&what, q, 13.0, 400, c.text);
}
fn answers(ui: &mut Ui, r: Rect, card: (u64, u32), deal: Deal) {
    let no = card.1;
    let does = match deal {
        Deal::Delete | Deal::Start | Deal::Stop | Deal::Close | Deal::Force => verb(deal).1,
        _ => tr("Save"),
    };
    let mut all = vec![(does, Kind::Primary, Do::Accept(no)), (tr("Cancel"), Kind::Normal, Do::Refuse(no))];
    if matches!(deal, Deal::Create | Deal::Change) {
        all.push((tr("Edit"), Kind::Quiet, Do::ByHand(no)));
    }
    let chat = ui.st.chat.all.shown();
    if let Some(cmd) = chat.deed(no).and_then(|d| d.card.as_ref()?.command.as_ref()) {
        let sure = ui.st.chat.sure == Some(card);
        all[0].0 = if sure { tr("Run anyway") } else { tr("Run") };
        if !cmd.shown {
            all.push((tr("In a window"), Kind::Normal, Do::InWindow(no)));
        }
        if sure {
            // Whoever only clicks twice hits this one.
            all.swap(0, 1);
        }
    }
    let need: Vec<f32> = all.iter().map(|b| (ui.p.measure(b.0, 13.0, 600) + 28.0).max(72.0)).collect();
    let fit = ((r.w - 6.0 * (all.len() - 1) as f32) / need.iter().sum::<f32>()).min(1.0);
    // A click that was meant for something else a moment ago must not hit one of them.
    let ripe = ui.st.chat.ripe == Some(card);
    let mut q = r;
    for ((label, kind, does), w) in all.into_iter().zip(need) {
        let at = q.cut_right(w * fit);
        ui.button(at, None, label, if ripe { kind } else { Kind::Quiet }, if ripe { Act::Chat(does) } else { Act::None });
        q.cut_right(6.0);
    }
}

fn list(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    for row in listed(st) {
        let (key, high) = row.map_or_else(|when| (u64::MAX - when as u64, GROUP), |h| (h.id, ROW));
        ui.out.rows.push(Line { key, y: a.y, h: high });
        let h = match row {
            Ok(h) => h,
            Err(when) => {
                let name = match when {
                    Age::Today => tr("Today"),
                    Age::Yesterday => tr("Yesterday"),
                    Age::Week => tr("This week"),
                    Age::Older => tr("Earlier"),
                };
                ui.text(name, a.cut_top(GROUP).inset(8.0, 0.0), 12.0, 600, c.faint);
                continue;
            }
        };
        let r = a.cut_top(ROW).inset(0.0, 2.0);
        if h.id == st.chat.all.shown().id {
            ui.plate(r, 12.0, c.card);
        }
        let menu = || Act::Open(What::Menu(Menu::Chat(h.id)));
        let title = if h.title.is_empty() { tr("Picture") } else { &h.title };
        let (writing, unseen) = (st.chat.all.writing() == Some(h.id), st.chat.all.unseen == Some(h.id));
        let s = ui.spot(r, title, 12.0, Act::Chat(Do::Show(h.id)));
        s.alt = menu();
        s.detail = if unseen { tr("The answer is here").into() } else { String::new() };
        let mut q = r.inset(8.0, 0.0);
        ui.icon_button(q.cut_right(30.0).center(30.0, 30.0), g::MORE, tr("Menu"), menu());
        q.cut_right(6.0);
        if h.kept {
            ui.p.icon(g::PIN, q.cut_right(18.0), 12.0, c.dim);
        }
        if writing || unseen {
            let d = q.cut_right(14.0);
            ui.p.circle(d.cx(), d.cy(), 3.5, if unseen { c.accent } else { c.faint });
        }
        ui.text(title, q, 13.5, 400, c.text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::chars;
    use crate::ui::tests::Easel;
    use smooth_core::ai::{Event, Model, Why};
    use smooth_core::edit::TextBox;

    pub(super) fn state() -> State {
        let mut st = crate::ui::tests::state();
        st.assistant.ready = true;
        st.cfg.assistant.model = "m".into();
        st
    }
    pub(super) fn answer(st: &mut State, text: &str) {
        st.chat.all.say("A question", 0, 1);
        st.chat.all.answer(1, 1);
        st.chat.all.hear(1, &Event::Text(text.into()), 2, true);
    }
    #[test]
    fn only_the_message_that_changes_is_laid_out_again() {
        let easel = Easel::new();
        let mut st = state();
        answer(&mut st, "First");
        let before = lay(&st, &easel.gfx.shared, 380.0);
        let stamps = |st: &State| st.chat.laid.borrow().all.iter().map(|m| m.stamp).collect::<Vec<_>>();
        let was = stamps(&st);
        st.chat.all.hear(1, &Event::Text("\n\nand\n\n```rust\nfn main() {}\n```\n".into()), 2, true);
        assert!(lay(&st, &easel.gfx.shared, 380.0) > before);
        let is = stamps(&st);
        assert!(was[0] == is[0] && was[1] != is[1] && is.len() == 2);
    }
    #[test]
    fn the_answer_can_be_copied_and_asked_for_again_only_when_it_is_over() {
        let easel = Easel::new();
        let mut st = state();
        answer(&mut st, "Yes");
        let has = |st: &State, what: fn(&Part) -> bool| {
            lay(st, &easel.gfx.shared, 380.0);
            st.chat.laid.borrow().all.iter().flat_map(|m| &m.parts).any(|p| what(&p.1))
        };
        assert!(!has(&st, |p| matches!(p, Part::Copy | Part::Again | Part::Edit)));
        st.chat.all.hear(1, &Event::End(Why::Done), 3, true);
        for what in [(|p| matches!(p, Part::Copy)) as fn(&Part) -> bool, |p| matches!(p, Part::Again), |p| matches!(p, Part::Edit)] {
            assert!(has(&st, what));
        }
    }
    #[test]
    fn a_message_says_when_it_was_written() {
        let easel = Easel::new();
        let mut st = state();
        answer(&mut st, "Yes");
        st.chat.all.hear(1, &Event::End(Why::Done), 3, true);
        lay(&st, &easel.gfx.shared, 380.0);
        let laid = st.chat.laid.borrow();
        let sides: Vec<_> = laid.all.iter().flat_map(|m| &m.parts).filter_map(|p| if let Part::When { ends, .. } = &p.1 { Some(*ends) } else { None }).collect();
        assert_eq!(sides, [true, false]);
        drop(laid);
        let now = smooth_platform::util::now();
        assert!(moment(&st, 0).is_empty() && moment(&st, now).len() < moment(&st, now - 9 * 86_400).len(), "the day only if it is another one");
    }
    #[test]
    fn a_question_is_new_until_something_answers_it() {
        let easel = Easel::new();
        let mut st = state();
        answer(&mut st, "Yes");
        st.chat.all.hear(1, &Event::End(Why::Done), 3, true);
        let first = lay(&st, &easel.gfx.shared, 380.0);
        assert_eq!(newest(&st), None);
        st.chat.all.say("Another", 0, 4);
        st.chat.all.answer(2, 4);
        lay(&st, &easel.gfx.shared, 380.0);
        let (_, y) = newest(&st).unwrap();
        // The buttons below what was the last message are gone.
        assert!(y > TOP && y <= first, "{y} of {first}");
        st.chat.all.hear(2, &Event::Text("Well".into()), 5, true);
        assert_eq!(newest(&st), None);
    }
    /// A card for that, in a conversation of its own.
    fn carded(deal: Deal, was: Option<Workspace>, now: Option<Workspace>) -> State {
        use smooth_core::chat::Piece;
        let mut st = state();
        st.chat.all.say("Do it", 0, 1);
        st.chat.all.answer(1, 1);
        st.chat.all.stop(1, true);
        let mut chat = st.chat.all.take(st.chat.all.shown().id).unwrap();
        let card = Some(Box::new(Card { deal, was, now, ..Default::default() }));
        let d = Deed { no: 1, call: None, deal, name: "Shop".into(), id: 1, stand: Stand::Waiting, card, undo: None, report: None, at: 1 };
        chat.turns = vec![chat.turns[0].clone(), Said { state: Came::Whole, ..Said::new(Who::Model, vec![Piece::Deed(d)], 1) }];
        st.chat.all.put(chat);
        st
    }
    fn shop(line: &str) -> Workspace {
        let what = Doing::Run { line: line.into(), shell: Shell::PowerShell, shown: false, lasts: true };
        Workspace { id: 1, name: "Shop".into(), folder: "C:\\Shop".into(), steps: vec![Step::new(what)], ..Default::default() }
    }
    fn spots(st: &State) -> Vec<(String, Act)> {
        let easel = Easel::new();
        let h = lay(st, &easel.gfx.shared, 380.0 - EDGE);
        easel.draw(st, crate::ui::tests::screen(900.0), (380.0, h), body).spots.into_iter().map(|s| (s.label, s.act)).collect()
    }
    #[test]
    fn a_card_shows_a_long_command_to_its_end() {
        let long = format!("echo {}the-end", "a-word-of-many ".repeat(40));
        let st = carded(Deal::Create, None, Some(shop(&long)));
        assert!(spots(&st).iter().any(|s| s.0.contains(&long)));
        let high = |line: &str| lay(&carded(Deal::Create, None, Some(shop(line))), &Easel::new().gfx.shared, 372.0);
        assert!(high(&long) > high("echo") + 100.0, "it goes on in further lines");
    }
    #[test]
    fn the_buttons_of_a_card_do_nothing_before_it_could_be_read() {
        let mut st = carded(Deal::Create, None, Some(shop("echo")));
        let acts = |st: &State| spots(st).into_iter().filter(|s| matches!(s.1, Act::Chat(Do::Accept(1) | Do::Refuse(1) | Do::ByHand(1)))).map(|s| s.0).collect::<Vec<_>>();
        assert!(acts(&st).is_empty());
        st.chat.ripe = Some((st.chat.all.shown().id, 2));
        assert!(acts(&st).is_empty(), "that was another card");
        st.chat.ripe = st.chat.card();
        assert_eq!(acts(&st), ["Save", "Cancel", "Edit"]);
        let mut st = carded(Deal::Delete, Some(shop("echo")), None);
        st.chat.ripe = st.chat.card();
        assert_eq!(acts(&st), ["Delete", "Cancel"]);
    }
    pub(super) fn proposal(line: &str) -> State {
        use smooth_core::ai::commands::check;
        let mut st = carded(Deal::Command, None, None);
        let id = st.chat.all.shown().id;
        let mut chat = st.chat.all.take(id).unwrap();
        for p in &mut chat.turns[1].parts {
            if let smooth_core::chat::Piece::Deed(d) = p {
                let c = Command { line: line.into(), folder: "C:\\x".into(), shell: Shell::PowerShell, shown: false, lasts: false, why: "To see".into() };
                let card = d.card.as_mut().unwrap();
                (card.warnings, card.command, d.name) = (check(&c).unwrap(), Some(c), line.into());
            }
        }
        st.chat.all.put(chat);
        st.chat.ripe = st.chat.card();
        st
    }
    #[test]
    fn a_proposed_command_is_all_there_and_says_what_speaks_against_it() {
        let acts = |st: &State| spots(st).into_iter().filter(|s| matches!(s.1, Act::Chat(Do::Accept(1) | Do::Refuse(1) | Do::InWindow(1)))).map(|s| s.0).collect::<Vec<_>>();
        let long = format!("echo a\necho {}the-end", "a-word-of-many ".repeat(60));
        let mut st = proposal(&long);
        assert!(spots(&st).iter().any(|s| s.0.contains(&long) && s.0.contains("C:\\x") && s.0.contains("To see")));
        assert_eq!(acts(&st), ["Run", "Cancel", "In a window"]);
        st.chat.ripe = None;
        assert!(acts(&st).is_empty());
        let mut st = proposal("rm -r x");
        assert!(spots(&st).iter().any(|s| s.0.contains("Deletes files and folders with all that is in them")));
        st.chat.sure = st.chat.card();
        assert_eq!(acts(&st), ["Cancel", "Run anyway", "In a window"], "the second click is at another place");
    }
    #[test]
    fn what_the_ai_was_told_can_be_read() {
        let mut st = proposal("npm test");
        let id = st.chat.all.shown().id;
        let mut chat = st.chat.all.take(id).unwrap();
        for p in &mut chat.turns[1].parts {
            if let smooth_core::chat::Piece::Deed(d) = p {
                (d.stand, d.card, d.report) = (Stand::Failed, None, Some("It ended with the code 1".into()));
            }
        }
        st.chat.all.put(chat);
        let copies = |st: &State| spots(st).into_iter().filter_map(|s| if let Act::Chat(Do::Copy(_, _, t)) = s.1 { Some(t) } else { None }).collect::<Vec<_>>();
        assert!(copies(&st).is_empty() && spots(&st).iter().any(|s| matches!(s.1, Act::Chat(Do::Unfold(1)))));
        st.chat.unfolded.insert((id, 1));
        assert_eq!(copies(&st), ["npm test\n\nIt ended with the code 1"]);
    }
    #[test]
    fn what_tools_say_takes_no_room() {
        use smooth_core::ai::CallResult;
        use smooth_core::chat::Piece;
        let easel = Easel::new();
        let mut st = state();
        answer(&mut st, "Yes");
        st.chat.all.hear(1, &Event::End(Why::Done), 3, true);
        let before = lay(&st, &easel.gfx.shared, 380.0);
        let mut chat = st.chat.all.take(st.chat.all.shown().id).unwrap();
        let r = CallResult { id: "1".into(), name: "list_workspaces".into(), text: "A lot".into(), failed: false };
        chat.turns.insert(1, Said::new(Who::User, vec![Piece::Result(r)], 1));
        st.chat.all.put(chat);
        assert_eq!(lay(&st, &easel.gfx.shared, 380.0), before);
    }
    #[test]
    fn what_stands_in_the_way_is_said_with_a_way_out() {
        let mut st = state();
        st.drafts.insert(Field::Chat, TextBox::new("a"));
        assert!(notice(&st).is_none());
        st.chat.pictures.push(1);
        assert!(notice(&st).is_none(), "nobody knows, so nobody claims anything");
        st.assistant.models = vec![Model { id: "m".into(), images: Some(false), ..Default::default() }];
        assert!(matches!(notice(&st), Some((_, true, Some((_, Act::Open(What::Menu(Menu::Model))))))));
        st.chat.pictures.clear();
        st.assistant.models[0].room = Some(1);
        st.drafts.insert(Field::Chat, TextBox::new("a much longer question than that"));
        assert!(matches!(notice(&st), Some((_, true, None))), "another conversation would not help");
        st.cfg.assistant.model.clear();
        assert!(notice(&st).is_some());
    }
    #[test]
    fn places_in_the_field_are_found_again() {
        let easel = Easel::new();
        let text = "One line\nand a second one that is long enough to be broken into several of them";
        let p = written(&easel.gfx.shared, false, text, 160.0).unwrap();
        assert!(p.lines().len() > 3);
        for at in [0, 4, 9, 30, 60] {
            let (x, y, h) = p.caret(units(text, at));
            assert_eq!(chars(text, p.at(x + 0.5, y + h / 2.0)), at);
        }
    }
}
