//! The list above the field of the chat: commands, what they take, and files. Also what a command has said.
use crate::slash::{Row, Value};
use crate::state::*;
use crate::ui::*;
use smooth_core::i18n::tr;
use smooth_core::slash::Entry;
use smooth_core::{rect, Rect};

const ROW: f32 = 34.0;
const TITLE: f32 = 28.0;
/// Half a row says that there are more.
const ROWS: f32 = 6.5;
const ROUND: f32 = 10.0;

fn height(r: &Row) -> f32 {
    if matches!(r, Row::Title(_)) {
        TITLE
    } else {
        ROW
    }
}
/// Takes its room from the lower end of `a`. The conversation keeps the rest, so nothing of it is covered.
pub fn above(ui: &mut Ui, a: &mut Rect) {
    let (st, c) = (ui.st, ui.c);
    if let Some(o) = &st.chat.slash.open {
        let total: f32 = o.rows.iter().map(height).sum();
        ui.out.day = Some((a.cut_bottom(total.min(ROWS * ROW).min(a.h * 0.6)), total));
        a.cut_bottom(8.0);
        return;
    }
    let Some(s) = &st.chat.slash.said else { return };
    let button = s.button.clone().map(|(label, act)| (label, act, (ui.p.measure(label, 13.0, 600) + 28.0).min(a.w * 0.5)));
    let w = a.w - 46.0 - button.as_ref().map_or(0.0, |b| b.2 + 8.0);
    let h = ui.p.shared().measure(&s.text, 12.5, 400, Some(w)).1.ceil().min(a.h * 0.4);
    let r = a.cut_bottom((h + 16.0).max(40.0));
    ui.plate(r, 12.0, c.card);
    ui.p.icon(if s.bad { g::INFO } else { g::CHECK }, rect(r.x + 10.0, r.y, 18.0, r.h), 14.0, if s.bad { c.warn } else { c.dim });
    ui.para(&s.text, rect(r.x + 36.0, r.cy() - h / 2.0, w, h), 12.5, c.text);
    if let Some((label, act, w)) = button {
        ui.button(rect(r.right() - w - 5.0, r.cy() - 15.0, w, 30.0), None, label, Kind::Normal, act);
    }
    a.cut_bottom(10.0);
}

pub fn rows(ui: &mut Ui) {
    let st = ui.st;
    let Some(o) = &st.chat.slash.open else { return };
    let (w, mut y) = (ui.p.area().w, 0.0);
    for (n, row) in o.rows.iter().enumerate() {
        let r = rect(0.0, y, w, height(row));
        y += r.h;
        let on = o.chosen == Some(n);
        let q = r.inset(1.0, 1.0);
        if on {
            (ui.out.ring, ui.out.centre) = (Some((q, ROUND)), Some(r));
        }
        match row {
            Row::Title(t) => ui.text(t, rect(r.x + 10.0, r.y + 6.0, r.w - 20.0, r.h - 6.0), 11.5, 600, ui.c.faint),
            Row::Command(e) => command(ui, e, q, on),
            Row::Value(v) => value(ui, v, q, on),
        }
    }
}
fn pick(ui: &mut Ui, key: &str, label: &str, q: Rect, on: bool) {
    ui.spot(q, label, ROUND, Act::Chat(crate::chat::Do::Pick(key.into()))).role = Role::Radio(on);
}
fn command(ui: &mut Ui, e: &Entry, q: Rect, on: bool) {
    let c = ui.c;
    let (mark, open) = (ui.st.barred(e).unwrap_or_default(), ui.st.barred(e).is_none());
    pick(ui, &e.id, [&format!("/{}", e.name), e.about.as_str(), mark].iter().filter(|t| !t.is_empty()).map(|t| t.to_string()).collect::<Vec<_>>().join(smooth_core::i18n::comma()).as_str(), q, on);
    let mut r = q.inset(10.0, 0.0);
    if !mark.is_empty() {
        let w = ui.p.measure(mark, 11.5, 400) + 4.0;
        ui.right(mark, r.cut_right(w), 11.5, 400, c.faint);
        r.cut_right(8.0);
    }
    let name = format!("/{}", e.name);
    let w = (ui.p.measure(&name, 13.0, 600) + 2.0).clamp(96.0, r.w * 0.5);
    ui.text(&name, r.cut_left(w), 13.0, 600, if open { c.text } else { c.faint });
    r.cut_left(10.0);
    ui.text(&e.about, r, 12.5, 400, if open { c.dim } else { c.faint });
}
fn value(ui: &mut Ui, v: &Value, q: Rect, on: bool) {
    let c = ui.c;
    pick(ui, &v.key, &v.name, q, on);
    if let Some(s) = ui.out.spots.last_mut() {
        s.detail = v.detail.clone();
    }
    let mut r = q.inset(8.0, 0.0);
    let i = r.cut_left(22.0).center(18.0, 18.0);
    match &v.icon {
        IconRef::Glyph(g) => ui.p.icon(*g, i, 14.0, c.dim),
        i2 => ui.picture(i2, i),
    }
    r.cut_left(8.0);
    let w = ui.p.measure(&v.name, 13.0, 600) + 2.0;
    ui.text(&v.name, r.cut_left(w.min(r.w * if v.detail.is_empty() { 1.0 } else { 0.6 })), 13.0, 600, c.text);
    r.cut_left(10.0);
    ui.right(&v.detail, r, 11.5, 400, c.faint);
}

