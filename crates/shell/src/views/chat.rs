//! The conversation with an AI, the field below it, and the list of the conversations before.
use crate::chat::{units, Do, Note};
use crate::state::*;
use crate::ui::*;
use smooth_compose::painter::Shared;
use smooth_compose::{Look, Passage};
use smooth_core::ai::{Fault, Who};
use smooth_core::chat::{age, Age, Head, Hurdle, Room, Said, State as Came, DRAFT};
use smooth_core::color::Color;
use smooth_core::date::Date;
use smooth_core::i18n::tr;
use smooth_core::marks::{read, rtl, Block, Mark, Rich};
use smooth_core::{rect, Rect};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

const PAD: f32 = 16.0;
const HEAD: f32 = 34.0;
const TEXT: f32 = 14.0;
const CODE: f32 = 12.5;
const SMALL: f32 = 12.0;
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
    h: f32,
}
enum Part {
    Plate,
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
}
#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Plain,
    Dim,
    Bad,
}

/// Puts the parts of a message below each other.
struct Build<'a> {
    sh: &'a Shared,
    st: &'a State,
    parts: Vec<(Rect, Part)>,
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
    fn button(&mut self, x: f32, part: Part) {
        self.parts.push((rect(x, self.y, 26.0, 26.0), part));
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
}
fn answered(b: &mut Build, s: &Said, w: f32, last: bool, pictures: bool) {
    let coming = s.state == Came::Coming;
    let blocks = read(&s.text(), coming);
    let mut nth = 0;
    for (i, block) in blocks.iter().enumerate() {
        if i > 0 {
            let list = matches!((&blocks[i - 1], block), (Block::Item { .. }, Block::Item { .. }));
            b.y += if list { 4.0 } else { 9.0 };
        }
        b.block(block, w, &mut nth);
    }
    if coming {
        if blocks.is_empty() {
            b.parts.push((rect(0.0, b.y, 40.0, LINE), Part::Wait));
            b.y += LINE;
        }
        return;
    }
    let gap = if blocks.is_empty() { 0.0 } else { 8.0 };
    let (says, tone) = match &s.state {
        Came::Stopped => (tr("Stopped"), Tone::Dim),
        Came::Long => (tr("The model had no room for the rest"), Tone::Dim),
        Came::Refused => (tr("The service does not answer this"), Tone::Dim),
        Came::Halted => (tr("Stopped"), Tone::Dim),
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
    b.y += if x > 0.0 { 26.0 } else { 0.0 };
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
    let question = chat.turns.iter().rposition(|s| s.who == Who::User);
    for (n, s) in chat.turns.iter().enumerate() {
        let last = !busy && if s.who == Who::User { question == Some(n) } else { n + 1 == chat.turns.len() };
        let mut hash = DefaultHasher::new();
        (s.text(), s.pictures().collect::<Vec<_>>(), format!("{:?}", s.state), last, smooth_core::i18n::tr("Stopped")).hash(&mut hash);
        let stamp = hash.finish();
        if laid.all.get(n).is_some_and(|m| m.stamp == stamp) {
            continue;
        }
        let mut b = Build { sh, st, parts: vec![], y: 0.0 };
        match s.who {
            Who::User => asked(&mut b, s, w, last),
            Who::Model => answered(&mut b, s, w, last, n > 0 && chat.turns[n - 1].pictures().next().is_some()),
        }
        let m = Message { stamp, h: b.y, parts: b.parts };
        if n < laid.all.len() {
            laid.all[n] = m;
        } else {
            laid.all.push(m);
        }
    }
    laid.all.iter().map(|m| m.h + GAP).sum::<f32>() + TOP
}
/// The question nothing has answered yet, and how far down it begins.
fn newest(st: &State) -> Option<(u64, f32)> {
    let chat = st.chat.all.shown();
    chat.turns.last().filter(|s| s.state == Came::Coming && s.silent())?;
    let n = chat.turns.iter().rposition(|s| s.who == Who::User)?;
    let mut hash = DefaultHasher::new();
    (chat.id, n, chat.turns[n].at).hash(&mut hash);
    Some((hash.finish(), TOP + st.chat.laid.borrow().all.iter().take(n).map(|m| m.h + GAP).sum::<f32>()))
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
    ui.text(title, head.inset(8.0, 0.0), 15.0, 600, c.text);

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
        return welcome(ui, a);
    }
    ui.out.body = Some((a, lay(st, ui.p.shared(), a.w - EDGE)));
    ui.out.end = true;
    ui.out.rise = newest(st);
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
        ui.text(tr("Ask something"), a, TEXT, 400, c.faint);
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
    ui.p.unclip();
    if on {
        let x = if ui.p.mirrored() { w - x - 1.6 } else { x };
        ui.out.caret = Some(rect(a.x + x, a.y + y - top, 1.6, h));
    }

    let mut foot = rect(r.x + 6.0, r.bottom() - FOOT - 2.0, r.w - 12.0, FOOT);
    let b = foot.cut_right(32.0).center(30.0, 30.0);
    if chats.all.busy_here() {
        ui.p.fill(b, 15.0, c.accent);
        ui.p.icon(g::STOP, b, 12.0, c.on_accent);
        ui.spot(b, tr("Stop"), 15.0, Act::Chat(Do::Stop)).tip = Some(tr("Stop").into());
    } else {
        let can = st.can_send();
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
    lay(st, ui.p.shared(), a.w - EDGE);
    let laid = st.chat.laid.borrow();
    let chat = st.chat.all.shown();
    let mut y = TOP;
    for (n, (m, s)) in laid.all.iter().zip(&chat.turns).enumerate() {
        // All of it in one piece, for those who have it read to them.
        let s_text = s.text();
        if !s_text.is_empty() && s.state != Came::Coming {
            ui.spot(rect(0.0, y, a.w - EDGE, m.h), &s_text, 0.0, Act::None).glow = None;
        }
        for (r, part) in &m.parts {
            paint(ui, r.offset(0.0, y), part, n, s, chat.id);
        }
        y += m.h + GAP;
    }
}

fn paint(ui: &mut Ui, r: Rect, part: &Part, n: usize, s: &Said, id: u64) {
    let (st, c) = (ui.st, ui.c);
    let copied = |piece: Option<usize>| st.chat.copied == Some((n, piece));
    let small = |ui: &mut Ui, r: Rect, glyph: char, label: &str, act: Act| {
        ui.p.icon(glyph, r, 13.0, c.faint);
        ui.spot(r, label, r.h / 2.0, act).tip = Some(label.to_string());
    };
    match part {
        Part::Plate => ui.plate(r, ROUND, c.track),
        Part::Text { p, tone, links, codes } => {
            for b in codes {
                ui.p.fill(b.offset(r.x, r.y).inset(-2.0, 1.0), 4.0, c.track);
            }
            let col: Color = match tone {
                Tone::Plain => c.text,
                Tone::Dim => c.dim,
                Tone::Bad => c.bad,
            };
            ui.p.passage(p, r, col, c.accent);
            for (boxes, to) in links {
                for b in boxes {
                    // Where it really leads is there to be read before the click.
                    let s = ui.spot(b.offset(r.x, r.y), to, 4.0, Act::Url(to.clone()));
                    s.tip = Some(to.clone());
                }
            }
        }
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
            ui.p.passage(p, rect(r.x + 12.0, r.y + 32.0, r.w - 24.0, p.height), c.text, c.accent);
        }
        Part::Picture(p) => picture(ui, (id, *p), r),
        Part::Wait => ui.out.wait = Some(rect(r.x + 2.0, r.cy() - 3.0, 26.0, 6.0)),
        Part::Copy => {
            let done = copied(None);
            small(ui, r, if done { g::CHECK } else { g::COPY }, if done { tr("Copied") } else { tr("Copy") }, Act::Chat(Do::Copy(n, None, s.text())))
        }
        Part::Again => small(ui, r, g::REFRESH, tr("Try again"), Act::Chat(Do::Again)),
        Part::Edit => small(ui, r, g::EDIT, tr("Change the question"), Act::Chat(Do::Edit)),
    }
}

fn list(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    for row in listed(st) {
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

    fn state() -> State {
        let mut st = crate::ui::tests::state();
        st.assistant.ready = true;
        st.cfg.assistant.model = "m".into();
        st
    }
    fn answer(st: &mut State, text: &str) {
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
