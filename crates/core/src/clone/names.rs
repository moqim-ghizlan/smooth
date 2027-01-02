//! Which of the open apps somebody means with `vscode chrome terminal`.
use super::{Sort, Window};
use crate::search::plain;
use crate::steps::stem;

/// An app that is open.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Known {
    pub id: String,
    /// What it may be called, each without spaces and in small letters.
    called: Vec<String>,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    /// The apps that are meant. Empty if nobody was named, which means all.
    pub ids: Vec<String>,
    /// What fits none of them.
    pub unknown: Vec<String>,
}

const CALLED: [(&str, &[&str]); 9] = [
    ("code", &["vscode", "vs", "code", "visualstudiocode"]),
    ("code - insiders", &["vscode", "vs", "code", "insiders"]),
    ("msedge", &["edge"]),
    ("windowsterminal", &["wt"]),
    ("explorer", &["files", "explorateur", "explorer", "fichiers"]),
    ("winword", &["word"]),
    ("powerpnt", &["powerpoint"]),
    ("idea64", &["intellij"]),
    ("devenv", &["visualstudio"]),
];
/// Words for all of a kind.
const KINDS: [(Sort, &[&str]); 3] =
    [(Sort::Terminal, &["terminal", "terminaux", "console", "shell", "invite"]), (Sort::Browser, &["browser", "navigateur", "navigateurs", "web"]), (Sort::Editor, &["editor", "editeur", "ide"])];
const FILLERS: [&str; 10] = ["and", "et", "avec", "with", "the", "le", "la", "les", "plus", "und"];

fn joined(t: &str) -> String {
    plain(t).chars().filter(|c| c.is_alphanumeric()).collect()
}
impl Known {
    pub fn of(w: &Window) -> Known {
        let program = stem(&w.exe);
        let mut called: Vec<String> = [&w.name, &program].map(|t| joined(t)).into();
        // "Google Chrome" is called by its last word, and "Visual Studio Code" by none of its own.
        called.extend(w.name.split_whitespace().map(joined).filter(|t| t.chars().count() > 3));
        called.extend(CALLED.iter().filter(|c| c.0 == program).flat_map(|c| c.1.iter().map(|t| t.to_string())));
        called.extend(KINDS.iter().filter(|k| k.0 == w.sort()).flat_map(|k| k.1.iter().map(|t| t.to_string())));
        called.retain(|t| !t.is_empty());
        called.sort();
        called.dedup();
        Known { id: w.app.clone(), called }
    }
    /// Higher is better: as it is called, how it begins, or with a slip.
    fn fits(&self, t: &str) -> Option<u32> {
        let n = t.chars().count();
        let one = |c: &String| match () {
            () if c == t => Some(3),
            () if n >= 4 && c.starts_with(t) => Some(2),
            () if n >= 4 && slips(t, c) <= if n >= 8 { 2 } else { 1 } => Some(1),
            () => None,
        };
        self.called.iter().filter_map(one).max()
    }
}
/// How many letters are wrong, missing, too many or the wrong way round.
fn slips(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut rows: Vec<Vec<usize>> = vec![(0..=b.len()).collect()];
    for i in 1..=a.len() {
        let mut row = vec![i];
        for j in 1..=b.len() {
            let mut n = (rows[i - 1][j] + 1).min(row[j - 1] + 1).min(rows[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]));
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                n = n.min(rows[i - 2][j - 2] + 1);
            }
            row.push(n);
        }
        rows.push(row);
    }
    rows[a.len()][b.len()]
}
fn meant(t: &str, apps: &[Known]) -> Vec<String> {
    let best = apps.iter().filter_map(|a| a.fits(t)).max();
    apps.iter().filter(|a| best.is_some() && a.fits(t) == best).map(|a| a.id.clone()).collect()
}
/// Names that were written in one word. Here nothing is guessed: each part has to be one.
fn apart(t: &str, apps: &[Known]) -> Option<Vec<String>> {
    if t.is_empty() {
        return Some(vec![]);
    }
    let mut ends: Vec<usize> = t.char_indices().map(|(i, c)| i + c.len_utf8()).filter(|e| *e >= 2).collect();
    ends.reverse();
    ends.into_iter().find_map(|e| {
        let ids: Vec<String> = apps.iter().filter(|a| a.fits(&t[..e]) == Some(3)).map(|a| a.id.clone()).collect();
        (!ids.is_empty()).then(|| apart(&t[e..], apps)).flatten().map(|rest| ids.into_iter().chain(rest).collect())
    })
}

