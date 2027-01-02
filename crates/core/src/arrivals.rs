//! Which files in a folder are new and complete. Windows only says that something has changed there, so what is in it is compared with what
//! was. Nothing has to be looked at again by itself unless a file is on its way.
use crate::downloads::unfinished;
use crate::tidying::Stand;
use std::collections::BTreeMap;

/// Milliseconds a file has to stay the same, and the longest pause between two looks at one that is in use.
const STILL: i64 = 2_000;
const LONGEST: i64 = 60_000;
/// So often is one in use looked at before its next change has to call.
const TRIES: u32 = 14;

pub type Listed = (String, Stand);
#[derive(Clone, Debug)]
struct Waiting {
    name: String,
    stand: Stand,
    /// When it may be complete.
    at: i64,
    tries: u32,
}
#[derive(Clone, Debug, Default)]
pub struct Arrivals {
    known: BTreeMap<String, Stand>,
    waiting: BTreeMap<String, Waiting>,
}
/// What programs put there only for a while, or for themselves.
fn passing(name: &str) -> bool {
    let low = name.to_lowercase();
    unfinished(name) || name.starts_with(['~', '.']) || ["desktop.ini", "thumbs.db", "autorun.inf"].contains(&low.as_str())
}
impl Arrivals {
    /// What is there already is not new.
    pub fn new(all: &[Listed]) -> Self {
        Self { known: all.iter().filter(|(n, _)| !passing(n)).map(|(n, s)| (n.to_lowercase(), *s)).collect(), waiting: BTreeMap::new() }
    }
    /// All files that are in the folder now, in milliseconds of any clock. `ours`: what Smooth has put there itself. Gives those that seem to
    /// be complete; whoever opens them says with `told` or `busy` whether they are.
    pub fn look(&mut self, now: i64, all: &[Listed], ours: &dyn Fn(&str) -> bool) -> Vec<String> {
        let there: BTreeMap<String, &Listed> = all.iter().filter(|(n, _)| !passing(n)).map(|l| (l.0.to_lowercase(), l)).collect();
        let mut gone: Vec<Stand> = vec![];
        self.known.retain(|n, s| {
            let stays = there.contains_key(n);
            if !stays {
                gone.push(*s);
            }
            stays
        });
        self.waiting.retain(|n, _| there.contains_key(n));
        for (low, (name, stand)) in &there {
            if let Some(k) = self.known.get_mut(low) {
                *k = *stand;
                continue;
            }
            // The same one under another name.
            let was = gone.iter().position(|g| g == stand && g.size > 0);
            if was.is_some() || ours(name) {
                was.map(|i| gone.swap_remove(i));
                self.waiting.remove(low);
                self.known.insert(low.clone(), *stand);
                continue;
            }
            let fresh = Waiting { name: name.clone(), stand: *stand, at: now + STILL, tries: 0 };
            let w = self.waiting.entry(low.clone()).or_insert_with(|| fresh.clone());
            if w.stand != *stand {
                *w = fresh;
            }
        }
        // Firefox puts an empty one there first, to keep the name.
        self.waiting.values().filter(|w| w.stand.size > 0 && w.tries < TRIES && w.at <= now).map(|w| w.name.clone()).collect()
    }
    /// It was complete, and somebody has heard of it.
    pub fn told(&mut self, name: &str) {
        if let Some((low, w)) = self.waiting.remove_entry(&name.to_lowercase()) {
            self.known.insert(low, w.stand);
        }
    }
    /// Somebody still writes it.
    pub fn busy(&mut self, now: i64, name: &str) {
        if let Some(w) = self.waiting.get_mut(&name.to_lowercase()) {
            w.tries += 1;
            w.at = now + (STILL << w.tries.min(10)).min(LONGEST);
        }
    }
    /// How long until the next look, if nothing changes before. `None`: as long as it takes.
    pub fn wait(&self, now: i64) -> Option<i64> {
        self.waiting.values().filter(|w| w.stand.size > 0 && w.tries < TRIES).map(|w| (w.at - now).max(50)).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn l(name: &str, size: u64) -> Listed {
        (name.into(), Stand { size, changed: size })
    }
    const NO: &dyn Fn(&str) -> bool = &|_| false;

    #[test]
    fn a_download_is_told_once_it_has_its_name() {
        let old = l("old.txt", 5);
        let mut a = Arrivals::new(std::slice::from_ref(&old));
        assert!(a.look(0, std::slice::from_ref(&old), NO).is_empty() && a.wait(0).is_none());
        assert!(a.look(10, &[old.clone(), l("a.pdf", 0), l("a.pdf.part", 50)], NO).is_empty());
        assert_eq!(a.wait(10), None, "nothing to do until the folder changes");
        let all = [old.clone(), l("a.pdf", 99)];
        assert!(a.look(1000, &all, NO).is_empty());
        assert_eq!(a.wait(1000), Some(2000));
        assert_eq!(a.look(3000, &all, NO), ["a.pdf"]);
        a.told("a.pdf");
        assert!(a.look(9000, &all, NO).is_empty() && a.wait(9000).is_none());
        // Somebody works with it. That is not a new one.
        assert!(a.look(9999, &[old, l("a.pdf", 120)], NO).is_empty() && a.wait(9999).is_none());
    }
    #[test]
    fn a_slow_copy_is_waited_for_but_not_for_ever() {
        let mut a = Arrivals::new(&[]);
        for (i, size) in [1, 2, 3].into_iter().enumerate() {
            assert!(a.look(i as i64 * 1900, &[l("b.iso", size)], NO).is_empty());
        }
        let (mut now, mut looks) = (3800, 0);
        while let Some(w) = a.wait(now) {
            now += w;
            looks += 1;
            assert_eq!(a.look(now, &[l("b.iso", 3)], NO), ["b.iso"]);
            a.busy(now, "b.iso");
            assert!(looks < 30);
        }
        assert!(now > 300_000);
        // Its next change calls again.
        assert!(a.look(now, &[l("b.iso", 4)], NO).is_empty() && a.wait(now).is_some());
    }
    #[test]
    fn a_new_name_or_our_own_hand_makes_nothing_new() {
        let mut a = Arrivals::new(&[l("a.txt", 5)]);
        assert!(a.look(0, &[l("b.txt", 5)], NO).is_empty() && a.wait(0).is_none());
        assert!(a.look(0, &[l("b.txt", 5), l("bill.pdf", 7)], &|n| n == "bill.pdf").is_empty() && a.wait(0).is_none());
        assert!(a.look(0, &[l("B.TXT", 5), l("desktop.ini", 7), l("~$x.docx", 1)], NO).is_empty() && a.wait(0).is_none());
        a.look(0, &[l("new.txt", 5), l("b.txt", 5)], NO);
        assert!(a.wait(0).is_some());
        a.look(1, &[], NO);
        assert!(a.wait(1).is_none(), "it has gone again");
    }
}
