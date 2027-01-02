//! Selecting the text of messages with the mouse. What is selected is decided in `core::select`, and where things are is known from
//! the last picture.
use super::*;
use crate::chat::PANEL;
use smooth_core::select::{pace, quoted, Grain, Selection};

/// How far the pointer moves before it selects: a click on a link is a click also with a hand that is not quite still.
const WORDS_DRAG: f32 = 3.0;
/// At an edge the conversation moves on every so many milliseconds.
const STEP: u64 = 16;

/// What was clicked last in the messages.
#[derive(Default)]
pub struct Taps {
    last: Option<((i32, i32), Instant)>,
    /// How many clicks in a row.
    count: u8,
    /// The last thing somebody did was there, and not in the field.
    pub here: bool,
}

impl App {
    /// The point of the conversation on the screen that somebody points at, if text can be selected from there.
    pub(super) fn words_at(&self, n: usize, slot: Slot, place: Option<Place>, (x, y): (f32, f32)) -> Option<(f32, f32)> {
        let s = self.screens[n].surface(slot).filter(|s| s.what == PANEL && !self.st.chat.list)?;
        // A button is a button. A message as a whole only says what it is, and a link can be both.
        if place.and_then(|p| s.page.spot(p)).is_some_and(|s| !matches!(s.act, Act::None | Act::Url(_))) {
            return None;
        }
        let w = s.page.within((x - s.rect.x, y - s.rect.y)).filter(|w| w.inside)?;
        picked::free(&self.st, w.at).then_some(w.at)
    }
    /// Whether the pointer is over text, that of a field or one that can be selected.
    pub(super) fn over_text(&self, n: usize, slot: Slot, place: Option<Place>, at: (f32, f32)) -> bool {
        match place.and_then(|p| self.screens[n].surface(slot)?.page.spot(p)) {
            Some(s) if s.role == Role::Field => true,
            Some(s) if matches!(s.act, Act::Url(_)) => false,
            _ => self.words_at(n, slot, place, at).is_some_and(|at| picked::over(&self.st, at)),
        }
    }
    fn pick_words(&mut self, s: Option<Selection>) {
        if self.st.chat.picked == s {
            return;
        }
        let was = std::mem::replace(&mut self.st.chat.picked, s);
        let seen = |s: &Option<Selection>| s.is_some_and(|s| picked::with(&self.st, |all| !s.is_empty(all)));
        if seen(&was) || seen(&s) {
            self.dirty |= topic::CHAT;
        }
    }
    /// `true` if that was the beginning of a selection, or asks what can be done with one.
    pub(super) fn press_words(&mut self, n: usize, slot: Slot, place: Option<Place>, button: Button, from: (f32, f32)) -> bool {
        let Some(at) = self.words_at(n, slot, place, from).filter(|_| button != Button::Middle) else { return false };
        let h = self.screens[n].input;
        self.resume_tray_input(h);
        self.set_field(self.home_field());
        if wins::foreground() != h {
            self.keep_open(h);
        }
        // The gap that is nearest, and the sign that is there.
        let (near, over) = (picked::find(&self.st, at, false), picked::find(&self.st, at, true));
        let chat = self.st.chat.all.shown().id;
        let start = |st: &State, at, grain| picked::with(st, |all| Selection::start(chat, at, grain, all));
        let was = picked::selected(&self.st).copied();
        if button == Button::Left {
            let (now, pointer) = (Instant::now(), self.pointer());
            let again = self.words.last.replace((pointer, now)).is_some_and(|(from, when)| clicked_again(from, pointer, when.elapsed(), false));
            self.words.count = if again { self.words.count % 3 + 1 } else { 1 };
            let grain = Grain::after(self.words.count);
            let new = match (was.filter(|_| win::held(VK_SHIFT)), near) {
                (Some(mut s), Some(near)) => {
                    picked::with(&self.st, |all| s.to(near, all));
                    Some(s)
                }
                _ => {
                    let at = if grain == Grain::Sign { near } else { over };
                    at.map(|at| start(&self.st, at, grain))
                }
            };
            self.pick_words(new);
            if let Some(t) = self.st.drafts.get_mut(&Field::Chat).filter(|t| !t.selected().is_empty()) {
                t.place(t.caret, false);
                self.dirty |= topic::EDIT;
            }
            if let Some(p) = place {
                self.feel(n, slot, p, Some(from));
            }
        } else if let Some(sign) = over.filter(|o| picked::over(&self.st, at) && !was.is_some_and(|s| s.has(*o))) {
            let word = start(&self.st, sign, Grain::Word);
            self.pick_words(Some(word));
        }
        self.words.here = true;
        win::capture(Some(h));
        self.grab = Grab::Words { win: h, slot, place, button, from, moved: false };
        true
    }
    pub(super) fn pull_words(&mut self, n: usize, (x, y): (f32, f32)) {
        let Grab::Words { slot, place, button: Button::Left, from, moved, .. } = &mut self.grab else { return };
        let first = !*moved && (x - from.0).hypot(y - from.1) > WORDS_DRAG;
        *moved |= first;
        let (slot, place, moved) = (*slot, *place, *moved);
        if !moved {
            return;
        }
        if first {
            // It is no click any more.
            if let Some(p) = place {
                self.feel(n, slot, p, None);
            }
            self.words.last = None;
        }
        self.stretch_words(n, slot, (x, y));
    }
    /// Select up to there. Near an edge the conversation goes on moving, as long as the button is held.
    fn stretch_words(&mut self, n: usize, slot: Slot, at: (f32, f32)) {
        let Some(w) = self.screens[n].surface(slot).filter(|s| s.what == PANEL).and_then(|s| s.page.within((at.0 - s.rect.x, at.1 - s.rect.y))) else { return };
        let Some(mut s) = picked::selected(&self.st).copied() else { return };
        if let Some(to) = picked::find(&self.st, w.at, s.grain() != Grain::Sign) {
            picked::with(&self.st, |all| s.to(to, all));
            self.pick_words(Some(s));
        }
        if pace(w.y, w.h) == 0.0 {
            self.cancel(Tick::Words);
        } else if !self.waiting(Tick::Words) {
            self.after(Tick::Words, STEP);
        }
    }
    pub fn scroll_words(&mut self) {
        let Grab::Words { win, slot, moved: true, button: Button::Left, .. } = self.grab else { return };
        let Some(n) = self.index(win) else { return };
        let at = self.screens[n].desktop_point(self.last.0, self.last.1);
        let moved = self.screens[n].with(&self.st, self.motion, slot, |cx, s| {
            let (what, at) = (s.what.clone(), (at.0 - s.rect.x, at.1 - s.rect.y));
            let was = s.page.within(at).filter(|_| what == PANEL)?;
            s.page.finger(cx, &what, None, Pull::By(pace(was.y, was.h))).ok()?;
            Some(s.page.within(at)?.at.1 != was.at.1)
        });
        // At the end of it there is nothing to wait for. The next move of the pointer asks again.
        if moved.flatten() == Some(true) {
            self.rests();
            self.stretch_words(n, slot, at);
        }
    }
    /// The button was let go. `clicked`: with this one, and without selecting anything by it.
    pub(super) fn drop_words(&mut self, n: usize, slot: Slot, place: Option<Place>, (x, y): (f32, f32), clicked: Option<Button>) {
        self.cancel(Tick::Words);
        if let Some(p) = place {
            self.feel(n, slot, p, None);
        }
        let some = !self.chosen_words().is_empty();
        if !some {
            self.pick_words(None);
        }
        let monitor = self.screens[n].m.id;
        match clicked {
            Some(Button::Right) if some => self.open_menu(What::Menu(Menu::Words), monitor, x, y),
            Some(Button::Left) if !some && self.screens[n].hit(&self.st, x, y) == Some((slot, place)) => {
                let link = place.and_then(|p| self.screens[n].spot(slot, p)).map(|(s, r)| (s.act.clone(), r));
                if let Some((act @ Act::Url(_), from)) = link {
                    self.act(act, At { monitor, slot, from, x, y });
                }
            }
            _ => {}
        }
    }
    /// Somebody goes on in the field.
    pub fn leave_words(&mut self) {
        self.words.here = false;
        self.pick_words(None);
    }

