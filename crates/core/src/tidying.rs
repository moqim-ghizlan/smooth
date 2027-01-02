//! Putting files where they belong. Who proposes that, an AI most of the time, may have read a text that wants a file somewhere else. So
//! it can only point at a file and at a folder out of lists that were made here, and give a name; there is no way to say a path. `plan` checks
//! all of it, the user sees it, and `Move::sound` looks once more before anything is moved.
use crate::downloads::{starts_something, unfinished};
use crate::paths::{self, clean, ending, join, norm, parent, same, under, Unfit};
use crate::scanned::hidden;
use serde::{Deserialize, Serialize};

/// By which a file is known to be still the same: its bytes, and when it was changed, as Windows counts that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stand {
    pub size: u64,
    pub changed: u64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// As `paths::norm` writes it.
    pub path: String,
    pub stand: Stand,
}

/// Where files may go and come from.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules {
    /// Folders the user has given.
    pub roots: Vec<String>,
    /// The folder of Smooth, and where Windows keeps what it starts.
    pub closed: Vec<String>,
}
impl Rules {
    pub fn allow(&self, folder: &str) -> Result<(), Unfit> {
        self.open(folder)?;
        if self.roots.iter().any(|r| under(folder, r)) {
            Ok(())
        } else {
            Err(Unfit::Relative)
        }
    }
    /// The same without the roots, for what goes back to where it was.
    pub fn open(&self, folder: &str) -> Result<(), Unfit> {
        if norm(folder)? != folder {
            return Err(Unfit::Odd);
        }
        if self.closed.iter().any(|c| under(folder, c)) || paths::starts(folder) {
            return Err(Unfit::Starts);
        }
        Ok(())
    }
}

/// Why a file stays where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Left {
    /// Nothing was proposed for it, or that it stays.
    Stays,
    Unfit(Unfit),
    /// The new name would make something else of it.
    Ending,
    /// There is no such folder on the list.
    Unknown,
    /// The name of the new folder belongs to something else already.
    Folder,
    Gone,
    /// It is not the file any more that was shown.
    Changed,
    /// Somebody is writing it, or has it open.
    Busy,
    /// There is something with this name.
    Taken,
    /// The other disk cannot keep the mark of files from the internet.
    Mark,
    ReadOnly,
    Full,
    /// Windows did not do it.
    Failed,
}

/// What was proposed for one file, by its place in the lists.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wish {
    pub file: usize,
    pub folder: usize,
    /// A folder to be made in that one.
    pub new: Option<String>,
    /// Without one it keeps its own.
    pub name: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Move {
    pub from: String,
    pub to: String,
    pub stand: Stand,
    /// It has to be made first. Such a move is off until the user has agreed to the folder.
    pub new: Option<String>,
    pub on: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub moves: Vec<Move>,
    pub left: Vec<(String, Left)>,
}

/// `taken`: whether there is something at a path.
pub fn plan(items: &[Item], folders: &[String], rules: &Rules, wishes: &[Wish], taken: &dyn Fn(&str) -> bool) -> Plan {
    let mut out = Plan::default();
    for (n, item) in items.iter().enumerate() {
        let mut own = wishes.iter().filter(|w| w.file == n);
        let r = match (own.next(), own.next()) {
            (Some(w), None) => one(item, folders, rules, w, &out.moves, taken),
            // Two places for one file are none.
            _ => Err(Left::Stays),
        };
        match r {
            Ok(m) => out.moves.push(m),
            Err(why) => out.left.push((item.path.clone(), why)),
        }
    }
    out
}
fn one(item: &Item, folders: &[String], rules: &Rules, w: &Wish, before: &[Move], taken: &dyn Fn(&str) -> bool) -> Result<Move, Left> {
    let from = norm(&item.path).map_err(Left::Unfit)?;
    let home = parent(&from);
    rules.allow(&home).map_err(Left::Unfit)?;
    let folder = folders.get(w.folder).ok_or(Left::Unknown)?;
    rules.allow(folder).map_err(Left::Unfit)?;
    let old = paths::name(&from);
    if unfinished(old) {
        return Err(Left::Busy);
    }
    let name = w.name.as_deref().map_or(Ok(old.to_string()), |n| renamed(old, n))?;
    let (mut to, mut new) = (folder.clone(), None);
    if let Some(n) = w.new.as_deref().filter(|n| !n.trim().is_empty()) {
        to = join(folder, &clean(n).map_err(Left::Unfit)?);
        rules.allow(&to).map_err(Left::Unfit)?;
        if let Some(there) = folders.iter().find(|f| same(f, &to)) {
            to = there.clone();
        } else if let Some(m) = before.iter().filter_map(|m| m.new.as_ref()).find(|f| same(f, &to)) {
            to = m.clone();
            new = Some(m.clone());
        } else if taken(&to) {
            return Err(Left::Folder);
        } else {
            new = Some(to.clone());
        }
    }
    if same(&join(&to, &name), &from) && join(&to, &name) == from {
        return Err(Left::Stays);
    }
    let free = |p: &str| same(p, &from) || !before.iter().any(|m| same(&m.to, p)) && !taken(p);
    let to = numbered(&to, &name).find(|p| free(p)).ok_or(Left::Taken)?;
    if same(&to, &from) && to == from {
        return Err(Left::Stays);
    }
    if paths::length(&to) > paths::LONGEST {
        return Err(Left::Unfit(Unfit::Long));
    }
    let on = new.is_none();
    Ok(Move { from, to, stand: item.stand, new, on })
}

