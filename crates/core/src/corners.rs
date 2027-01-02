//! The corners of the screen that do something once the pointer has rested there. All in real pixels of the desktop.
use crate::config::Edge;

/// Top right is missing on purpose: many throw the mouse there and click, to close a window that is maximised.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Corner {
    TopLeft,
    BottomLeft,
    BottomRight,
}
impl Corner {
    pub const ALL: [Corner; 3] = [Corner::TopLeft, Corner::BottomLeft, Corner::BottomRight];
    /// What lies between the bar and the edge of the screen belongs to the bar.
    pub fn touches(self, bar: Edge) -> bool {
        match self {
            Corner::TopLeft => matches!(bar, Edge::Top | Edge::Left),
            Corner::BottomLeft => matches!(bar, Edge::Bottom | Edge::Left),
            Corner::BottomRight => matches!(bar, Edge::Bottom | Edge::Right),
        }
    }
    /// The last pixel in this corner of a screen.
    fn pixel(self, [left, top, right, bottom]: [i32; 4]) -> (i32, i32) {
        match self {
            Corner::TopLeft => (left, top),
            Corner::BottomLeft => (left, bottom - 1),
            Corner::BottomRight => (right - 1, bottom - 1),
        }
    }
}

const SIZE: i32 = 2;

/// The corners of this screen where the pointer has to stop. Where another screen goes on it would only pass through. Screens
/// are `left, top, right, bottom`, and one that is a pixel away still counts as next to it.
pub fn outer(screen: [i32; 4], all: &[[i32; 4]]) -> Vec<Corner> {
    let goes_on = |c: &Corner| {
        let (x, y) = c.pixel(screen);
        all.iter().filter(|s| **s != screen).any(|[l, t, r, b]| (l - 2..r + 2).contains(&x) && (t - 2..b + 2).contains(&y))
    };
    Corner::ALL.into_iter().filter(|c| !goes_on(c)).collect()
}
/// Where a corner waits for the pointer: `left, top, right, bottom`.
pub fn spot(screen: [i32; 4], c: Corner) -> [i32; 4] {
    let (x, y) = c.pixel(screen);
    let (x, y) = (if x == screen[0] { x } else { x + 1 - SIZE }, if y == screen[1] { y } else { y + 1 - SIZE });
    [x, y, x + SIZE, y + SIZE]
}
pub fn holds([l, t, r, b]: [i32; 4], (x, y): (i32, i32)) -> bool {
    (l..r).contains(&x) && (t..b).contains(&y)
}

/// Sees to it that a corner acts once for each time the pointer comes. The number stands for one corner of one screen.
#[derive(Debug, Default)]
pub struct Watch {
    inside: Option<isize>,
    /// It has done its work, or is not to do any until the pointer has been elsewhere.
    fired: bool,
}
impl Watch {
    /// The pointer is there. Returns whether the wait begins. With a button held down somebody is moving something.
    pub fn enter(&mut self, at: isize, held: bool) -> bool {
        if self.inside == Some(at) {
            return false;
        }
        (self.inside, self.fired) = (Some(at), held);
        !held
    }
    /// It was there already, so this is not the moment it came.
    pub fn rest(&mut self, at: isize) {
        (self.inside, self.fired) = (Some(at), true);
    }
    pub fn leave(&mut self) {
        *self = Self::default();
    }
    pub fn inside(&self) -> Option<isize> {
        self.inside
    }
    /// The wait is over. Returns the corner if it is to act.
    pub fn due(&mut self, held: bool) -> Option<isize> {
        let fired = std::mem::replace(&mut self.fired, true);
        self.inside.filter(|_| !fired && !held)
    }
}

#[cfg(test)]
mod tests {
    use super::Corner::*;
    use super::*;

    const FULL: [i32; 4] = [0, 0, 1920, 1080];

    fn of(n: usize, all: &[[i32; 4]]) -> Vec<Corner> {
        outer(all[n], all)
    }