pub fn choose(typed: &str, apps: &[Known]) -> Choice {
    let words: Vec<&str> = typed.split(|c: char| c.is_whitespace() || ",;+&/".contains(c)).filter(|w| !joined(w).is_empty()).take(40).collect();
    let (mut out, mut at) = (Choice::default(), 0);
    while at < words.len() {
        // The longest name first: "visual studio code" is not Visual Studio.
        let found = (1..=3.min(words.len() - at)).rev().find_map(|n| {
            let t = joined(&words[at..at + n].concat());
            let ids: Vec<String> = if n > 1 { apps.iter().filter(|a| a.fits(&t) == Some(3)).map(|a| a.id.clone()).collect() } else { meant(&t, apps) };
            let ids = if ids.is_empty() && n == 1 { apart(&t, apps).unwrap_or_default() } else { ids };
            (!ids.is_empty()).then_some((n, ids))
        });
        match found {
            Some((n, ids)) => {
                out.ids.extend(ids);
                at += n;
            }
            None => {
                if !FILLERS.contains(&joined(words[at]).as_str()) {
                    out.unknown.push(words[at].into());
                }
                at += 1;
            }
        }
    }
    let mut seen = vec![];
    out.ids.retain(|i| {
        !seen.contains(i) && {
            seen.push(i.clone());
            true
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> Vec<Known> {
        let all = [
            ("code", "Visual Studio Code", r"C:\x\Code.exe"),
            ("chrome", "Google Chrome", r"C:\x\chrome.exe"),
            ("edge", "Microsoft Edge", r"C:\x\msedge.exe"),
            ("term", "Terminal", r"C:\x\WindowsTerminal.exe"),
            ("vs", "Visual Studio 2022", r"C:\x\devenv.exe"),
            ("spotify", "Spotify", r"C:\x\Spotify.exe"),
        ];
        all.map(|(id, name, exe)| Known::of(&Window { app: id.into(), name: name.into(), exe: exe.into(), ..Default::default() })).into()
    }
    #[test]
    fn apps_are_known_by_what_people_call_them() {
        for (typed, ids) in [
            ("vscode chrome terminal", vec!["code", "chrome", "term"]),
            ("VS Code, Chrome et terminal", vec!["code", "chrome", "term"]),
            ("visual studio code", vec!["code"]),
            ("visual studio", vec!["vs"]),
            ("vscodechrome", vec!["code", "chrome"]),
            ("chromeedgeterminal", vec!["chrome", "edge", "term"]),
            ("chorme", vec!["chrome"]),
            ("terminl spotfy", vec!["term", "spotify"]),
            ("navigateur", vec!["chrome", "edge"]),
            ("chrome chrome", vec!["chrome"]),
            ("", vec![]),
        ] {
            let c = choose(typed, &open());
            assert_eq!((c.ids.iter().map(String::as_str).collect::<Vec<_>>(), c.unknown.len()), (ids, 0), "{typed}");
        }
    }
    #[test]
    fn what_is_not_open_is_said() {
        let c = choose("chrome photoshop", &open());
        assert_eq!((c.ids, c.unknown), (vec!["chrome".to_string()], vec!["photoshop".to_string()]));
        assert!(choose("ab", &open()).ids.is_empty(), "two letters mean nothing");
    }
    #[test]
    fn one_slip_is_one() {
        assert_eq!([slips("chorme", "chrome"), slips("chrome", "chrome"), slips("chrme", "chrome"), slips("", "ab")], [1, 0, 1, 2]);
    }
}
