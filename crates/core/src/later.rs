//! Notifications that were put off. What they say may be private, so they are kept sealed and only until they have come back.
use crate::date::{Date, DAY};
use serde::{Deserialize, Serialize};

const MOST: usize = 100;
const LONGEST: usize = 1000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Later {
    /// When to say it again, in local time: nine o'clock stays nine o'clock.
    pub at: i64,
    pub app: String,
    pub aumid: String,
    pub title: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Hour,
    Evening,
    Morning,
}
impl When {
    /// The ones that make sense now.
    pub fn choices(now: i64) -> Vec<When> {
        // In the last hour before, the first choice is as good.
        let evening = now < Date::of(now).at(18 * 60);
        [Some(When::Hour), evening.then_some(When::Evening), Some(When::Morning)].into_iter().flatten().collect()
    }
    pub fn at(self, now: i64) -> i64 {
        let today = Date::of(now);
        match self {
            When::Hour => now + 3600,
            When::Evening => today.at(19 * 60),
            // Who is still up after midnight means the morning that comes next.
            When::Morning => today.add((now >= today.at(4 * 60)) as i64).at(9 * 60),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "Vec<serde_json::Value>", into = "Vec<Later>")]
pub struct List(Vec<Later>);
impl From<Vec<serde_json::Value>> for List {
    /// One that cannot be read does not take the others along.
    fn from(all: Vec<serde_json::Value>) -> Self {
        List(all.into_iter().filter_map(|v| serde_json::from_value(v).ok()).take(MOST).collect())
    }
}
impl From<List> for Vec<Later> {
    fn from(l: List) -> Self {
        l.0
    }
}
impl List {
    /// `false` if there is no room: none of the others may go without a word.
    #[must_use]
    pub fn add(&mut self, mut l: Later) -> bool {
        if self.0.len() >= MOST {
            return false;
        }
        if let Some((end, _)) = l.body.char_indices().nth(LONGEST) {
            l.body.truncate(end);
        }
        self.0.push(l);
        true
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    /// The clock may have been wrong when they were written: nothing can be further away than tomorrow.
    pub fn mend(&mut self, now: i64) {
        for l in self.0.iter_mut().filter(|l| l.at > now + 2 * DAY) {
            l.at = When::Morning.at(now);
        }
    }
    /// The one that has waited longest, taken out. Only one: the next would stand in its place at once.
    pub fn due(&mut self, now: i64) -> Option<Later> {
        let i = (0..self.0.len()).filter(|i| self.0[*i].at <= now).min_by_key(|i| self.0[*i].at)?;
        Some(self.0.remove(i))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn later(title: &str, at: i64) -> Later {
        Later { at, app: "Mail".into(), aumid: "mail".into(), title: title.into(), body: String::new(), source: None }
    }
    #[test]
    fn evening_and_morning_are_what_people_mean() {
        let (sat, sun, mon) = (Date::new(2027, 1, 2), Date::new(2027, 1, 3), Date::new(2027, 1, 4));
        for (now, evening, morning) in [
            (sat.at(600), Some(sat), sun),
            (sat.at(1079), Some(sat), sun),
            (sat.at(1080), None, sun),
            (sat.at(1439), None, sun),
            (sun.at(60), Some(sun), sun),
            (sun.at(239), Some(sun), sun),
            (sun.at(240), Some(sun), mon),
            (Date::new(2026, 12, 31).at(1200), None, Date::new(2027, 1, 1)),
        ] {
            let all = When::choices(now);
            assert_eq!(all.contains(&When::Evening).then(|| When::Evening.at(now)), evening.map(|d| d.at(19 * 60)));
            assert!(all.contains(&When::Hour) && all.contains(&When::Morning) && all.iter().all(|w| w.at(now) > now));
            assert_eq!(When::Morning.at(now), morning.at(9 * 60));
        }
        assert_eq!(When::Hour.at(5), 3605);
    }
    #[test]
    fn they_come_back_one_at_a_time() {
        let mut l = List::default();
        for (title, at) in [("b", 200), ("c", 300), ("a", 100), ("much later", 9000)] {
            assert!(l.add(later(title, at)));
        }
        assert_eq!(l.due(99), None);
        let three_days = [l.due(300), l.due(300), l.due(300), l.due(300)].map(|l| l.map(|l| l.title));
        assert_eq!(three_days, [Some("a".into()), Some("b".into()), Some("c".into()), None]);
        assert!(!l.is_empty());
    }
    #[test]
    fn a_wrong_clock_hides_none_for_years() {
        let now = Date::new(2027, 1, 2).at(600);
        let mut l = List(vec![later("x", now + 3600 * 24 * 3650), later("y", now + 3600)]);
        l.mend(now);
        assert_eq!((l.0[0].at, l.0[1].at), (Date::new(2027, 1, 3).at(540), now + 3600));
    }
    #[test]
    fn they_are_kept_whole() {
        let mut l = List::default();
        assert!(l.add(Later { body: "😀".repeat(5000), source: Some("a.org".into()), ..later("é", 7) }));
        assert_eq!(l.0[0].body, "😀".repeat(LONGEST));
        let text = serde_json::to_string(&l).unwrap();
        assert_eq!(serde_json::from_str::<List>(&text).unwrap(), l);
        let broken = text.replacen('[', r#"[3,{"at":"soon"},"#, 1);
        assert_eq!(serde_json::from_str::<List>(&broken).unwrap(), l);
        while l.0.len() < MOST {
            assert!(l.add(later("x", 1)));
        }
        assert!(!l.add(later("one more", 1)) && l.0.len() == MOST);
    }
}
