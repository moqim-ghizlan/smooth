//! Where the windows were, under a name, to put them back there later. Of a window only its app and its place are kept: a title
//! may say more than anybody wants in a file.
use crate::{rect, Rect};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    pub name: String,
    pub windows: Vec<Place>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// As on the bar.
    pub app: String,
    /// The one of the settings for each screen: it survives a restart.
    pub screen: String,
    /// Left, top, width and height, as parts of the room windows have on that screen. So half a screen stays half of any other.
    pub at: [f32; 4],
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub maximized: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub minimized: bool,
}

/// From pixels to parts of the room there is.
pub fn share(window: Rect, room: Rect) -> [f32; 4] {
    let (w, h) = (room.w.max(1.0), room.h.max(1.0));
    [(window.x - room.x) / w, (window.y - room.y) / h, window.w / w, window.h / h]
}
/// And back, in whole pixels. Whatever the file says, there is enough of the window to see it and to take hold of its title.
pub fn place(at: [f32; 4], room: Rect) -> Rect {
    const LEAST: (f32, f32) = (120.0, 60.0);
    const TITLE: f32 = 40.0;
    let at = if at.iter().all(|v| v.is_finite()) { at } else { [0.25, 0.25, 0.5, 0.5] };
    let [x, y, w, h] = at.map(|v| v.clamp(-2.0, 2.0));
    // Both edges are rounded, not the size, so that two halves still meet.
    let (left, right) = ((x * room.w).round(), ((x + w.clamp(0.0, 1.0)) * room.w).round());
    let (top, bottom) = ((y * room.h).round(), ((y + h.clamp(0.0, 1.0)) * room.h).round());
    let (w, h) = ((right - left).max(LEAST.0), (bottom - top).max(LEAST.1));
    let x = left.clamp(LEAST.0.min(w) - w, (room.w - LEAST.0).max(0.0));
    let y = top.clamp(0.0, (room.h - TITLE).max(0.0));
    rect(room.x + x, room.y + y, w, h)
}
/// Is a window where it is meant to be, or only so many pixels away?
pub fn near(a: Rect, b: Rect, by: f32) -> bool {
    [a.x - b.x, a.y - b.y, a.right() - b.right(), a.bottom() - b.bottom()].iter().all(|d| d.abs() <= by)
}

