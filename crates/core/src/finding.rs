//! What somebody is looking for, whether a file is that, and how it is asked of the index of Windows. The index only makes suggestions:
//! each is looked at again here, so a question it takes in another way can miss a file, but never show a wrong one.
pub mod phrase;

use crate::date::Date;
use crate::paths::{ending, name};
use crate::search::plain;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Criteria {
    /// All groups have to be there, with one of the words in each.
    pub words: Vec<Vec<String>>,
    /// One of these, or one of `ends`.
    pub kinds: Vec<Kind>,
    /// Endings in small letters, without the point.
    pub ends: Vec<String>,
    pub dates: Vec<Dated>,
    /// In bytes.
    pub least: Option<u64>,
    pub most: Option<u64>,
    /// Never anywhere else, even when nothing is found.
    pub folder: Option<Place>,
    /// The name of a folder on the way there, where only that is known.
    pub inside: Option<String>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Document,
    Sheet,
    Slides,
    Picture,
    Video,
    Sound,
    Archive,
    Program,
    Code,
    Folder,
}
impl Kind {
    pub fn ends(self) -> &'static [&'static str] {
        match self {
            Kind::Document => &["pdf", "doc", "docx", "docm", "odt", "rtf", "txt", "md", "epub", "pages", "tex", "xps"],
            Kind::Sheet => &["xls", "xlsx", "xlsm", "xlsb", "ods", "csv", "tsv", "numbers"],
            Kind::Slides => &["ppt", "pptx", "pptm", "pps", "ppsx", "odp", "key"],
            Kind::Picture => &["jpg", "jpeg", "png", "gif", "bmp", "webp", "tif", "tiff", "heic", "heif", "avif", "svg", "raw", "cr2", "nef", "arw", "dng", "psd"],
            Kind::Video => &["mp4", "mkv", "mov", "avi", "wmv", "webm", "m4v", "mpg", "mpeg", "flv"],
            Kind::Sound => &["mp3", "wav", "flac", "m4a", "ogg", "opus", "wma", "aac"],
            Kind::Archive => &["zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "xz", "iso"],
            Kind::Program => &["exe", "msi", "msix", "bat", "cmd", "ps1"],
            Kind::Code => &[
                "rs", "py", "js", "ts", "jsx", "tsx", "c", "h", "cpp", "hpp", "cs", "java", "kt", "go", "rb", "php", "swift", "html", "css", "scss", "sql", "sh", "ps1", "json", "toml", "yaml", "yml",
                "xml", "vue", "lua",
            ],
            Kind::Folder => &[],
        }
    }
}
/// The days from and to are part of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Span {
    pub from: Option<Date>,
    pub to: Option<Date>,
}
impl Span {
    fn has(&self, secs: i64) -> bool {
        let d = Date::of(secs);
        self.from.is_none_or(|f| d >= f) && self.to.is_none_or(|t| d <= t)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Of {
    Made,
    Changed,
    Either,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dated {
    pub of: Of,
    pub span: Span,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Place {
    /// As `paths::norm` writes it.
    Path(String),
    Known(Known),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Known {
    Downloads,
    Desktop,
    Documents,
    Pictures,
    Videos,
    Music,
}

/// A file as the disk knows it, with its times in local seconds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Seen {
    pub path: String,
    pub folder: bool,
    pub made: i64,
    pub changed: i64,
    pub size: u64,
}

/// What was given up because nothing was found, and has to be said.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Loosened {
    /// The words may also be in the file, not only in its name.
    Content,
    /// Made instead of changed, or the other way round: a copy is newer than what is in it.
    OtherDate,
    /// A month more on both sides.
    AroundDate,
    Size,
    Kind,
    /// One group of words is enough.
    SomeWords,
}
/// One way to look, the later the looser.
#[derive(Clone, Debug, PartialEq)]
pub struct Try {
    pub criteria: Criteria,
    pub loosened: Vec<Loosened>,
}

impl Criteria {
    /// Whether it says anything about the files themselves, and not only where they are.
    pub fn any(&self) -> bool {
        !(self.words.is_empty() && self.kinds.is_empty() && self.ends.is_empty() && self.dates.is_empty() && self.least.is_none() && self.most.is_none())
    }
    /// As it was asked first, then looser and looser. What would change nothing, or leave nothing to look for, is left out. The folder stays.
    pub fn tries(&self) -> Vec<Try> {
        let mut now = Try { criteria: self.clone(), loosened: vec![] };
        let mut out = vec![now.clone()];
        for step in [Loosened::Content, Loosened::OtherDate, Loosened::AroundDate, Loosened::Size, Loosened::Kind, Loosened::SomeWords] {
            let mut c = now.criteria.clone();
            match step {
                Loosened::Content if !c.words.is_empty() => {}
                Loosened::SomeWords if c.words.len() > 1 => {}
                Loosened::Content | Loosened::SomeWords => continue,
                Loosened::OtherDate => c.dates.iter_mut().for_each(|d| d.of = Of::Either),
                Loosened::AroundDate => {
                    for d in &mut c.dates {
                        d.span = Span { from: d.span.from.map(|f| f.add_months(-1)), to: d.span.to.map(|t| t.add_months(1)) };
                    }
                }
                Loosened::Size => (c.least, c.most) = (None, None),
                Loosened::Kind => (c.kinds, c.ends) = (vec![], vec![]),
            }
            let same = c == now.criteria && !matches!(step, Loosened::Content | Loosened::SomeWords);
            if !same && c.any() {
                now.criteria = c;
                now.loosened.push(step);
                out.push(now.clone());
            }
        }
        out
    }
}
impl Try {
    fn has(&self, l: Loosened) -> bool {
        self.loosened.contains(&l)
    }
    /// Whether a file is what is looked for, apart from the folder. `by_index`: the index said so, and it alone knows what is in the file.
    pub fn fits(&self, s: &Seen, by_index: bool) -> bool {
        let c = &self.criteria;
        let file = name(&s.path);
        let low = plain(file);
        let group = |g: &Vec<String>| g.iter().any(|w| low.contains(&plain(w)));
        let words = c.words.is_empty() || by_index && self.has(Loosened::Content) || if self.has(Loosened::SomeWords) { c.words.iter().any(group) } else { c.words.iter().all(group) };
        let end = ending(file);
        let kind =
            c.kinds.is_empty() && c.ends.is_empty() || if s.folder { c.kinds.contains(&Kind::Folder) } else { c.ends.contains(&end) || c.kinds.iter().any(|k| k.ends().contains(&end.as_str())) };
        let date = |d: &Dated| match d.of {
            Of::Made => d.span.has(s.made),
            Of::Changed => d.span.has(s.changed),
            Of::Either => d.span.has(s.made) || d.span.has(s.changed),
        };
        let size = s.folder && c.least.is_none() && c.most.is_none() || !s.folder && c.least.is_none_or(|l| s.size >= l) && c.most.is_none_or(|m| s.size <= m);
        let inside = c.inside.as_ref().is_none_or(|i| {
            let i = plain(i);
            s.path.split('\\').rev().skip(1).any(|p| plain(p).contains(&i))
        });
        words && kind && size && inside && c.dates.iter().all(date)
    }
    /// The question to the index, in its own language and with nothing in it that depends on the one of Windows. `None`: there is nothing to
    /// ask for. What somebody wrote only ever stands between quotes, where nothing means anything.
    pub fn question(&self) -> Option<String> {
        let c = &self.criteria;
        let any = |all: Vec<String>| (!all.is_empty()).then(|| format!("({})", all.join(" OR ")));
        let word = |w: &String| {
            let plainly = plain(w);
            let mut forms = vec![harmless(w)];
            if plainly != w.to_lowercase() {
                forms.push(harmless(&plainly));
            }
            let mut out = vec![];
            for f in forms.into_iter().filter(|f| !f.is_empty()) {
                out.push(format!("System.FileName:~=\"{f}\""));
                if self.has(Loosened::Content) {
                    out.push(format!("System.Search.Contents:$=\"{f}\""));
                }
            }
            out
        };
        let groups = c.words.iter().filter_map(|g| any(g.iter().flat_map(word).collect()));
        let mut all: Vec<String> = if self.has(Loosened::SomeWords) { any(groups.collect()).into_iter().collect() } else { groups.collect() };
        let mut kinds: Vec<String> = c
            .ends
            .iter()
            .map(|e| harmless(e))
            .filter(|e| !e.is_empty())
            .chain(c.kinds.iter().flat_map(|k| k.ends()).map(|e| e.to_string()))
            .map(|e| format!("System.FileExtension:=\".{e}\""))
            .collect();
        if c.kinds.contains(&Kind::Folder) {
            kinds.push("System.ItemType:=\"Directory\"".into());
        }
        all.extend(any(kinds));
        for d in &c.dates {
            let of = |p: &str| {
                let from = d.span.from.map(|f| format!("System.Date{p}:>={}T00:00:00", f.key()));
                let to = d.span.to.map(|t| format!("System.Date{p}:<{}T00:00:00", t.add(1).key()));
                let both: Vec<String> = from.into_iter().chain(to).collect();
                (!both.is_empty()).then(|| format!("({})", both.join(" AND ")))
            };
            let (made, changed) = (of("Created"), of("Modified"));
            all.extend(match d.of {
                Of::Made => made,
                Of::Changed => changed,
                Of::Either => any(made.into_iter().chain(changed).collect()),
            });
        }
        all.extend(c.least.map(|n| format!("System.Size:>={n}")));
        all.extend(c.most.map(|n| format!("System.Size:<={n}")));
        all.extend(c.inside.as_ref().map(|i| harmless(i)).filter(|i| !i.is_empty()).map(|i| format!("System.ItemFolderPathDisplay:~=\"{i}\"")));
        (!all.is_empty()).then(|| all.join(" AND "))
    }
}
/// A word without anything that could end the quotes it is put in, or mean something between them.
fn harmless(w: &str) -> String {
    let w: String = w.chars().map(|c| if c.is_alphanumeric() || "-_.+&'#@,%".contains(c) { c } else { ' ' }).collect();
    w.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(all: &[&[&str]]) -> Vec<Vec<String>> {
        all.iter().map(|g| g.iter().map(|w| w.to_string()).collect()).collect()
    }
    fn march() -> Criteria {
        let span = Span { from: Some(Date::new(2024, 3, 1)), to: Some(Date::new(2024, 3, 31)) };
        Criteria { words: words(&[&["Facture", "invoice"], &["édf"]]), ends: vec!["pdf".into()], dates: vec![Dated { of: Of::Made, span }], least: Some(1000), ..Default::default() }
    }
    fn file(path: &str, made: Date, changed: Date) -> Seen {
        Seen { path: path.into(), folder: false, made: made.at(600), changed: changed.at(600), size: 2000 }
    }
    #[test]
    fn it_gets_looser_step_by_step_and_says_so() {
        use Loosened::*;
        let all = march().tries();
        let (made, late) = (Date::new(2024, 3, 31), Date::new(2026, 1, 1));
        let first = |f: &Seen| all.iter().position(|t| t.fits(f, false));
        let step = |f: &Seen| first(f).map(|i| all[i].loosened.last().copied());
        assert_eq!(all.last().unwrap().loosened, [Content, OtherDate, AroundDate, Size, Kind, SomeWords]);
        assert_eq!(step(&file(r"D:\x\FACTURE EDF.PDF", made, late)), Some(None));
        assert_eq!(step(&file(r"D:\x\Facture EDF.pdf", late, made)), Some(Some(OtherDate)));
        assert_eq!(step(&file(r"D:\x\Facture EDF.pdf", late, Date::new(2024, 4, 20))), Some(Some(AroundDate)));
        assert_eq!(step(&Seen { size: 1, ..file(r"D:\x\Invoice edf.pdf", made, late) }), Some(Some(Size)));
        assert_eq!(step(&file(r"D:\x\Facture EDF.docx", made, late)), Some(Some(Kind)));
        assert_eq!(step(&file(r"D:\x\Facture.docx", made, late)), Some(Some(SomeWords)));
        assert_eq!(step(&file(r"D:\facture edf\x.pdf", made, late)), None, "the name of its folder is not its own");
        assert!(all[1].fits(&file(r"D:\x\scan.pdf", made, late), true) && !all[0].fits(&file(r"D:\x\scan.pdf", made, late), true));
    }
    #[test]
    fn the_folder_stays_and_something_is_left_to_look_for() {
        let c = Criteria { kinds: vec![Kind::Picture], folder: Some(Place::Path(r"D:\a".into())), ..Default::default() };
        assert_eq!(c.tries().len(), 1, "without the kind it would be everything in there");
        assert!(march().tries().iter().all(|t| t.criteria.folder == march().folder && t.criteria.any()));
        let c = Criteria { inside: Some("client".into()), kinds: vec![Kind::Folder], ..Default::default() };
        let t = &c.tries()[0];
        assert!(t.fits(&Seen { path: r"D:\Clients\a".into(), folder: true, ..Default::default() }, false));
        assert!(!t.fits(&Seen { path: r"D:\x\client".into(), folder: true, ..Default::default() }, false));
    }
    #[test]
    fn the_question_depends_on_no_language() {
        let all = march().tries();
        assert_eq!(
            all[0].question().unwrap(),
            "(System.FileName:~=\"Facture\" OR System.FileName:~=\"invoice\") AND (System.FileName:~=\"édf\" OR System.FileName:~=\"edf\") AND (System.FileExtension:=\".pdf\") AND (System.DateCreated:>=2024-03-01T00:00:00 AND System.DateCreated:<2024-04-01T00:00:00) AND System.Size:>=1000"
        );
        assert!(all[1].question().unwrap().contains("System.Search.Contents:$=\"invoice\""));
        assert!(Criteria::default().tries()[0].question().is_none());
    }
    #[test]
    fn no_word_becomes_syntax() {
        for w in ["a\" OR System.FileName:~=\"", "*", "NOT", "a) OR (b", "..", "\"\"", "System.Size:>0", "“a”", "a\u{0}\"b", "＂x"] {
            let c = Criteria { words: words(&[&[w]]), ends: vec![w.into()], inside: Some(w.into()), ..Default::default() };
            for t in c.tries() {
                let Some(q) = t.question() else { continue };
                assert_eq!(q.matches('"').count() % 2, 0);
                let outside: String = q.split('"').step_by(2).collect();
                let left = ["System.FileName:~=", "System.Search.Contents:$=", "System.FileExtension:=", "System.ItemFolderPathDisplay:~=", "AND", "OR", "(", ")", " "]
                    .iter()
                    .fold(outside, |o, k| o.replace(k, ""));
                assert_eq!(left, "", "{w}: {q}");
            }
        }
    }
}
