//! Which window has come because a workspace asked for it. Whoever uses the computer opens windows too, and only ours are closed again:
//! that it is the same app and a moment later proves nothing. In doubt it is not ours.
use crate::steps::{is_browser, shares_process};

/// How the window of an app that was asked for can be told from others of that app.
#[derive(Clone, Debug, PartialEq)]
pub enum Sign {
    /// It was told to open a new one, whatever else it has open.
    New,
    /// It has this in its title, a folder or a file. An app that shows that already only brings that window to the front.
    Named(String),
    /// The app had none before. With one it may have shown that, or put into it what it was asked for.
    First,
    /// Nothing would prove it.
    Never,
}
/// What is known of it by now.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Found {
    /// That one of the new windows.
    One(usize),
    /// It may still come.
    NotYet,
    /// It cannot be told any more.
    Lost,
}

impl Sign {
    /// `program` is asked to open `args`, in that folder.
    pub fn of(program: &str, args: &[String], folder: &str) -> Sign {
        if is_browser(program) {
            return if args.iter().any(|a| matches!(a.as_str(), "--new-window" | "-new-window")) { Sign::New } else { Sign::First };
        }
        // Other programs say what they like in their title.
        let about = args.iter().rfind(|a| !a.is_empty() && !a.starts_with(['-', '/'])).filter(|_| shares_process(program));
        match about {
            Some(a) => name_of(a, folder).map_or(Sign::Never, Sign::Named),
            None => Sign::First,
        }
    }
    /// So many seconds are worth waiting for it. The less it proves, the less time there is for somebody to open one.
    pub fn wait(&self) -> u64 {
        match self {
            Sign::Named(_) => 10,
            _ => 5,
        }
    }
    /// With the titles of the windows the app had before, and of those that have come since.
    pub fn find(&self, before: &[String], new: &[&str]) -> Found {
        match (self, new) {
            (Sign::Never, _) => Found::Lost,
            (Sign::First, _) if !before.is_empty() => Found::Lost,
            (Sign::Named(n), _) if before.iter().any(|t| shows(t, n)) => Found::Lost,
            (_, []) => Found::NotYet,
            (Sign::Named(n), _) => {
                let mut all = (0..new.len()).filter(|i| shows(new[*i], n));
                match (all.next(), all.next()) {
                    (Some(one), None) => Found::One(one),
                    // Many get their title only after a while.
                    (None, _) => Found::NotYet,
                    _ => Found::Lost,
                }
            }
            (_, [_]) => Found::One(0),
            _ => Found::Lost,
        }
    }
}

