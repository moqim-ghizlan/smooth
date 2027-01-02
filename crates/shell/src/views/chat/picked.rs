//! The text of messages somebody can select, and has selected. It is asked where things are as they were laid out for the last
//! picture; nothing is laid out for it.
use super::*;
use smooth_core::select::{Pieces, Place, Selection};
use std::cell::Ref;

/// The text of the part at `at` can be selected, as the piece of that number. What nobody notes cannot: a card that waits for a
/// click is there to be read.
pub(super) fn note(b: &mut Build, at: usize, no: usize, kind: Sort, text: String) {
    b.pieces.push((at, Piece::new(no, kind, text)));
}
/// The same for a block whose parts begin at `from`.
pub(super) fn note_block(b: &mut Build, from: usize, no: usize, block: &Block) {
    let (kind, text) = match block {
        Block::Text(t) | Block::Head(_, t) => (Sort::Text, &t.text),
        Block::Item { depth, sign, text } => (Sort::Item { depth: *depth, sign: sign.clone() }, &text.text),
        Block::Quote(t) => (Sort::Quote, &t.text),
        Block::Code { text, .. } => (Sort::Code, text),
        Block::Rule => return,
    };
    if let Some(i) = b.parts[from..].iter().position(|p| matches!(p.1, Part::Text { .. } | Part::Code { .. })) {
        note(b, from + i, no, kind, text.clone());
    }
}

impl Laid {
    /// Every text that can be selected: its message, where it is in the conversation, and how it is laid out.
    fn texts(&self) -> impl Iterator<Item = (usize, &Piece, Rect, &Passage)> {
        let mut y = TOP;
        self.all.iter().enumerate().flat_map(move |(n, m)| {
            let top = y;
            y += m.room();
            m.pieces.iter().filter_map(move |(i, piece)| {
                let (r, part) = m.parts.get(*i)?;
                match part {
                    Part::Text { p, .. } => Some((n, piece, r.offset(0.0, top), p)),
                    Part::Code { p, .. } => Some((n, piece, code_in(r.offset(0.0, top), p), p)),
                    _ => None,
                }
            })
        })
    }
    /// A mirrored page counts from the other side.
    fn turned(&self, x: f32) -> f32 {
        if self.key.3 {
            f32::from_bits(self.key.1) + EDGE - x
        } else {
            x
        }
    }
}

/// How the conversation on the screen was laid out. One in which nothing was said never is.
fn laid(st: &State) -> Option<Ref<'_, Laid>> {
    Ref::filter_map(st.chat.laid.borrow(), |l| (!st.chat.list && l.key.0 == st.chat.all.shown().id).then_some(l)).ok()
}
/// What is selected in the conversation on the screen.
pub fn selected(st: &State) -> Option<&Selection> {
    st.chat.picked.as_ref().filter(|s| !st.chat.list && s.chat == st.chat.all.shown().id)
}
/// Do something with all that can be selected.
pub fn with<R>(st: &State, f: impl FnOnce(&Pieces) -> R) -> R {
    let laid = laid(st);
    let all: Vec<_> = laid.iter().flat_map(|l| &l.all).enumerate().flat_map(|(n, m)| m.pieces.iter().map(move |p| (n, &p.1))).collect();
    f(&all)
}
/// The place nearest to a point of the conversation. `over`: the sign that is there, and not the gap next to it.
pub fn find(st: &State, (x, y): (f32, f32), over: bool) -> Option<Place> {
    let laid = laid(st)?;
    let far = |r: &Rect| (r.y - y).max(y - r.bottom()).max(0.0);
    let (turn, piece, r, p) = laid.texts().min_by(|a, b| far(&a.2).total_cmp(&far(&b.2)))?;
    let (first, last) = (laid.texts().next()?, laid.texts().last()?);
    if y < first.2.y {
        return Some(first.1.start(first.0));
    }
    if y > last.2.bottom() {
        return Some(last.1.end(last.0));
    }
    // The page is mirrored, what is written on it is not.
    let left = if laid.key.3 { laid.turned(r.right()) } else { r.x };
    let at = (x - left, (y - r.y).clamp(0.0, (p.height - 1.0).max(0.0)));
    let unit = if over { p.over(at.0, at.1) } else { p.at(at.0, at.1) };
    Some(Place { turn, piece: piece.no, unit })
}
/// Whether somebody can begin to select there: not on what is there to be clicked or to be read first.
pub fn free(st: &State, (x, y): (f32, f32)) -> bool {
    let Some(laid) = laid(st) else { return false };
    let (x, mut top) = (laid.turned(x), TOP);
    for m in &laid.all {
        if y < top + m.room() {
            let held = |p: &Part| matches!(p, Part::Card(_) | Part::Deed(_) | Part::Answers(..) | Part::Picture(_) | Part::Go | Part::Copy | Part::Again | Part::Edit);
            return !m.parts.iter().any(|(r, p)| held(p) && r.offset(0.0, top).contains(x, y));
        }
        top += m.room();
    }
    false
}
/// Whether there is text that can be selected.
pub fn over(st: &State, at: (f32, f32)) -> bool {
    let Some(laid) = laid(st) else { return false };
    let x = laid.turned(at.0);
    let there = laid.texts().any(|t| t.2.contains(x, at.1));
    there
}

