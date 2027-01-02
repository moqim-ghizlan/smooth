//! How one view gives way to another under the same chrome, and how a line leaves a list. The compositor does all of the moving.
//! Places are the new ones from the first moment, so no click is lost on the way, and what is interrupted goes on from where it is.
use super::*;
use smooth_core::slides::{folded, Line};

/// How much of its width a view goes to the side on its way.
const ASIDE: f32 = 0.3;
/// How far a line of a list, or a new conversation, comes from.
const NEAR: f32 = 26.0;
/// What lines of the list and the title begin with.
const INDENT: f32 = 8.0;

/// None where nothing is to move. Whoever goes past their place on the way would show what is not there.
fn spring(cx: &Cx) -> Option<Spring> {
    cx.motion.follow().filter(|_| !cx.st.saving()).map(|s| Spring::new(s.omega * 1.2, 1.0))
}
/// Until that is as good as there.
fn lands(s: Spring) -> Duration {
    Duration::from_secs_f32(s.settle(0.005))
}

impl Body {
    /// Pixels towards the side where lines end.
    fn aside(&self, by: f32, k: f32) -> f32 {
        let side = if self.rtl { -1.0 } else { 1.0 };
        (side * by * k).round()
    }
    fn inset(&self) -> Result<InsetClip> {
        self.clip.Clip()?.cast()
    }
    fn line(&self, key: u64) -> Option<Line> {
        self.out.rows.iter().find(|l| l.key == key).copied()
    }
    /// The list is whole again at once.
    pub(super) fn unfold(&mut self) -> Result<()> {
        let Some((_, old)) = self.fold.take() else { return Ok(()) };
        put(&self.inset()?, h!("TopInset"), 0.0)?;
        glide(&self.scroller, 0.0, self.stands(), None)?;
        old.Parent()?.Children()?.Remove(&old)
    }
    /// Where the scroller belongs, in pixels.
    fn stands(&self) -> f32 {
        -(self.scroll * self.k).round()
    }
}

