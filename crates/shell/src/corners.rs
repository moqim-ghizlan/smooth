//! Corners of the screen that do something once the pointer has rested there. In each of them lies a window of a few pixels
//! that nobody sees, so that Windows says when the pointer comes and nothing has to follow it all over the screen.
use crate::acts::At;
use crate::app::{App, Tick};
use crate::input::Grab;
use crate::state::*;
use crate::win;
use smooth_core::config::CornerAct;
use smooth_core::corners::{self, Corner, Watch};
use smooth_platform::util;

/// Something lies over the corner the pointer is in, so nobody says when it goes. Asked only until it has gone.
const GONE: u64 = 500;

struct Spot {
    window: win::Spot,
    monitor: isize,
    screen: [i32; 4],
    corner: Corner,
    /// Not hidden for something that is full screen.
    shown: bool,
}
impl Spot {
    fn holds(&self, at: (i32, i32)) -> bool {
        corners::holds(corners::spot(self.screen, self.corner), at)
    }
}
#[derive(Default)]
pub struct Corners {
    spots: Vec<Spot>,
    watch: Watch,
}
impl Corners {
    /// The screens with such a corner, as `left, top, right, bottom`.
    pub fn screens(&self) -> Vec<(isize, [i32; 4])> {
        let mut all: Vec<_> = self.spots.iter().map(|s| (s.monitor, s.screen)).collect();
        all.dedup();
        all
    }
    fn at(&self, window: isize) -> Option<&Spot> {
        self.spots.iter().find(|s| s.window.id() == window)
    }
}

/// What is going on while the pointer rests in a corner.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Now {
    unseen: bool,
    full: bool,
    dragging: bool,
    menu: bool,
    shot: bool,
}
impl Now {
    fn allows(self) -> bool {
        self == Self::default()
    }
}

fn act(a: CornerAct) -> Act {
    match a {
        CornerAct::Nothing => Act::None,
        CornerAct::Start => Act::Toggle(What::Start),
        CornerAct::TaskView => Act::TaskView,
        CornerAct::Desktop => Act::ShowDesktop,
        CornerAct::Lock => Act::Session(Session::Lock),
    }
}

impl App {
    /// The corners as they are wanted now. Made anew whenever something about them has changed: moving each on its own could
    /// leave one behind.
    pub fn place_corners(&mut self) {
        let chosen: Vec<Corner> = Corner::ALL.into_iter().filter(|c| self.st.cfg.corner(*c) != CornerAct::Nothing).collect();
        let mut wanted = vec![];
        if !chosen.is_empty() && !self.run.trial && !self.asleep {
            let all: Vec<_> = util::monitors().iter().map(|m| (m.id, [m.x, m.y, m.x + m.w, m.y + m.h])).collect();
            let places: Vec<_> = all.iter().map(|m| m.1).collect();
            for (id, screen) in all {
                wanted.extend(corners::outer(screen, &places).into_iter().filter(|c| chosen.contains(c)).map(|c| (id, screen, c)));
            }
        }
        if wanted.iter().copied().eq(self.corners.spots.iter().map(|s| (s.monitor, s.screen, s.corner))) {
            return;
        }
        self.drop_corners();
        for (monitor, screen, corner) in wanted {
            let [l, t, r, b] = corners::spot(screen, corner);
            if let Ok(window) = win::Spot::new(l, t, r - l, b - t) {
                self.corners.spots.push(Spot { window, monitor, screen, corner, shown: false });
            }
        }
        self.look_around();
    }
    pub fn drop_corners(&mut self) {
        self.corners.spots.clear();
        self.left_corner();
    }
    fn left_corner(&mut self) {
        win::left_corner();
        self.corners.watch.leave();
        self.cancel(Tick::Corner);
        self.cancel(Tick::CornerLeft);
    }
    /// A hidden window takes no clicks: the corners belong to what is full screen there.
    pub fn show_corners(&mut self, full: &[isize]) {
        for n in 0..self.corners.spots.len() {
            let s = &mut self.corners.spots[n];
            let on = !self.game && !full.contains(&s.monitor);
            if std::mem::replace(&mut s.shown, on) != on {
                let id = s.window.id();
                win::visible(id, on);
                if !on && self.corners.watch.inside() == Some(id) {
                    self.left_corner();
                }
                if on {
                    self.corner_rests();
                }
            }
        }
    }
    /// Where the pointer is already it has not just come. After the screen was unlocked that would lock it again.
    pub fn corner_rests(&mut self) {
        let at = util::cursor();
        self.cancel(Tick::Corner);
        match self.corners.spots.iter().find(|s| s.shown && s.holds(at)).map(|s| s.window.id()) {
            Some(id) => {
                self.corners.watch.rest(id);
                self.later(Tick::CornerLeft, GONE);
            }
            None => self.left_corner(),
        }
    }
    /// The pointer came into the window of a corner or left it.
    pub fn corner(&mut self, window: isize, came: bool) {
        if self.corners.at(window).is_none() {
            return;
        }
        if came {
            self.cancel(Tick::CornerLeft);
            if self.corners.watch.enter(window, win::buttons_held()) {
                self.later(Tick::Corner, self.st.cfg.corners.delay as u64);
            }
        } else if self.corners.watch.inside() == Some(window) {
            // It may only be covered by what it has opened, or clicked.
            self.corner_rests();
        }
    }
    /// Ask again whether it has gone, while nobody would say so.
    pub fn corner_left(&mut self) {
        let at = util::cursor();
        let still = self.corners.watch.inside().and_then(|w| self.corners.at(w)).is_some_and(|s| s.holds(at));
        if !still {
            self.left_corner();
        } else if self.visible {
            self.later(Tick::CornerLeft, GONE);
        }
    }
    /// The pointer has rested there long enough.
    pub fn corner_due(&mut self) {
        // That it left may have got lost.
        let at = util::cursor();
        let Some((monitor, corner)) = self.corners.watch.inside().and_then(|w| self.corners.at(w)).filter(|s| s.shown && s.holds(at)).map(|s| (s.monitor, s.corner)) else {
            return self.left_corner();
        };
        let due = self.corners.watch.due(win::buttons_held()).is_some();
        let now = Now {
            unseen: !self.visible || self.asleep,
            full: self.game || self.covered.contains(&monitor),
            dragging: !matches!(self.grab, Grab::None) || self.shown.cargo.is_some(),
            menu: self.shown.menu.is_some() || self.in_tray_menu(),
            shot: self.taking.is_some() || self.panel() == Some(&What::Shot),
        };
        if due && now.allows() {
            // On a screen without a bar nothing can open.
            let monitor = if self.screen(monitor).is_some() { monitor } else { self.here() };
            self.act(act(self.st.cfg.corner(corner)), At { monitor, ..self.keyboard() });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_happens_while_something_else_does() {
        let free = Now::default();
        assert!(free.allows());
        for busy in [Now { unseen: true, ..free }, Now { full: true, ..free }, Now { dragging: true, ..free }, Now { menu: true, ..free }, Now { shot: true, ..free }] {
            assert!(!busy.allows(), "{busy:?}");
        }
    }
    #[test]
    fn what_a_corner_does() {
        assert!(matches!(act(CornerAct::Start), Act::Toggle(What::Start)));
        assert!(matches!(act(CornerAct::Lock), Act::Session(Session::Lock)));
        assert!(matches!(act(CornerAct::Nothing), Act::None));
    }
}