    #[test]
    fn one_screen_has_all_three() {
        assert_eq!(of(0, &[FULL]), [TopLeft, BottomLeft, BottomRight]);
    }
    #[test]
    fn the_pointer_passes_from_screen_to_screen() {
        let beside = [FULL, [1920, 0, 3840, 1080]];
        assert_eq!(of(0, &beside), [TopLeft, BottomLeft]);
        assert_eq!(of(1, &beside), [BottomRight]);
        let left_of_the_main_one = [FULL, [-1280, 0, 0, 1080]];
        assert_eq!(of(0, &left_of_the_main_one), [BottomRight]);
        assert_eq!(of(1, &left_of_the_main_one), [TopLeft, BottomLeft]);
        let stacked = [FULL, [0, 1080, 1920, 2160]];
        assert_eq!(of(0, &stacked), [TopLeft]);
        assert_eq!(of(1, &stacked), [BottomLeft, BottomRight]);
    }
    #[test]
    fn a_smaller_screen_leaves_a_corner_free() {
        let all = [FULL, [1920, 0, 3200, 720]];
        assert_eq!(of(0, &all), [TopLeft, BottomLeft, BottomRight]);
        assert_eq!(of(1, &all), [BottomRight]);
    }
    #[test]
    fn three_in_an_l() {
        // One above the first, one to the right of it.
        let all = [FULL, [0, -1080, 1920, 0], [1920, 0, 3840, 1080]];
        assert_eq!(of(0, &all), [BottomLeft]);
        assert_eq!(of(1, &all), [TopLeft], "the one on the right begins where its last corner ends");
        assert_eq!(of(2, &all), [BottomRight]);
    }
    #[test]
    fn a_gap_of_one_pixel_is_none() {
        let all = [FULL, [1921, 0, 3841, 1080]];
        assert_eq!(of(0, &all), [TopLeft, BottomLeft]);
        assert_eq!(of(1, &all), [BottomRight]);
        assert_eq!(of(0, &[FULL, [2000, 0, 3920, 1080]]).len(), 3);
    }
    #[test]
    fn a_spot_ends_with_the_last_pixel() {
        assert_eq!(spot(FULL, TopLeft), [0, 0, 2, 2]);
        assert_eq!(spot(FULL, BottomLeft), [0, 1078, 2, 1080]);
        assert_eq!(spot(FULL, BottomRight), [1918, 1078, 1920, 1080]);
        assert_eq!(spot([-1280, -200, 0, 824], BottomRight), [-2, 822, 0, 824]);
        for c in Corner::ALL {
            assert!(holds(spot(FULL, c), c.pixel(FULL)));
        }
        assert!(!holds(spot(FULL, BottomRight), (1917, 1079)));
        assert!(!holds(spot(FULL, BottomRight), (1920, 1079)));
    }
    #[test]
    fn the_bar_keeps_its_corners() {
        let free = |e| Corner::ALL.into_iter().filter(|c| !c.touches(e)).collect::<Vec<_>>();
        assert_eq!(free(Edge::Bottom), [TopLeft]);
        assert_eq!(free(Edge::Top), [BottomLeft, BottomRight]);
        assert_eq!(free(Edge::Left), [BottomRight]);
        assert_eq!(free(Edge::Right), [TopLeft, BottomLeft]);
    }

    #[test]
    fn it_acts_once_for_each_visit() {
        let mut w = Watch::default();
        assert!(w.enter(1, false));
        assert!(!w.enter(1, false), "moving about in it is no new visit");
        assert_eq!(w.due(false), Some(1));
        assert_eq!(w.due(false), None);
        assert!(!w.enter(1, false));
        assert_eq!(w.due(false), None);
        w.leave();
        assert!(w.enter(1, false));
        assert_eq!(w.due(false), Some(1));
    }
    #[test]
    fn passing_through_does_nothing() {
        let mut w = Watch::default();
        w.enter(1, false);
        w.leave();
        assert_eq!(w.due(false), None);
    }
    #[test]
    fn a_button_held_down_means_something_else() {
        let mut w = Watch::default();
        assert!(!w.enter(1, true));
        assert!(!w.enter(1, false), "let go in the corner");
        assert_eq!(w.due(false), None);
        w.leave();
        assert!(w.enter(1, false));
        assert_eq!(w.due(true), None);
        assert_eq!(w.due(false), None);
    }
    #[test]
    fn the_next_corner_counts_although_nobody_said_the_first_was_left() {
        let mut w = Watch::default();
        w.enter(1, false);
        assert!(w.enter(2, false));
        assert_eq!(w.due(false), Some(2));
    }
    #[test]
    fn a_pointer_that_was_there_already_has_not_come() {
        let mut w = Watch::default();
        w.rest(1);
        assert!(!w.enter(1, false));
        assert_eq!(w.due(false), None);
        w.leave();
        assert!(w.enter(1, false));
    }
}