/// Which window goes to which place: of the same app always the one that is closest, so that nothing moves without need. The
/// places come by their number; those without a window are missing.
pub fn pair(wanted: &[(&str, Rect)], open: &[(isize, &str, Rect)]) -> Vec<(usize, isize)> {
    let far = |a: Rect, b: Rect| (a.x - b.x).abs() + (a.y - b.y).abs() + (a.right() - b.right()).abs() + (a.bottom() - b.bottom()).abs();
    let mut all: Vec<_> = wanted.iter().enumerate().flat_map(|(n, w)| open.iter().filter(move |o| o.1 == w.0).map(move |o| (far(w.1, o.2), n, o.0))).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(usize, isize)> = vec![];
    for (_, n, h) in all {
        if !out.iter().any(|(m, g)| *m == n || *g == h) {
            out.push((n, h));
        }
    }
    out.sort();
    out
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Vec<serde_json::Value>", into = "Vec<Workspace>")]
pub struct Workspaces(Vec<Workspace>);
impl From<Vec<serde_json::Value>> for Workspaces {
    /// One that cannot be read does not take the others along.
    fn from(all: Vec<serde_json::Value>) -> Self {
        let mut out = Workspaces::default();
        for w in all.into_iter().filter_map(|v| serde_json::from_value::<Workspace>(v).ok()) {
            if out.get(&w.name).is_none() {
                let _ = out.keep(w);
            }
        }
        out
    }
}
impl From<Workspaces> for Vec<Workspace> {
    fn from(w: Workspaces) -> Self {
        w.0
    }
}
impl Workspaces {
    const MOST: usize = 10;
    const WINDOWS: usize = 50;
    const NAME: usize = 40;

    /// The name as it will be kept.
    pub fn named(name: &str) -> String {
        name.trim().chars().take(Self::NAME).collect::<String>().trim_end().into()
    }
    pub fn iter(&self) -> impl Iterator<Item = &Workspace> {
        self.0.iter()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn get(&self, name: &str) -> Option<&Workspace> {
        self.0.iter().find(|w| w.name == name)
    }
    /// In the place of one with the same name. `false` if there is nothing to keep, or no room.
    #[must_use]
    pub fn keep(&mut self, mut w: Workspace) -> bool {
        w.name = Self::named(&w.name);
        w.windows.truncate(Self::WINDOWS);
        if w.name.is_empty() || w.windows.is_empty() {
            return false;
        }
        match self.0.iter().position(|x| x.name == w.name) {
            Some(n) => self.0[n] = w,
            None if self.0.len() < Self::MOST => self.0.push(w),
            None => return false,
        }
        true
    }
    /// `false` if another one has that name.
    #[must_use]
    pub fn rename(&mut self, from: &str, to: &str) -> bool {
        let to = Self::named(to);
        if to.is_empty() || to != from && self.get(&to).is_some() {
            return false;
        }
        self.0.iter_mut().filter(|w| w.name == from).for_each(|w| w.name = to.clone());
        true
    }
    pub fn remove(&mut self, name: &str) {
        self.0.retain(|w| w.name != name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Rect = Rect { x: 0.0, y: 0.0, w: 1920.0, h: 1040.0 };

    #[test]
    fn half_a_screen_stays_half_of_any_other() {
        let half = share(rect(0.0, 0.0, 960.0, 1040.0), WORK);
        assert_eq!(half, [0.0, 0.0, 0.5, 1.0]);
        assert_eq!(place(half, rect(0.0, 0.0, 2560.0, 1400.0)), rect(0.0, 0.0, 1280.0, 1400.0));
        // A bar at the top, one at the left, none.
        assert_eq!(place(half, rect(0.0, 40.0, 1920.0, 1040.0)), rect(0.0, 40.0, 960.0, 1040.0));
        assert_eq!(place(half, rect(60.0, 0.0, 1860.0, 1080.0)), rect(60.0, 0.0, 930.0, 1080.0));
        assert_eq!(place(half, rect(0.0, 0.0, 1920.0, 1080.0)), rect(0.0, 0.0, 960.0, 1080.0));
        // On a screen to the left of the main one.
        let left = rect(-1280.0, -200.0, 1280.0, 984.0);
        assert_eq!(place(half, left), rect(-1280.0, -200.0, 640.0, 984.0));
        assert_eq!(share(rect(-640.0, -200.0, 640.0, 984.0), left), [0.5, 0.0, 0.5, 1.0]);
    }
    #[test]
    fn two_halves_meet_on_any_screen() {
        for w in [1365.0, 1367.0, 1920.0, 2561.0] {
            let room = rect(7.0, 0.0, w, 901.0);
            let (a, b) = (place([0.0, 0.0, 0.5, 1.0], room), place([0.5, 0.0, 0.5, 1.0], room));
            assert_eq!(a.right(), b.x);
            assert_eq!(b.right(), room.right());
        }
    }
    #[test]
    fn nothing_drifts_however_often_it_is_kept_and_put_back() {
        for room in [WORK, rect(0.0, 50.0, 2400.0, 1300.0), rect(-3840.0, 13.0, 3840.0, 2087.0), rect(1921.0, 7.0, 1707.0, 919.0)] {
            for (x, y, w, h) in [(13.0, 27.0, 801.0, 603.0), (333.0, 111.0, 1001.0, 777.0), (-50.0, 0.0, 640.0, 479.0)] {
                let first = rect(room.x + x, room.y + y, w, h);
                let mut now = first;
                for _ in 0..10 {
                    now = place(share(now, room), room);
                }
                assert_eq!(now, first);
            }
        }
    }
    #[test]
    fn it_fits_on_a_smaller_screen() {
        let small = rect(0.0, 0.0, 1280.0, 680.0);
        let r = place(share(rect(200.0, 100.0, 1700.0, 900.0), WORK), small);
        assert!(r.x >= 0.0 && r.right() <= 1280.0 && r.bottom() <= 680.0, "{r:?}");
    }
    #[test]
    fn nonsense_still_leaves_a_window_to_take_hold_of() {
        for at in [[-5.0, -5.0, 1.0, 1.0], [1000.0, 1000.0, 1.0, 1.0], [f32::NAN, 0.0, 1.0, 1.0], [0.0, 0.0, f32::INFINITY, 1.0], [0.5, 0.5, -3.0, 0.0], [0.0, 0.0, 1e30, 1e30]] {
            for room in [WORK, rect(-1280.0, -200.0, 1280.0, 984.0), rect(0.0, 0.0, 80.0, 20.0)] {
                let r = place(at, room);
                assert!(r.w >= 120.0 && r.h >= 60.0 && r.w <= room.w.max(120.0) && r.h <= room.h.max(60.0), "{at:?} {r:?}");
                assert!(r.y >= room.y && r.y < room.bottom() && r.right() > room.x && r.x < room.right(), "{at:?} {r:?}");
            }
        }
    }

    fn at(x: f32) -> Rect {
        rect(x, 0.0, 400.0, 400.0)
    }
    #[test]
    fn windows_that_are_right_already_do_not_change_places() {
        let wanted = [("notes", at(0.0)), ("notes", at(500.0))];
        assert_eq!(pair(&wanted, &[(7, "notes", at(500.0)), (8, "notes", at(0.0))]), [(0, 8), (1, 7)]);
    }
    #[test]
    fn a_window_has_one_place_and_a_place_one_window() {
        let wanted = [("notes", at(0.0)), ("notes", at(500.0)), ("notes", at(900.0))];
        assert_eq!(pair(&wanted, &[(7, "notes", at(10.0)), (8, "notes", at(890.0))]), [(0, 7), (2, 8)]);
        assert_eq!(pair(&wanted[1..2], &[(7, "notes", at(10.0)), (8, "notes", at(600.0)), (9, "web", at(500.0))]), [(0, 8)]);
        assert_eq!(pair(&wanted, &[]), []);
        assert_eq!(pair(&[], &[(7, "notes", at(10.0))]), []);
    }
    #[test]
    fn near_enough() {
        assert!(near(at(10.0), at(12.0), 2.0) && !near(at(10.0), at(13.0), 2.0));
        assert!(!near(rect(0.0, 0.0, 400.0, 400.0), rect(0.0, 0.0, 400.0, 410.0), 2.0));
    }

    fn one(name: &str) -> Workspace {
        Workspace { name: name.into(), windows: vec![Place { app: "notes".into(), screen: "a".into(), at: [0.0, 0.0, 0.5, 1.0], maximized: false, minimized: false }] }
    }
    #[test]
    fn a_name_is_there_once() {
        let mut all = Workspaces::default();
        assert!(all.keep(one("  Work ")) && all.keep(one("Home")));
        let mut other = one("Work");
        other.windows[0].maximized = true;
        assert!(all.keep(other.clone()));
        assert_eq!(all.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), ["Work", "Home"]);
        assert_eq!(all.get("Work"), Some(&other));
        assert!(!all.rename("Home", "Work") && !all.rename("Home", "  ") && all.rename("Home", "Home"));
        assert!(all.rename("Home", "Play") && all.get("Home").is_none() && all.get("Play").is_some());
        all.remove("Play");
        assert_eq!(all.iter().count(), 1);
        assert!(!all.keep(one(" ")) && !all.keep(Workspace { name: "Empty".into(), windows: vec![] }));
        for n in 1..10 {
            assert!(all.keep(one(&n.to_string())));
        }
        assert!(!all.keep(one("One too many")) && all.keep(one("3")), "one that is there can still be replaced");
    }
    #[test]
    fn a_damaged_file_loses_only_what_is_damaged() {
        let text = r#"[{"name":"A","windows":[{"app":"notes","screen":"a","at":[0,0,0.5,1],"new":1}],"later":true},5,{"name":"B"},
            {"name":"A","windows":[{"app":"other","screen":"a","at":[0,0,1,1]}]},{"name":"C","windows":[{"app":"web","screen":"b","at":[0,0,1,1],"minimized":true}]}]"#;
        let all: Workspaces = serde_json::from_str(text).unwrap();
        assert_eq!(all.iter().map(|w| (w.name.as_str(), w.windows[0].app.as_str())).collect::<Vec<_>>(), [("A", "notes"), ("C", "web")]);
        assert_eq!(serde_json::from_str::<Workspaces>(&serde_json::to_string(&all).unwrap()).unwrap(), all);
        assert!(serde_json::from_str::<Workspaces>("[]").unwrap().is_empty());
    }
}