impl Page {
    /// The view that was there goes its way and fades.
    pub(super) fn part_from(&mut self, cx: &Cx, mut old: Body, way: Move) -> Result<()> {
        old.unfold()?;
        let Some(on) = spring(cx) else {
            self.drop_part(&old.clip);
            return Ok(());
        };
        let (k, far) = (cx.scale, old.area.w * ASIDE);
        match way {
            Move::Open => go(&old.scroller, h!("Offset.X"), None, old.aside(far, k), Some(on), Duration::ZERO)?,
            Move::Back => go(&old.scroller, h!("Offset.X"), None, old.aside(-far, k), Some(on), Duration::ZERO)?,
            Move::New => go(&old.scroller, h!("Offset.Y"), None, old.stands() - (NEAR * k).round(), Some(on), Duration::ZERO)?,
            // The line grows over it.
            Move::Choose(_) => {}
        }
        let time = cx.motion.content_in();
        fade(&old.clip, None, 0.0, time, Duration::ZERO)?;
        self.gone.push((self.root.clone(), old.clip.cast()?, Instant::now() + time));
        Ok(())
    }
    /// The new view, painted and in its place, comes into sight. `old`: the one before, if that had anything to scroll.
    pub(super) fn come(&mut self, cx: &Cx, w: &What, b: &mut Body, old: Option<Body>, way: Move) -> Result<()> {
        let from = match way {
            Move::Choose(id) => old.as_ref().and_then(|o| Some((o.line(id)?, o.scroll))),
            _ => None,
        };
        if let Some(old) = old {
            self.part_from(cx, old, way)?;
        }
        let Some(on) = spring(cx) else { return Ok(()) };
        let (k, time) = (cx.scale, cx.motion.content_in());
        match way {
            Move::Open if !b.out.rows.is_empty() => return self.cascade(cx, w, b, on),
            Move::Open => {}
            Move::New => go(&b.scroller, h!("Offset.Y"), Some(b.stands() + (NEAR * k).round()), b.stands(), Some(on), Duration::ZERO)?,
            Move::Back => go(&b.scroller, h!("Offset.X"), Some(b.aside(b.area.w * ASIDE, k)), 0.0, Some(on), Duration::ZERO)?,
            Move::Choose(_) => {
                if let Some((l, scroll)) = from {
                    self.grow(cx, b, rect(0.0, l.y - scroll, b.area.w, l.h), on)?;
                }
            }
        }
        fade(&b.clip, Some(0.0), 1.0, time, Duration::ZERO)
    }
    /// It opens from the line it was.
    fn grow(&mut self, cx: &Cx, b: &Body, line: Rect, on: Spring) -> Result<()> {
        let (k, high) = (cx.scale, b.area.h);
        let (top, end) = (line.y.clamp(0.0, high), line.bottom().clamp(0.0, high));
        let clip = b.inset()?;
        go(&clip, h!("TopInset"), Some(top * k), 0.0, Some(on), Duration::ZERO)?;
        go(&clip, h!("BottomInset"), Some((high - end) * k), 0.0, Some(on), Duration::ZERO)?;
        // Its ground grows along, and is gone when the conversation has all of the place.
        let (a, time) = (px(b.area, k), lands(on));
        let ground = Frame::new(cx.gfx, (a.w, a.h), 0.0, cx.st.pal.card)?;
        ground.visual.SetOffset(Vector3 { X: a.x, Y: a.y, Z: 0.0 })?;
        self.root.Children()?.InsertBelow(&ground.visual, &b.clip)?;
        ground.go(px(rect(0.0, top, b.area.w, end - top), k), 12.0 * k, None, Duration::ZERO)?;
        ground.go(rect(0.0, 0.0, a.w, a.h), 12.0 * k, Some(on), Duration::ZERO)?;
        fade(&ground.visual, Some(1.0), 0.0, time, Duration::ZERO)?;
        self.gone.push((self.root.clone(), ground.visual.cast()?, Instant::now() + time));
        Ok(())
    }
    /// The title comes out of its line in the list, which is still there.
    pub(super) fn raise_title(&self, cx: &Cx, id: u64) -> Result<()> {
        let (Some(on), Some(b)) = (spring(cx), &self.body) else { return Ok(()) };
        let Some((l, title)) = b.line(id).zip(self.sprites.get(&views::chat::title_of(id))) else { return Ok(()) };
        let Some((holder, _)) = &title.pic else { return Ok(()) };
        let (r, k) = (title.sprite.r, cx.scale);
        let y = b.area.y + (l.y - b.scroll + l.h / 2.0).clamp(0.0, b.area.h) - r.h / 2.0;
        let x = if b.rtl { b.area.right() - INDENT - r.w } else { b.area.x + INDENT };
        let (from, to) = (px(rect(x, y, r.w, r.h), k), px(r, k));
        go(holder, h!("Offset.X"), Some(from.x), to.x, Some(on), Duration::ZERO)?;
        go(holder, h!("Offset.Y"), Some(from.y), to.y, Some(on), Duration::ZERO)
    }
    /// The lines of a list come one after another, each on a layer until it is there. Then the strips are seen instead.
    fn cascade(&mut self, cx: &Cx, w: &What, b: &Body, on: Spring) -> Result<()> {
        let (k, time, now) = (cx.scale, cx.motion.content_in(), Instant::now());
        let (kids, mut last, mut layers) = (b.scroller.Children()?, Duration::ZERO, vec![]);
        let seen = b.out.rows.iter().filter(|l| l.y + l.h > b.scroll && l.y < b.scroll + b.area.h);
        for (i, row) in seen.enumerate() {
            // On whole pixels, or the letters would jump when the strips come.
            let top = (row.y * k).floor() / k;
            let l = cx.gfx.layer()?;
            l.paint(b.area.w, row.y + row.h - top, k, |p| p.inner(rect(0.0, -top, b.area.w, b.total), |p| views::body(&mut Ui::new(p, cx.st, cx.ctx), w)))?;
            let y = (top * k).round();
            glide(&l.visual, 0.0, y, None)?;
            if b.limit() > 0.0 {
                soft_edges(cx.gfx, &l, &b.scroller.cast()?, y, b.area.h * k, b.total * k, 26.0 * k)?;
            }
            kids.InsertAtTop(&l.visual)?;
            last = cx.motion.wave(i as f32 * 56.0);
            go(&l.visual, h!("Offset.X"), Some(b.aside(-NEAR, k)), 0.0, Some(on), last)?;
            fade(&l.visual, Some(0.0), 1.0, time, last)?;
            layers.push(l);
        }
        let (there, swap) = (last + lands(on), cx.motion.content_out() / 2);
        for l in b.strips.values() {
            fade(&l.visual, Some(0.0), 1.0, swap, there)?;
        }
        for l in layers {
            self.gone.push((b.scroller.clone(), l.visual.cast()?, now + there + swap));
        }
        Ok(())
    }
    /// The same list, and `old` is how it was. If a line has gone, what is below closes the gap: the old list shows what is above,
    /// the new one the rest, and both edges move as one.
    pub(super) fn fold(&mut self, cx: &Cx, b: &mut Body, old: Body) -> Result<()> {
        let (Some(on), Some((at, gone))) = (spring(cx), folded(&old.out.rows, &b.out.rows)) else {
            self.drop_part(&old.clip);
            return Ok(());
        };
        let (k, high) = (cx.scale, b.area.h);
        let (from, to) = (at + gone - old.scroll, at - b.scroll);
        let above = |y: f32| (high - y.clamp(0.0, high)) * k;
        go(&old.inset()?, h!("BottomInset"), Some(above(from)), above(to), Some(on), Duration::ZERO)?;
        go(&old.scroller, h!("Offset.Y"), None, b.stands(), Some(on), Duration::ZERO)?;
        go(&b.inset()?, h!("TopInset"), Some(from.max(0.0) * k), to.max(0.0) * k, Some(on), Duration::ZERO)?;
        go(&b.scroller, h!("Offset.Y"), Some(b.stands() + ((from - to) * k).round()), b.stands(), Some(on), Duration::ZERO)?;
        b.fold = Some((Instant::now() + lands(on), old.clip.clone()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::PANEL;
    use crate::ui::tests::{screen, state, Easel};
    use smooth_core::ai::{Event, Why};

    const ALL: Rect = Rect { x: 0.0, y: 0.0, w: 420.0, h: 560.0 };
    fn talks() -> State {
        let mut st = state();
        (st.assistant.ready, st.cfg.look.saving) = (true, smooth_core::config::Saving::Never);
        for n in 1..=4 {
            let all = &mut st.chat.all;
            all.begin(n);
            all.say(&format!("Question {n}"), 0, n);
            all.answer(n as u64, n);
            all.hear(n as u64, &Event::Text("Yes".into()), n, true);
            all.hear(n as u64, &Event::End(Why::Done), n, true);
        }
        st
    }
    /// Goes through the views, and says what was on its way after each step.
    fn walk(st: &mut State, motion: Motion) -> Vec<(Option<Move>, bool)> {
        let easel = Easel::new();
        let lens = Lens::new(&easel.gfx).unwrap();
        let glass = Glass::new(&easel.gfx, (1920.0, 1080.0)).unwrap();
        let mut page: Option<Page> = None;
        let mut seen = vec![];
        let mut paint = |st: &State, swap: bool| {
            let cx = Cx { gfx: &easel.gfx, st, motion, ctx: screen(1080.0), scale: 1.25, lens: &lens };
            let page = page.get_or_insert_with(|| Page::new(&cx, &glass).unwrap());
            page.paint(&cx, &glass, &PANEL, ALL, swap).unwrap();
            let b = page.body.as_ref().unwrap();
            let folds = b.fold.is_some();
            assert!(!st.chat.list || b.out.rows.len() > 1);
            seen.push((page.way, folds || !page.gone.is_empty()));
            // Whatever it was, it ends by itself and nothing is looked at afterwards.
            assert_eq!(page.tick(Instant::now() + Duration::from_secs(5)), None);
            assert!(page.gone.is_empty() && page.body.as_ref().unwrap().fold.is_none());
            folds
        };
        paint(st, false);
        st.chat.list = true;
        paint(st, true);
        let id = st.chat.all.index.chats.iter().map(|h| h.id).min().unwrap();
        st.chat.all.forget(id, 9);
        let folds = paint(st, false);
        assert_eq!(folds, !motion.reduced && !st.saving());
        let id = st.chat.all.index.chats.iter().map(|h| h.id).min().unwrap();
        assert!(st.chat.all.show(id, |_| None));
        (st.chat.list, st.chat.chosen) = (false, Some(id));
        paint(st, true);
        (st.chat.list, st.chat.chosen) = (true, None);
        paint(st, true);
        st.chat.list = false;
        paint(st, true);
        st.chat.all.begin(20);
        paint(st, true);
        seen
    }
    #[test]
    fn every_view_goes_its_way_and_nothing_is_left_of_it() {
        let seen = walk(&mut talks(), Motion::default());
        let ways: Vec<_> = seen.iter().map(|s| s.0).collect();
        assert!(matches!(ways[..], [None, Some(Move::Open), None, Some(Move::Choose(_)), Some(Move::Open), Some(Move::Back), Some(Move::New)]), "{ways:?}");
        assert!(!seen[0].1 && seen[1..].iter().all(|s| s.1), "{seen:?}");
    }
    #[test]
    fn nothing_moves_where_it_is_not_wanted() {
        for (reduced, saves) in [(true, false), (false, true)] {
            let mut st = talks();
            if saves {
                st.cfg.look.saving = smooth_core::config::Saving::Always;
            }
            let seen = walk(&mut st, Motion { reduced, ..Default::default() });
            // A name that has gone is taken away with the next look.
            assert!(seen[0].0.is_none() && seen[2] == (None, false), "{seen:?}");
        }
    }
}