/// What an editor calls a folder or a file. `None` if that takes more than the words.
fn name_of(path: &str, folder: &str) -> Option<String> {
    let last = |p: &str| p.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or_default().to_lowercase();
    let mut name = last(path);
    if name == "." {
        // Also at the end of a longer one, which nobody writes.
        name = if matches!(path, "." | ".\\" | "./") { last(folder) } else { String::new() };
    }
    // The name of a project is shown without its ending.
    let name = [".code-workspace", ".sublime-project", ".slnx", ".sln"].iter().find_map(|e| name.strip_suffix(e)).unwrap_or(&name);
    (!name.is_empty() && name != "." && name != ".." && !name.ends_with(':')).then(|| name.to_string())
}
/// Whether one of the parts of a title is that name: "main.rs - shop - Visual Studio Code", "main.rs (shop) - Sublime Text",
/// "shop [C:\shop] – main.rs". Not "shop-old", nor "my shop".
fn shows(title: &str, name: &str) -> bool {
    let title = title.to_lowercase().replace(['–', '—'], "-");
    title.split(" - ").any(|part| {
        let part = part.trim_matches(|c: char| c.is_whitespace() || "*●•".contains(c));
        let behind = part.strip_suffix(name).is_some_and(|p| p.is_empty() || p.ends_with('\\'));
        let before = part.strip_prefix(name).is_some_and(|p| p.starts_with(" (") || p.starts_with(" ["));
        behind || before || part.ends_with(&format!("({name})"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sign(program: &str, args: &[&str], folder: &str) -> Sign {
        Sign::of(program, &args.iter().map(|a| a.to_string()).collect::<Vec<_>>(), folder)
    }
    fn named(n: &str) -> Sign {
        Sign::Named(n.into())
    }

    #[test]
    fn a_window_somebody_opens_in_the_meantime_is_not_ours() {
        let s = sign("code", &[r"C:\shop"], "");
        let open = ["main.rs - shop - Visual Studio Code".to_string()];
        assert_eq!(s.find(&open, &["Visual Studio Code"]), Found::Lost, "the folder was open already, and Ctrl+Shift+N came after it");
        assert_eq!(s.find(&open, &["shop - Visual Studio Code"]), Found::Lost);
        let other = ["api - Visual Studio Code".to_string()];
        assert_eq!(s.find(&other, &["Visual Studio Code"]), Found::NotYet, "no name yet, and perhaps never");
        assert_eq!(s.find(&other, &["Visual Studio Code", "shop - Visual Studio Code"]), Found::One(1));
        assert_eq!(s.find(&other, &["a - shop - Visual Studio Code", "shop - Visual Studio Code"]), Found::Lost);
    }
    #[test]
    fn a_browser_has_to_be_told_to_open_a_new_one() {
        let before = ["News - Google Chrome".to_string()];
        let new = sign("chrome", &["--new-window", "http://localhost:3000"], "");
        assert_eq!((new.find(&before, &["Shop"]), new.find(&before, &["Shop", "New tab"]), new.find(&before, &[])), (Found::One(0), Found::Lost, Found::NotYet));
        assert_eq!(sign("firefox", &["-new-window", "http://localhost:3000"], ""), Sign::New);
        let tab = sign("chrome", &["http://localhost:3000"], "");
        assert_eq!((tab.find(&before, &["New tab"]), tab.find(&[], &["Shop"])), (Found::Lost, Found::One(0)));
    }
    #[test]
    fn any_other_app_must_have_had_none() {
        for s in [sign("notepad", &["--new-window", "a.txt"], ""), sign("code", &["-n"], r"C:\shop")] {
            assert_eq!(s, Sign::First);
            assert_eq!(s.find(&["b.txt".into()], &["a.txt"]), Found::Lost);
            assert_eq!((s.find(&[], &["a.txt"]), s.find(&[], &["a.txt", "b.txt"]), s.find(&[], &[])), (Found::One(0), Found::Lost, Found::NotYet));
        }
        assert!(named("shop").wait() > Sign::First.wait());
    }
    #[test]
    fn a_folder_is_known_by_its_name() {
        for (args, name) in [(vec!["-n", "."], "shop"), (vec![r"D:\Work\API\"], "api"), (vec!["client"], "client"), (vec![r"C:\a\Shop.sln"], "shop"), (vec![".", "readme.md"], "readme.md")] {
            assert_eq!(sign("Code.exe", &args, r"C:\Projects\Shop"), named(name), "{args:?}");
        }
        for args in [["."], [".."], [r"C:\"], [r"a\."]] {
            assert_eq!(sign("code", &args, ""), Sign::Never, "{args:?}");
        }
        assert_eq!(Sign::Never.find(&[], &["x"]), Found::Lost);
    }
    #[test]
    fn only_a_whole_part_of_a_title_is_a_name() {
        for t in [
            "shop",
            "● main.rs - Shop - Visual Studio Code",
            "shop (Workspace) - Visual Studio Code",
            r"main.rs (shop) - Sublime Text",
            "shop – main.rs",
            r"shop [C:\shop] - a",
            r"*C:\x\shop - Notepad++",
        ] {
            assert!(shows(t, "shop"), "{t}");
        }
        for t in ["", "shop-old - Visual Studio Code", "my shop - Visual Studio Code", "workshop - a", "shops - a", "Visual Studio Code"] {
            assert!(!shows(t, "shop"), "{t}");
        }
    }
}