pub const KEYLESS: &str = "Commands that begin with / work without a key. Questions, and some of the commands, need one for an AI.";
/// The empty chat of somebody who has not given a key.
pub fn keyless(ui: &mut Ui, a: Rect) {
    let c = ui.c;
    let says = tr(KEYLESS);
    let w = (a.w - 20.0).min(320.0);
    let h = ui.p.shared().measure(says, 12.5, 400, Some(w)).1.ceil();
    let all = h + 86.0;
    // The list of the commands may have taken most of it.
    if a.h < all {
        return;
    }
    let r = a.center(w, all);
    ui.p.icon(g::CHAT, rect(r.x, r.y, r.w, 30.0), 26.0, c.faint);
    ui.para(says, rect(r.x, r.y + 40.0, w, h), 12.5, c.dim);
    let label = tr("Settings");
    let w = (ui.p.measure(label, 13.0, 600) + 44.0).min(r.w);
    ui.button(rect(r.cx() - w / 2.0, r.bottom() - 32.0, w, 32.0), None, label, Kind::Normal, Act::Open(What::Settings(Page::Assistant)));
}

/// What to write, in grey behind the caret. `line`: where the line of the caret is in the field; `x`: how far in the caret is. `back`: the
/// text is read against the direction of the page.
pub fn ghost(ui: &Ui, text: &str, line: Rect, x: f32, back: bool) {
    let Some(h) = ui.st.chat.slash.hint(text) else { return };
    if back {
        ui.right(&h, rect(line.x, line.y, (x - 4.0).max(0.0), line.h), 14.0, 400, ui.c.faint);
    } else {
        ui.text(&h, rect(line.x + x + 4.0, line.y, (line.w - x - 4.0).max(0.0), line.h), 14.0, 400, ui.c.faint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::slash::Open;
    use crate::ui::tests::{screen, state, Easel};
    use smooth_core::slash::{token, Book};

    #[test]
    fn the_list_leaves_room_for_the_conversation() {
        let easel = Easel::new();
        let mut st = state();
        let book = Book { on: [("stop".to_string(), false)].into(), ..Default::default() };
        let rows: Vec<Row> = book.find("").into_iter().map(Row::Command).collect();
        let (all, total) = (rows.len(), rows.len() as f32 * ROW);
        st.chat.slash.open = Some(Open { token: token(&book, "/", 1).unwrap(), rows, chosen: Some(2) });
        let mut left = rect(0.0, 0.0, 388.0, 420.0);
        let out = easel.draw(&st, screen(1080.0), (388.0, 420.0), |ui| above(ui, &mut left));
        let (r, h) = out.day.unwrap();
        assert!(h == total && r.bottom() == 420.0 && left.bottom() < r.y && left.h > 150.0);
        let out = easel.draw(&st, screen(1080.0), (388.0, total), super::rows);
        assert_eq!(out.spots.iter().position(|s| s.role == Role::Radio(true)), Some(2));
        assert_eq!((out.spots.len(), out.ring.is_some(), out.centre.is_some()), (all, true, true));
        assert!(out.spots[1].label.ends_with("Off"), "said and not only grey");
    }
    #[test]
    fn without_a_key_the_way_to_the_settings_is_there() {
        let easel = Easel::new();
        let st = state();
        let size = crate::views::chat::size(&st, screen(1080.0));
        let out = easel.draw(&st, screen(1080.0), size, crate::views::chat::draw);
        assert!(out.spots.iter().any(|s| matches!(s.act, Act::Open(What::Settings(Page::Assistant))) && s.r.y > 60.0));
        assert!(out.spots.iter().any(|s| matches!(s.act, Act::Field(Field::Chat))), "commands can be written");
    }
}
