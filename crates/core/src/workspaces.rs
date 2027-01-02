//! Under a name: where the windows were, to put them back there later, and what to start, or only one of the two. Of a window only its
//! app and its place are kept: a title may say more than anybody wants in a file.
use crate::search;
use crate::steps::Step;
use crate::{rect, Rect};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Workspace {
    /// Stays the same when the name changes. 0 until it is kept.
    #[serde(default)]
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub windows: Vec<Place>,
    /// Where the steps work that do not say anything else.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub folder: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
    /// The sum of what somebody has said yes to, see `starts`. A file that was changed by others has another one.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub accepted: String,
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

/// What people say in front of a name. Without it they would have to know that the name alone is enough.
const WORDS: [&str; 24] = [
    "launch",
    "start",
    "open",
    "run",
    "the",
    "my",
    "workspace",
    "lance",
    "lancer",
    "lance-moi",
    "moi",
    "ouvre",
    "ouvre-moi",
    "ouvrir",
    "demarre",
    "demarrer",
    "le",
    "la",
    "mon",
    "ma",
    "espace",
    "de",
    "travail",
    "please",
];
/// How well what was typed fits the name of a workspace, also with a word such as "start" in front of it.
pub fn found(typed: &str, name: &str) -> Option<i32> {
    let words: Vec<&str> = typed.split_whitespace().collect();
    let skip = words.iter().take_while(|w| WORDS.contains(&search::plain(w).as_str())).count();
    let rest = Some(words[skip..].join(" ")).filter(|r| skip > 0 && !r.is_empty());
    // What is left is short now and then, and would be in many names with a slip.
    search::score(typed, name).max(rest.and_then(|r| search::score_exact(&r, name)))
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Vec<serde_json::Value>", into = "Vec<Workspace>")]
pub struct Workspaces {
    all: Vec<Workspace>,
    /// The highest number there was, so that nobody means another one with that of one that is gone.
    last: u64,
}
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
        w.all
    }
}
impl Workspaces {
    const MOST: usize = 50;
    const WINDOWS: usize = 50;
    pub const STEPS: usize = 30;
    const NAME: usize = 40;