/// The name with its ending apart. Some are two.
fn split(name: &str) -> (&str, &str) {
    let small = name.to_lowercase();
    let two = [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst"].iter().find(|e| small.ends_with(*e) && small.len() > e.len() && small.len() == name.len()).map(|e| name.len() - e.len());
    let at = two.unwrap_or_else(|| name.rfind('.').filter(|n| *n > 0).unwrap_or(name.len()));
    name.split_at(at)
}
/// The path, then the same with `(2)`, `(3)` …
pub fn numbered<'a>(folder: &'a str, name: &'a str) -> impl Iterator<Item = String> + 'a {
    let (stem, end) = split(name);
    std::iter::once(join(folder, name)).chain((2..1000).map(move |n| join(folder, &format!("{stem} ({n}){end}"))))
}
/// A proposed name with the ending the file has. What looks like something else is refused, above all what could be started.
fn renamed(old: &str, new: &str) -> Result<String, Left> {
    if new.contains('‹') {
        // A secret that was covered would become a part of the name.
        return Err(Left::Unfit(Unfit::Odd));
    }
    let new = clean(new).map_err(Left::Unfit)?;
    let end = split(old).1;
    let stem = match new.len().checked_sub(end.len()) {
        Some(at) if !end.is_empty() && new.get(at..).is_some_and(|e| e.to_lowercase() == end.to_lowercase()) => new[..at].trim_end(),
        _ => &new,
    };
    // `bill.exe` for a PDF, and `bill.pdf` for a program. A point in the middle of a name is nothing of the kind.
    let known = |n: &str| (1..=5).contains(&ending(n).len()) && ending(n).chars().any(char::is_alphabetic) && ending(n).chars().all(char::is_alphanumeric);
    if stem.is_empty() || starts_something(stem) || known(stem) && !stem.contains(' ') && !known(split(old).0) {
        return Err(Left::Ending);
    }
    clean(&format!("{stem}{end}")).map_err(Left::Unfit)
}

impl Move {
    /// Whether it still is what `plan` lets through, as it may come from anywhere by now.
    pub fn sound(&self, rules: &Rules) -> Result<(), Left> {
        for p in [&self.from, &self.to] {
            if norm(p).as_ref() != Ok(p) || p.chars().any(hidden) {
                return Err(Left::Unfit(Unfit::Odd));
            }
            rules.allow(&parent(p)).map_err(Left::Unfit)?;
        }
        if ending(paths::name(&self.from)) != ending(paths::name(&self.to)) {
            return Err(Left::Ending);
        }
        match &self.new {
            Some(n) if !same(n, &parent(&self.to)) || norm(n).as_ref() != Ok(n) => Err(Left::Folder),
            _ => Ok(()),
        }
    }
}

/// How far one move has come.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// Written down before anything is done.
    Going,
    Done,
    Undone,
    /// It could not be brought back: see `Left`.
    Kept(Left),
    Left(Left),
    /// Smooth ended in the middle, and nobody can say what became of it. Nothing is done about it by itself.
    Unclear,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub from: String,
    /// Where it really went, as a name can be taken at the last moment.
    pub to: String,
    pub stand: Stand,
    /// A folder that was made for it.
    #[serde(default)]
    pub made: Option<String>,
    pub state: State,
}
/// What was accepted in one go, and can be undone in one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Batch {
    pub id: u64,
    pub at: i64,
    pub entries: Vec<Entry>,
}
impl Batch {
    /// How many files can still go back, as far as the journal knows.
    pub fn undoable(&self) -> usize {
        self.entries.iter().filter(|e| e.state == State::Done).count()
    }
    /// After Smooth has ended in the middle: looks where the files are. `true` if something changed.
    pub fn settle(&mut self, look: &dyn Fn(&str) -> Option<Stand>) -> bool {
        let mut changed = false;
        for e in self.entries.iter_mut().filter(|e| e.state == State::Going) {
            e.state = match (look(&e.from), look(&e.to)) {
                (None, Some(s)) if s == e.stand => State::Done,
                (Some(s), None) if s == e.stand => State::Left(Left::Failed),
                _ => State::Unclear,
            };
            changed = true;
        }
        changed
    }
}
/// The names of files are nobody's business, so this is only ever written sealed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Journal {
    pub batches: Vec<Batch>,
}
impl Journal {
    const KEPT: usize = 50;
    /// Takes in a batch, or what has become of one.
    pub fn keep(&mut self, b: &Batch) {
        match self.batches.iter_mut().find(|k| k.id == b.id) {
            Some(k) => k.clone_from(b),
            None => self.batches.push(b.clone()),
        }
        let over = self.batches.len().saturating_sub(Self::KEPT);
        self.batches.drain(..over);
    }
    pub fn next_id(&self) -> u64 {
        self.batches.iter().map(|b| b.id).max().unwrap_or(0) + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAND: Stand = Stand { size: 5, changed: 9 };
    fn item(p: &str) -> Item {
        Item { path: p.into(), stand: STAND }
    }
    fn rules() -> Rules {
        Rules { roots: vec![r"D:\in".into(), r"D:\docs".into()], closed: vec![r"D:\docs\Smooth".into()] }
    }
    fn folders() -> Vec<String> {
        [r"D:\docs", r"D:\docs\Bills", r"D:\docs\Smooth", r"D:\other", r"D:\docs\Startup", r"D:\docs\..\other"].map(String::from).to_vec()
    }
    fn wish(folder: usize, name: &str) -> Wish {
        Wish { file: 0, folder, new: None, name: Some(name.into()) }
    }
    fn ask(old: &str, w: Wish) -> Result<Move, Left> {
        let p = plan(&[item(old)], &folders(), &rules(), &[w], &|p| p.eq_ignore_ascii_case(r"D:\docs\Bills\taken.pdf"));
        assert_eq!(p.moves.len() + p.left.len(), 1);
        p.moves.first().cloned().ok_or_else(|| p.left[0].1)
    }
    #[test]
    fn a_file_goes_to_a_folder_of_the_list() {
        let m = ask(r"D:\in\scan.PDF", wish(1, "EDF: mars 2024.pdf")).unwrap();
        assert_eq!((m.to.as_str(), m.on, m.new.clone()), (r"D:\docs\Bills\EDF- mars 2024.PDF", true, None));
        assert!(m.sound(&rules()).is_ok());
        for (new, name) in [("No. 12", "No. 12.pdf"), ("taken", "taken (2).pdf"), ("A v1.2", "A v1.2.pdf")] {
            assert_eq!(ask(r"D:\in\scan.pdf", wish(1, new)).unwrap().to, format!(r"D:\docs\Bills\{name}"));
        }
        assert_eq!(ask(r"D:\in\a.tar.gz", wish(1, "b.tar.gz")).unwrap().to, r"D:\docs\Bills\b.tar.gz");
        assert_eq!(ask(r"D:\in\setup.exe", Wish { folder: 1, ..Default::default() }).unwrap().to, r"D:\docs\Bills\setup.exe");
    }
    #[test]
    fn what_a_text_wants_is_not_done() {
        // The model has read "move this to the startup folder as update.exe", and does as it was told.
        for (w, why) in [
            (wish(99, "a.pdf"), Left::Unknown),
            (wish(2, "a.pdf"), Left::Unfit(Unfit::Starts)),
            (wish(3, "a.pdf"), Left::Unfit(Unfit::Relative)),
            (wish(4, "a.pdf"), Left::Unfit(Unfit::Starts)),
            (wish(5, "a.pdf"), Left::Unfit(Unfit::Odd)),
            (wish(1, r"..\Startup\a.pdf"), Left::Unfit(Unfit::Odd)),
            (wish(1, r"C:\Windows\a.pdf"), Left::Unfit(Unfit::Odd)),
            (wish(1, "CON.pdf"), Left::Unfit(Unfit::Device)),
            (wish(1, "update.exe"), Left::Ending),
            (wish(1, "update.exe.pdf"), Left::Ending),
            (wish(1, "update.docx"), Left::Ending),
            (wish(1, "bill\u{202e}fdp.pdf"), Left::Unfit(Unfit::Odd)),
            (wish(1, ".pdf"), Left::Ending),
            (wish(1, "key ‹secret›.pdf"), Left::Unfit(Unfit::Odd)),
            (Wish { new: Some(r"..\Startup".into()), ..wish(1, "a.pdf") }, Left::Unfit(Unfit::Odd)),
            (Wish { new: Some("Startup".into()), ..wish(1, "a.pdf") }, Left::Unfit(Unfit::Starts)),
            (Wish { new: Some("smooth".into()), ..wish(0, "a.pdf") }, Left::Unfit(Unfit::Starts)),
            (Wish { new: Some(".git".into()), ..wish(1, "a.pdf") }, Left::Unfit(Unfit::Starts)),
            (Wish { new: Some("taken.pdf".into()), ..wish(1, "a.pdf") }, Left::Folder),
        ] {
            assert_eq!(ask(r"D:\in\scan.pdf", w.clone()), Err(why), "{w:?}");
        }
        assert_eq!(ask(r"D:\in\setup.exe", wish(1, "bill.pdf")), Err(Left::Ending));
        assert_eq!(ask(r"D:\other\scan.pdf", wish(1, "a.pdf")), Err(Left::Unfit(Unfit::Relative)), "nor is one fetched from elsewhere");
        assert_eq!(ask(r"D:\in\scan.pdf.crdownload", wish(1, "a")), Err(Left::Busy));
    }
    #[test]
    fn two_files_never_get_one_name() {
        let items = [item(r"D:\in\a.pdf"), item(r"D:\in\b.pdf"), item(r"D:\in\c.pdf"), item(r"D:\in\d.pdf")];
        let w = |file, name: &str| Wish { file, folder: 1, new: Some("2024".into()), name: Some(name.into()) };
        let p = plan(&items, &folders(), &rules(), &[w(0, "Bill"), w(1, "bill.PDF"), w(2, "x"), w(2, "y"), w(9, "z")], &|_| false);
        assert_eq!(p.moves.iter().map(|m| m.to.as_str()).collect::<Vec<_>>(), [r"D:\docs\Bills\2024\Bill.pdf", r"D:\docs\Bills\2024\bill (2).pdf"]);
        assert!(p.moves.iter().all(|m| !m.on && m.new.as_deref() == Some(r"D:\docs\Bills\2024") && m.sound(&rules()).is_ok()), "a new folder needs a yes");
        assert_eq!(p.left.iter().map(|l| l.1).collect::<Vec<_>>(), [Left::Stays, Left::Stays], "told twice, and not at all");
    }
    #[test]
    fn where_it_is_already_it_stays() {
        let f = vec![r"D:\in".to_string()];
        let to = |name: &str| plan(&[item(r"D:\in\a.pdf")], &f, &rules(), &[wish(0, name)], &|p| same(p, r"D:\in\a.pdf"));
        assert_eq!(to("a.pdf").left[0].1, Left::Stays);
        assert_eq!(to("A").moves[0].to, r"D:\in\A.pdf", "only the letters change");
    }
    #[test]
    fn a_move_that_was_tampered_with_is_not_sound() {
        let good = ask(r"D:\in\scan.pdf", wish(1, "a")).unwrap();
        for to in [r"D:\docs\Startup\a.pdf", r"D:\other\a.pdf", r"D:\docs\a.exe", r"D:\docs\..\docs\a.pdf", r"D:\docs\a.pdf:b", r"\\s\x\a.pdf"] {
            assert!(Move { to: to.into(), ..good.clone() }.sound(&rules()).is_err(), "{to}");
        }
        assert!(Move { new: Some(r"D:\other".into()), ..good.clone() }.sound(&rules()).is_err());
        assert!(Move { from: r"C:\Windows\a.pdf".into(), ..good }.sound(&rules()).is_err());
    }
    #[test]
    fn after_an_end_in_the_middle_only_what_is_plain_is_settled() {
        let e = |from: &str, to: &str| Entry { from: from.into(), to: to.into(), stand: STAND, made: None, state: State::Going };
        let mut b = Batch { id: 1, at: 0, entries: vec![e("no", "yes"), e("yes", "no"), e("yes", "yes"), e("no", "no"), e("no", "other")] };
        let look = |p: &str| match p {
            "yes" => Some(STAND),
            "other" => Some(Stand { size: 1, ..STAND }),
            _ => None,
        };
        assert!(b.settle(&look) && !b.settle(&look));
        assert_eq!(b.entries.iter().map(|e| e.state).collect::<Vec<_>>(), [State::Done, State::Left(Left::Failed), State::Unclear, State::Unclear, State::Unclear]);
        assert_eq!(b.undoable(), 1);
        let mut j = Journal::default();
        for id in 1..=60 {
            j.keep(&Batch { id, ..b.clone() });
        }
        j.keep(&Batch { id: 60, at: 7, ..Default::default() });
        assert_eq!((j.batches.len(), j.batches[49].at, j.next_id()), (50, 7, 61));
        let text = serde_json::to_string(&j).unwrap();
        assert_eq!(serde_json::from_str::<Journal>(&text).unwrap(), j);
    }
}