pub(super) fn marked(st: &State, n: usize, m: &Message, part: usize) -> Option<Range<u32>> {
    let s = selected(st)?;
    s.of(n, &m.pieces.iter().find(|p| p.0 == part)?.1)
}
/// The ground below what is selected, as in the field.
pub(super) fn light(ui: &Ui, p: &Passage, r: Rect, marked: Option<Range<u32>>) {
    let Some(marked) = marked.filter(|_| ui.p.sees(r)) else { return };
    for b in ui.p.places(p, r, marked) {
        ui.p.fill(b, 3.0, ui.c.accent.alpha(0.35));
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{answer, proposal, state};
    use super::*;
    use crate::ui::tests::Easel;
    use smooth_core::select::Grain;

    const W: f32 = 380.0;
    /// Where the unit of a piece is on the page.
    fn spot(st: &State, turn: usize, no: usize, unit: u32) -> (f32, f32) {
        let laid = st.chat.laid.borrow();
        let (.., r, p) = laid.texts().find(|t| t.0 == turn && t.1.no == no).unwrap();
        let (x, y, h) = p.caret(unit);
        (if st.rtl { W - r.right() } else { r.x } + x, r.y + y + h / 2.0)
    }
    #[test]
    fn every_place_is_found_again_also_on_a_mirrored_page() {
        for rtl in [false, true] {
            let easel = Easel::new();
            let mut st = state();
            st.rtl = rtl;
            answer(&mut st, "Some words\n\n- an item\n\n```\na line\nand one\n```\n\nשלום עולם 😀 end");
            lay(&st, &easel.gfx.shared, W - EDGE);
            for (turn, no, unit) in [(0, 0, 3), (1, 0, 0), (1, 0, 6), (1, 1, 2), (1, 2, 9), (1, 3, 2)] {
                let (x, y) = spot(&st, turn, no, unit);
                let found = find(&st, (x, y), false).unwrap();
                // Between two directions of writing one place is at two points.
                assert_eq!((found.turn, found.piece), (turn, no));
                if no != 3 {
                    assert_eq!(found.unit, unit, "{turn} {no} {rtl}");
                }
                assert!(free(&st, (x, y)) && over(&st, (x + 1.0, y)));
            }
            assert_eq!(find(&st, (0.0, -50.0), false), Some(Place::default()));
            assert_eq!(find(&st, (0.0, 1e5), false).map(|p| (p.turn, p.piece)), Some((1, 3)));
            assert!(!free(&st, (20.0, 1e5)), "below the last message the panel is taken by the hand");
        }
    }
    #[test]
    fn a_card_can_neither_be_selected_nor_copied() {
        let easel = Easel::new();
        let mut st = proposal("rm -r x");
        let h = lay(&st, &easel.gfx.shared, W - EDGE);
        let all = with(&st, |all| Selection::all(st.chat.all.shown().id, all).unwrap());
        assert_eq!(with(&st, |p| all.copied(p)), "Do it");
        let card = {
            let laid = st.chat.laid.borrow();
            let top = TOP + laid.all[0].room();
            laid.all[1].parts.iter().find(|p| matches!(p.1, Part::Card(_))).unwrap().0.offset(0.0, top)
        };
        for at in [(card.x + 30.0, card.y + 20.0), (card.cx(), card.cy()), (card.right() - 30.0, card.bottom() - 20.0)] {
            assert!(!free(&st, at) && !over(&st, at));
        }
        st.chat.picked = Some(all);
        easel.draw(&st, crate::ui::tests::screen(900.0), (W, h), body);
    }
    #[test]
    fn nothing_is_laid_out_again_for_a_selection() {
        let easel = Easel::new();
        let mut st = state();
        answer(&mut st, "One two\n\nthree");
        lay(&st, &easel.gfx.shared, W - EDGE);
        let stamps = |st: &State| st.chat.laid.borrow().all.iter().map(|m| (m.stamp, m.parts.as_ptr() as usize)).collect::<Vec<_>>();
        let (was, id) = (stamps(&st), st.chat.all.shown().id);
        let mut s = with(&st, |all| Selection::start(id, Place { turn: 1, piece: 0, unit: 5 }, Grain::Word, all));
        with(&st, |all| s.to(Place { turn: 1, piece: 1, unit: 1 }, all));
        st.chat.picked = Some(s);
        lay(&st, &easel.gfx.shared, W - EDGE);
        assert_eq!(stamps(&st), was);
        assert_eq!(with(&st, |all| selected(&st).unwrap().copied(all)), "two\n\nthree");
        st.chat.list = true;
        assert!(selected(&st).is_none());
    }
}