    /// The name as it will be kept.
    pub fn named(name: &str) -> String {
        name.trim().chars().take(Self::NAME).collect::<String>().trim_end().into()
    }
    pub fn iter(&self) -> impl Iterator<Item = &Workspace> {
        self.all.iter()
    }
    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }
    /// There is no room for another one.
    pub fn full(&self) -> bool {
        self.all.len() >= Self::MOST
    }
    pub fn get(&self, name: &str) -> Option<&Workspace> {
        self.all.iter().find(|w| w.name == name)
    }
    pub fn by_id(&self, id: u64) -> Option<&Workspace> {
        self.all.iter().find(|w| w.id == id)
    }
    /// In the place of the one with the same name, and with its number. `false` if there is nothing to keep, no room, or too much
    /// in it: one step less would be something else than what was meant.
    #[must_use]
    pub fn keep(&mut self, mut w: Workspace) -> bool {
        w.name = Self::named(&w.name);
        w.windows.truncate(Self::WINDOWS);
        if w.name.is_empty() || w.windows.is_empty() && w.steps.is_empty() || w.steps.len() > Self::STEPS {
            return false;
        }
        number(&mut w.steps);
        let at = self.all.iter().position(|x| x.name == w.name);
        if at.is_none() && self.all.len() >= Self::MOST {
            return false;
        }
        w.id = match at {
            Some(n) => self.all[n].id,
            // The number it says it has, if nobody else has or had it.
            None if w.id > self.last && w.id < u64::from(u32::MAX) => w.id,
            None => self.last + 1,
        };
        self.last = self.last.max(w.id);
        match at {
            Some(n) => self.all[n] = w,
            None => self.all.push(w),
        }
        true
    }
    /// Put another one in the place of the one with its number, also under another name. `false` if that is gone, if somebody else has
    /// the name, or as in `keep`.
    #[must_use]
    pub fn change(&mut self, w: Workspace) -> bool {
        let Some(was) = self.by_id(w.id).cloned() else { return false };
        let name = Self::named(&w.name);
        let done = self.rename(&was.name, &name) && self.keep(w);
        if !done && self.get(&was.name).is_none() {
            let _ = self.rename(&name, &was.name);
        }
        done
    }
    /// That name, or the next one like it that nobody has.
    pub fn free(&self, name: &str) -> String {
        let name = Self::named(name);
        if self.get(&name).is_none() {
            return name;
        }
        // The number behind it has to fit in as well.
        let short: String = name.chars().take(Self::NAME - 4).collect();
        (2..).map(|n| format!("{} {n}", short.trim_end())).find(|n| self.get(n).is_none()).unwrap_or(name)
    }
    /// Another one like that, under the next name that is free. `None` if there is no room.
    pub fn copy(&mut self, id: u64) -> Option<String> {
        let was = self.by_id(id)?.clone();
        let name = self.free(&was.name);
        self.keep(Workspace { id: 0, name: name.clone(), ..was }).then_some(name)
    }
    /// `false` if another one has that name.
    #[must_use]
    pub fn rename(&mut self, from: &str, to: &str) -> bool {
        let to = Self::named(to);
        if to.is_empty() || to != from && self.get(&to).is_some() {
            return false;
        }
        self.all.iter_mut().filter(|w| w.name == from).for_each(|w| w.name = to.clone());
        true
    }
    /// Bring back one that was deleted, with its number: nobody else has got it since. `false` if its name is taken, or there is no room.
    #[must_use]
    pub fn restore(&mut self, w: Workspace) -> bool {
        if w.id == 0 || w.id > self.last || self.full() || self.by_id(w.id).is_some() || self.get(&w.name).is_some() {
            return false;
        }
        self.all.push(w);
        true
    }
    pub fn remove(&mut self, name: &str) {
        self.all.retain(|w| w.name != name);
    }
}
/// Gives a number to each step that has none, or that of another one.
pub(crate) fn number(steps: &mut [Step]) {
    let mut last = steps.iter().map(|s| s.id).filter(|id| *id < u32::MAX / 2).max().unwrap_or(0);
    for n in 0..steps.len() {
        if steps[n].id == 0 || steps[n].id >= u32::MAX / 2 || steps[..n].iter().any(|s| s.id == steps[n].id) {
            last += 1;
            steps[n].id = last;
        }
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
        Workspace { name: name.into(), windows: vec![Place { app: "notes".into(), screen: "a".into(), at: [0.0, 0.0, 0.5, 1.0], maximized: false, minimized: false }], ..Default::default() }
    }
    fn starting(name: &str) -> Workspace {
        let steps = vec![Step::new(crate::steps::What::Pause { secs: 1 }), Step::new(crate::steps::What::Port { port: 1, within: 1 })];
        Workspace { name: name.into(), steps, ..Default::default() }
    }
    #[test]
    fn a_name_is_there_once() {
        let mut all = Workspaces::default();
        assert!(all.keep(one("  Work ")) && all.keep(one("Home")));
        let mut other = one("Work");
        other.windows[0].maximized = true;
        assert!(all.keep(other.clone()));
        assert_eq!(all.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), ["Work", "Home"]);
        other.id = 1;
        assert_eq!(all.get("Work"), Some(&other), "the number stays");
        assert!(!all.rename("Home", "Work") && !all.rename("Home", "  ") && all.rename("Home", "Home"));
        assert!(all.rename("Home", "Play") && all.get("Home").is_none() && all.get("Play").is_some());
        all.remove("Play");
        assert_eq!(all.iter().count(), 1);
        assert!(!all.keep(one(" ")) && !all.keep(Workspace { name: "Empty".into(), ..Default::default() }));
        for n in 1..50 {
            assert!(all.keep(one(&n.to_string())));
        }
        assert!(!all.keep(one("One too many")) && all.keep(one("3")), "one that is there can still be replaced");
    }
    #[test]
    fn a_number_means_the_same_one_for_good() {
        let mut all = Workspaces::default();
        assert!(all.keep(one("A")) && all.keep(starting("B")) && all.rename("B", "C"));
        assert_eq!(all.by_id(2).unwrap().name, "C");
        all.remove("C");
        assert!(all.keep(one("D")) && all.by_id(2).is_none() && all.by_id(3).unwrap().name == "D");
        // A file nobody has numbered yet, or where somebody copied a part by hand.
        let text = r#"[{"name":"A","windows":[{"app":"n","screen":"a","at":[0,0,1,1]}]},{"id":7,"name":"B","steps":[{"do":"pause","secs":1}]},{"id":7,"name":"C","steps":[{"do":"pause","secs":1}]}]"#;
        let all: Workspaces = serde_json::from_str(text).unwrap();
        assert_eq!(all.iter().map(|w| w.id).collect::<Vec<_>>(), [1, 7, 8]);
        assert_eq!(serde_json::from_str::<Workspaces>(&serde_json::to_string(&all).unwrap()).unwrap(), all);
    }
    #[test]
    fn a_deleted_one_comes_back_as_the_one_it_was() {
        let mut all = Workspaces::default();
        assert!(all.keep(one("A")) && all.keep(one("B")));
        let b = all.get("B").unwrap().clone();
        assert!(!all.restore(b.clone()), "it is still there");
        all.remove("B");
        assert!(all.keep(one("C")) && all.restore(b.clone()) && all.by_id(2) == Some(&b) && all.by_id(3).unwrap().name == "C");
        all.remove("B");
        assert!(all.keep(one("B")) && !all.restore(b), "another one has the name now");
        assert!(!all.restore(Workspace { id: 99, ..one("D") }), "that one was never there");
    }
    #[test]
    fn one_that_only_starts_something_is_kept_too() {
        let mut all = Workspaces::default();
        assert!(all.keep(starting("Shop")));
        let w = all.get("Shop").unwrap().clone();
        assert_eq!(w.steps.iter().map(|s| s.id).collect::<Vec<_>>(), [1, 2]);
        // The numbers of those that stay do not change when others come and go.
        let mut other = w.clone();
        other.steps.remove(0);
        other.steps.push(Step::new(crate::steps::What::Pause { secs: 5 }));
        assert!(all.change(other));
        assert_eq!(all.get("Shop").unwrap().steps.iter().map(|s| s.id).collect::<Vec<_>>(), [2, 3]);
        let many = Workspace { steps: vec![w.steps[0].clone(); 31], ..starting("Many") };
        assert!(!all.keep(many.clone()) && all.keep(Workspace { steps: many.steps[1..].to_vec(), ..many }));
    }
    #[test]
    fn a_copy_has_a_name_and_a_number_of_its_own() {
        let mut all = Workspaces::default();
        assert!(all.keep(Workspace { accepted: "yes".into(), ..starting("Shop") }));
        assert_eq!((all.copy(1), all.copy(1), all.copy(9)), (Some("Shop 2".into()), Some("Shop 3".into()), None));
        let (a, b) = (all.by_id(1).unwrap(), all.by_id(2).unwrap());
        assert!(a.steps == b.steps && a.accepted == b.accepted, "it starts the same things");
        assert!(all.rename("Shop", &"x".repeat(40)));
        let long = all.copy(1).unwrap();
        assert!(long.ends_with("x 2") && all.get(&long).is_some());
    }
    #[test]
    fn one_from_elsewhere_takes_no_name_from_another() {
        let mut all = Workspaces::default();
        assert_eq!(all.free(" Shop "), "Shop");
        assert!(all.keep(starting("Shop")));
        let mine = all.get("Shop").unwrap().clone();
        let name = all.free("Shop ");
        assert_eq!(name, "Shop 2");
        assert!(all.keep(Workspace { id: 0, name, ..one("Shop") }));
        assert_eq!((all.by_id(mine.id), all.iter().count()), (Some(&mine), 2));
        assert_eq!(all.free("Shop"), "Shop 3");
    }
    #[test]
    fn a_change_is_all_or_nothing() {
        let mut all = Workspaces::default();
        assert!(all.keep(starting("Shop")) && all.keep(one("Home")));
        let shop = all.get("Shop").unwrap().clone();
        assert!(!all.change(Workspace { name: "Home".into(), ..shop.clone() }), "that is somebody else");
        assert!(!all.change(Workspace { name: "New".into(), steps: vec![], ..shop.clone() }) && !all.change(Workspace { id: 9, ..shop.clone() }));
        assert_eq!(all.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(), ["Shop", "Home"]);
        assert!(all.change(Workspace { name: "Store".into(), ..shop.clone() }));
        assert_eq!((all.by_id(shop.id).unwrap().name.as_str(), all.iter().count()), ("Store", 2));
    }
    #[test]
    fn a_workspace_is_found_by_its_name_and_by_asking_for_it() {
        for typed in ["boutique", "lance boutique", "bout", "Boutique", "lance-moi le workspace boutique", "start boutique", "démarre Boutique"] {
            assert!(found(typed, "Boutique").is_some(), "{typed}");
        }
        assert!(found("ecole", "École").is_some() && found("lance école", "Ecole").is_some());
        for typed in ["ne lance pas boutique", "lance", "lance le", "lance autre"] {
            assert!(found(typed, "Boutique").is_none(), "{typed}");
        }
        assert!(found("start", "Start here").is_some(), "the word itself can be the name");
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