    /// A key together with Ctrl; `true` if it was about the messages. What is selected in the field comes first.
    pub fn words_key(&mut self, k: VIRTUAL_KEY) -> bool {
        if self.st.chat.list {
            return false;
        }
        let field = self.st.drafts.get(&Field::Chat).filter(|_| self.st.field == Some(Field::Chat));
        match k {
            VK_C | VK_INSERT if field.is_none_or(|t| t.selected().is_empty()) => {
                let text = self.chosen_words();
                if text.is_empty() {
                    return false;
                }
                self.copy(&text);
                true
            }
            VK_A if self.words.here || field.is_none_or(TextBox::is_empty) => {
                let id = self.st.chat.all.shown().id;
                let all = picked::with(&self.st, |all| Selection::all(id, all));
                let some = all.is_some();
                if some {
                    self.pick_words(all);
                }
                some
            }
            _ => false,
        }
    }
    /// What is selected in the messages, the way it is copied.
    pub fn chosen_words(&self) -> String {
        picked::selected(&self.st).map_or(String::new(), |s| picked::with(&self.st, |all| s.copied(all)))
    }
    /// What is selected goes into the field as a quote. Nothing is sent by it.
    pub fn ask_words(&mut self) {
        let text = quoted(&self.chosen_words());
        if text.is_empty() {
            return;
        }
        self.set_field(Some(Field::Chat));
        let t = self.st.drafts.entry(Field::Chat).or_default();
        // A quote begins on a line of its own.
        let (from, _) = t.selection();
        let own = from == 0 || t.text.chars().nth(from - 1) == Some('\n');
        self.write_chat(&if own { text } else { format!("\n{text}") });
        self.leave_words();
    }
}
