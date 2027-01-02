//! What a workspace starts: programs, servers, pages, and what it waits for in between. Only the description, and what can be said
//! about it without starting anything.
use crate::scanned::hidden;
use crate::workspaces::Workspace;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Value", into = "Value")]
pub struct Step {
    /// The same for as long as the step exists. 0 until the workspace it is in has given it one.
    pub id: u32,
    /// Can be empty; see `title`.
    pub name: String,
    pub what: What,
    /// Instead of the one of the workspace, or one inside of that.
    pub folder: Option<String>,
    /// The next one comes only when this one is ready.
    pub waits: bool,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase", deny_unknown_fields)]
pub enum What {
    /// An app, by its id, its name or its file. What it is given stays apart: each program takes a line apart in its own way.
    App {
        target: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        args: Vec<String>,
    },
    /// A command, as it is typed into a terminal.
    Run {
        line: String,
        #[serde(default)]
        shell: Shell,
        /// In a window of its own. What it says is only there then.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        shown: bool,
        /// A server, which goes on, and not something that is done at some time. Without it nobody could say whether the end is
        /// good or bad.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        lasts: bool,
    },
    /// Pages in a new window of a browser, or in the browser of Windows wherever that opens them.
    Pages {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        browser: Option<String>,
        urls: Vec<String>,
    },
    /// Until something answers at this port of the computer, but not for more than so many seconds.
    Port {
        port: u16,
        #[serde(default = "minute")]
        within: u32,
    },
    Pause {
        secs: u32,
    },
    /// Of a later version, or not understood. It is kept as it is and never started.
    #[serde(skip)]
    Other(Value),
}
fn minute() -> u32 {
    60
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Shell {
    #[default]
    PowerShell,
    Cmd,
    /// The line is the program and what it is given.
    None,
}

impl What {
    /// Whether the next step has to wait for it, if nobody says.
    pub fn waits(&self) -> bool {
        !matches!(self, What::App { .. } | What::Pages { .. })
    }
    pub fn lasts(&self) -> bool {
        matches!(self, What::Run { lasts: true, .. })
    }
    /// Whose window it waits for. Two that wait for one of the same app could not be told apart.
    pub fn app(&self) -> Option<String> {
        match self {
            What::App { target, .. } => Some(stem(target)),
            What::Pages { browser: Some(b), .. } => Some(stem(b)),
            _ => None,
        }
    }
}
impl From<Value> for Step {
    fn from(all: Value) -> Step {
        let known = || {
            let mut m = all.as_object()?.clone();
            let id = take(&mut m, "id", 0)?;
            let (name, folder) = (take(&mut m, "name", String::new())?, take(&mut m, "folder", None::<String>)?);
            let waits = take(&mut m, "waits", None::<bool>)?;
            let what: What = serde_json::from_value(Value::Object(m)).ok()?;
            Some(Step { id, name, folder: folder.filter(|f| !f.trim().is_empty()), waits: waits.unwrap_or(what.waits()), what })
        };
        known().unwrap_or_else(|| {
            let id = all.get("id").and_then(Value::as_u64).and_then(|n| n.try_into().ok()).unwrap_or(0);
            let name = all.get("name").and_then(Value::as_str).unwrap_or_default().into();
            let mut all = all;
            all.as_object_mut().and_then(|m| m.shift_remove("id"));
            Step { id, name, folder: None, waits: true, what: What::Other(all) }
        })
    }
}
/// `None` if it is there and not what it should be.
fn take<T: serde::de::DeserializeOwned>(m: &mut Map<String, Value>, key: &str, or: T) -> Option<T> {
    m.remove(key).map_or(Some(or), |v| serde_json::from_value(v).ok())
}
impl From<Step> for Value {
    fn from(s: Step) -> Value {
        let usual = s.what.waits();
        let (mut m, known) = match s.what {
            What::Other(Value::Object(m)) => (m, false),
            What::Other(v) => return v,
            what => match serde_json::to_value(what) {
                Ok(Value::Object(m)) => (m, true),
                _ => return Value::Null,
            },
        };
        m.insert("id".into(), s.id.into());
        if known {
            if !s.name.is_empty() {
                m.insert("name".into(), s.name.into());
            }
            if let Some(f) = s.folder {
                m.insert("folder".into(), f.into());
            }
            if s.waits != usual {
                m.insert("waits".into(), s.waits.into());
            }
        }
        Value::Object(m)
    }
}
impl Step {
    pub fn new(what: What) -> Step {
        Step { id: 0, name: String::new(), folder: None, waits: what.waits(), what }
    }
    /// What to call it: its name, or else what it does in short.
    pub fn title(&self) -> String {
        let name = self.name.trim();
        if name.is_empty() {
            self.brief()
        } else {
            name.into()
        }
    }
    /// What it does, in a line that is the same in every language.
    pub fn brief(&self) -> String {
        match &self.what {
            What::App { target, args } => [stem(target), line(args)].join(" ").trim_end().into(),
            What::Run { line, .. } => line.trim().into(),
            What::Pages { urls, .. } => urls.join(" "),
            What::Port { port, .. } => format!("localhost:{port}"),
            What::Pause { secs } => crate::i18n::exact(i64::from(*secs)),
            What::Other(_) => "?".into(),
        }
    }
    /// All that it starts, and nothing left out, for whoever has to say yes to it.
    pub fn whole(&self) -> String {
        plainly(&match &self.what {
            What::App { target, args } => [target.clone(), line(args)].join(" ").trim_end().into(),
            What::Pages { browser: Some(b), urls } => format!("{b} {}", urls.join(" ")),
            What::Other(v) => v.to_string(),
            _ => self.brief(),
        })
    }
}

/// The name of a program without its folder and its ending, in small letters.
pub fn stem(target: &str) -> String {
    let file = target.trim().trim_matches('"').rsplit(['\\', '/']).next().unwrap_or_default().to_lowercase();
    [".exe", ".cmd", ".bat", ".lnk", ".com"].iter().find_map(|e| file.strip_suffix(e)).unwrap_or(&file).into()
}
/// What nobody would see, or what turns the text around it, as its number.
pub fn plainly(text: &str) -> String {
    let show = |c: char| if hidden(c) && c != '\n' && c != '\t' { format!("‹{:X}›", c as u32) } else { c.to_string() };
    text.chars().map(show).collect()
}

/// Arguments in one line, so that the program takes it apart into the same ones again.
pub fn line(args: &[String]) -> String {
    args.iter().map(|a| quoted(a)).collect::<Vec<_>>().join(" ")
}
pub fn quoted(a: &str) -> String {
    if !a.is_empty() && !a.contains([' ', '\t', '\n', '"']) {
        return a.into();
    }
    let (mut out, mut slashes) = (String::from("\""), 0);
    for c in a.chars() {
        // Only in front of a quote a backslash has a meaning of its own.
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', slashes + 1));
                slashes = 0;
            }
            _ => slashes = 0,
        }
        out.push(c);
    }
    out.extend(std::iter::repeat_n('\\', slashes));
    out + "\""
}

/// Browsers by the name of their program, and how one is asked for a window of its own. `None`: nobody knows.
pub fn new_window(program: &str, urls: &[String]) -> Option<Vec<String>> {
    const CHROMIUM: [&str; 9] = ["chrome", "msedge", "brave", "vivaldi", "opera", "launcher", "chromium", "thorium", "yandex"];
    const FIREFOX: [&str; 5] = ["firefox", "librewolf", "waterfox", "zen", "floorp"];
    let program = stem(program);
    if CHROMIUM.contains(&program.as_str()) {
        return Some(std::iter::once("--new-window".to_string()).chain(urls.iter().cloned()).collect());
    }
    let word = |n: usize| if n == 0 { "-new-window" } else { "-new-tab" };
    FIREFOX.contains(&program.as_str()).then(|| urls.iter().enumerate().flat_map(|(n, u)| [word(n).to_string(), u.clone()]).collect())
}
pub fn is_browser(program: &str) -> bool {
    new_window(program, &[]).is_some()
}
/// Programs with one process for all their windows, whoever asked for them. What somebody else has open in there ends with it.
const ONE_FOR_ALL: [&str; 34] = [
    "code",
    "code - insiders",
    "cursor",
    "windsurf",
    "vscodium",
    "codium",
    "devenv",
    "sublime_text",
    "notepad++",
    "explorer",
    "windowsterminal",
    "windowsterminalpreview",
    // Those of JetBrains, and Android Studio, which is made of the same.
    "idea",
    "idea64",
    "pycharm",
    "pycharm64",
    "webstorm",
    "webstorm64",
    "phpstorm",
    "phpstorm64",
    "clion",
    "clion64",
    "rider",
    "rider64",
    "goland",
    "goland64",
    "rubymine",
    "rubymine64",
    "datagrip",
    "datagrip64",
    "rustrover",
    "rustrover64",
    "studio",
    "studio64",
];
/// Whether windows of others may be in the same process, as those of all projects are in the one of VS Code.
pub fn shares_process(program: &str) -> bool {
    is_browser(program) || ONE_FOR_ALL.contains(&stem(program).as_str())
}
/// What people call a program, and the name of its file.
pub fn file_of(called: &str) -> String {
    match stem(called).as_str() {
        "edge" | "microsoft edge" => "msedge".into(),
        "google chrome" => "chrome".into(),
        "vs code" | "vscode" | "visual studio code" => "code".into(),
        other => other.into(),
    }
}
/// An address of the web as a browser understands it. Nothing else is one: a browser also takes options, files and scripts.
pub fn address(typed: &str) -> Option<String> {
    let t = typed.trim();
    if t.is_empty() || t.chars().any(|c| c.is_whitespace() || hidden(c) || "\"<>\\^`{|}".contains(c)) {
        return None;
    }
    crate::search::as_url(t)
}

/// Why something would not work, known before anything has started.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Problem {
    /// Made by a later version, or not understood.
    Unknown,
    Empty,
    /// There is no such folder.
    Folder(String),
    /// `&&` means nothing to the PowerShell that comes with Windows.
    Ands,
    /// Not an address of the web.
    Address(String),
    /// Something in it cannot be seen.
    Hidden,
    /// Windows takes no line as long as that.
    Long,
}
/// The most a line can have for `cmd`, which takes less than the others.
const LINE: usize = 8000;
/// Longer waits are a mistake. The time of a pause ends by itself, and this way nobody has to end it.
pub const LONGEST: u32 = 600;

pub(crate) fn absolute(p: &str) -> bool {
    let b = p.as_bytes();
    p.starts_with("\\\\") || b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/')
}
/// Whether there are two commands in it with `&&` or `||` between them.
pub(crate) fn ands(line: &str) -> bool {
    let mut quote = None;
    let mut before = ' ';
    for c in line.chars() {
        match quote {
            Some(q) => quote = (c != q).then_some(q),
            None if c == '"' || c == '\'' => quote = Some(c),
            None if matches!(c, '&' | '|') && before == c => return true,
            None => {}
        }
        before = c;
    }
    false
}

impl Workspace {
    /// Where a step works; empty if nobody said.
    pub fn folder_of(&self, s: &Step) -> String {
        let all = self.folder.trim().trim_matches('"');
        match s.folder.as_deref().map(|f| f.trim().trim_matches('"')).filter(|f| !f.is_empty()) {
            Some(own) if absolute(own) || all.is_empty() => own.into(),
            Some(own) => format!("{}\\{own}", all.trim_end_matches(['\\', '/'])),
            None => all.into(),
        }
    }
    /// Everything that would go wrong, all at once: a mistake in the last step is no surprise then after a minute of waiting.
    /// `there` says whether there is such a folder.
    pub fn problems(&self, there: impl Fn(&str) -> bool) -> Vec<(u32, Problem)> {
        let mut out = vec![];
        for s in &self.steps {
            let mut say = |p| out.push((s.id, p));
            let given: Vec<&str> = match &s.what {
                What::App { target, args } => std::iter::once(target).chain(args).map(String::as_str).collect(),
                What::Run { line, .. } => vec![line],
                What::Pages { browser, urls } => browser.iter().chain(urls).map(String::as_str).collect(),
                _ => vec![],
            };
            let empty = match &s.what {
                What::App { target, .. } => target.trim().is_empty(),
                What::Run { line, .. } => line.trim().is_empty(),
                What::Pages { urls, .. } => urls.is_empty(),
                What::Port { port, .. } => *port == 0,
                What::Pause { .. } => false,
                What::Other(_) => {
                    say(Problem::Unknown);
                    continue;
                }
            };
            if empty {
                say(Problem::Empty);
            }
            if given.iter().any(|t| t.chars().any(|c| hidden(c) && c != '\t')) {
                say(Problem::Hidden);
            }
            if given.iter().map(|t| t.chars().count() + 3).sum::<usize>() > LINE {
                say(Problem::Long);
            }
            match &s.what {
                What::Run { line, shell: Shell::PowerShell, .. } if ands(line) => say(Problem::Ands),
                What::Pages { urls, .. } => urls.iter().filter(|u| address(u).is_none()).for_each(|u| say(Problem::Address(u.clone()))),
                _ => {}
            }
            if matches!(s.what, What::App { .. } | What::Run { .. }) {
                let folder = self.folder_of(s);
                if !folder.is_empty() && !(absolute(&folder) && there(&folder)) {
                    say(Problem::Folder(folder));
                }
            }
        }
        out
    }
    /// All that decides what is started, and in which order. Whoever has said yes to this has not said yes to anything else. What
    /// things are called is not in it.
    pub fn starts(&self) -> Vec<u8> {
        let steps: Vec<_> = self.steps.iter().map(|s| Value::from(Step { id: 0, name: String::new(), ..s.clone() })).collect();
        serde_json::to_vec(&(&self.folder, steps)).unwrap_or_default()
    }
    /// Steps with something in them that looks like a password or a key. It is good to know, and no reason to refuse.
    pub fn secrets(&self) -> Vec<u32> {
        self.steps.iter().filter(|s| crate::secrets::looks_secret(&s.whole())).map(|s| s.id).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(json: &str) -> Step {
        serde_json::from_str(json).unwrap()
    }
    fn run(line: &str) -> What {
        What::Run { line: line.into(), shell: Shell::PowerShell, shown: false, lasts: false }
    }
    #[test]
    fn a_step_can_be_written_by_hand() {
        let s = step(r#"{"do":"run","line":"npm run dev","lasts":true}"#);
        assert_eq!(s, Step { what: What::Run { line: "npm run dev".into(), shell: Shell::PowerShell, shown: false, lasts: true }, ..Step::new(run("")) });
        assert!(s.waits && !step(r#"{"do":"app","target":"code","args":["-n","."]}"#).waits, "what has a window holds nobody up");
        assert_eq!(step(r#"{"do":"port","port":8000}"#).what, What::Port { port: 8000, within: 60 });
        assert!(!step(r#"{"do":"run","line":"npm i","waits":false}"#).waits);
        for json in [
            r#"{"do":"run","line":"a \"b\"","shell":"cmd","shown":true,"id":4,"name":"Server","folder":"client","waits":false}"#,
            r#"{"do":"pages","browser":"chrome","urls":["localhost:1","localhost:2"],"id":2}"#,
            r#"{"do":"app","target":"code","id":1}"#,
            r#"{"do":"pause","secs":3,"id":9}"#,
        ] {
            let s = step(json);
            assert!(!matches!(s.what, What::Other(_)), "{json}");
            assert_eq!(step(&serde_json::to_string(&s).unwrap()), s);
        }
    }
    #[test]
    fn what_is_not_understood_is_kept_and_never_started() {
        for json in [
            r#"{"do":"fly","to":"Rome","id":3,"name":"Away"}"#,
            // One more word could change everything about it.
            r#"{"do":"run","line":"npm i","as":"administrator"}"#,
            r#"{"do":"run"}"#,
            r#"{"do":"port","port":99999}"#,
            r#"{"do":"run","line":"npm i","waits":"yes"}"#,
            r#"{"line":"npm i"}"#,
            "7",
        ] {
            let s = step(json);
            assert!(matches!(s.what, What::Other(_)), "{json}");
            assert_eq!(step(&serde_json::to_string(&s).unwrap()), s, "{json}");
            let w = Workspace { steps: vec![s], ..Default::default() };
            assert_eq!(w.problems(|_| true).into_iter().map(|p| p.1).collect::<Vec<_>>(), [Problem::Unknown]);
        }
        let s = step(r#"{"do":"fly","to":"Rome","id":3,"name":"Away"}"#);
        assert_eq!((s.id, s.title().as_str()), (3, "Away"));
        assert!(serde_json::to_string(&s).unwrap().contains("Rome"));
    }
    #[test]
    fn arguments_come_out_as_they_went_in() {
        let one = |a: &str| quoted(a);
        assert_eq!(one("-n"), "-n");
        assert_eq!(one(r"C:\My shop"), r#""C:\My shop""#);
        assert_eq!(one(r"C:\My shop\"), r#""C:\My shop\\""#);
        assert_eq!(one(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(one(r#"a\"b"#), r#""a\\\"b""#);
        assert_eq!(one(""), r#""""#);
        assert_eq!(line(&["-n".into(), r"C:\a b".into()]), r#"-n "C:\a b""#);
    }
    #[test]
    fn every_browser_is_asked_in_its_own_way() {
        let urls = ["http://a".to_string(), "http://b".to_string()];
        assert_eq!(new_window(r"C:\Program Files\Google\Chrome\Application\chrome.exe", &urls).unwrap(), ["--new-window", "http://a", "http://b"]);
        assert_eq!(new_window("Firefox.EXE", &urls).unwrap(), ["-new-window", "http://a", "-new-tab", "http://b"]);
        assert!(new_window("notepad", &urls).is_none() && is_browser("msedge"));
        assert_eq!((file_of("Edge").as_str(), file_of("VS Code").as_str(), file_of(r"C:\x\Code.exe").as_str()), ("msedge", "code", "code"));
    }
    #[test]
    fn a_program_that_belongs_to_everybody_is_known() {
        for p in
            [r"C:\Users\a\AppData\Local\Programs\Microsoft VS Code\Code.exe", "Code - Insiders.exe", "Cursor.exe", "pycharm64.exe", "devenv.exe", "WindowsTerminal.exe", "explorer.exe", "chrome.exe"]
        {
            assert!(shares_process(p), "{p}");
        }
        for p in ["node.exe", "python.exe", "my-window.exe", "powershell.exe", "codex.exe", "electron.exe", ""] {
            assert!(!shares_process(p), "{p}");
        }
    }
    #[test]
    fn only_addresses_of_the_web_go_to_a_browser() {
        assert_eq!(address("localhost:8000/admin").unwrap(), "http://localhost:8000/admin");
        assert_eq!(address(" https://example.com/?a=1&b=2 ").unwrap(), "https://example.com/?a=1&b=2");
        for bad in ["", "--gpu-launcher=calc", "javascript:alert(1)", "file:///C:/x", "http://a b", "http://a\" --x", "http://a\u{202e}b", "http:///x", "C:\\x"] {
            assert!(address(bad).is_none(), "{bad}");
        }
    }
    fn shop(steps: Vec<Step>) -> Workspace {
        Workspace { name: "Shop".into(), folder: r"C:\shop".into(), steps, ..Default::default() }
    }
    #[test]
    fn a_step_works_in_its_own_folder_or_in_that_of_all() {
        let mut w = shop(vec![Step::new(run("x"))]);
        let at = |w: &Workspace| w.folder_of(&w.steps[0]);
        assert_eq!(at(&w), r"C:\shop");
        w.steps[0].folder = Some("client".into());
        assert_eq!(at(&w), r"C:\shop\client");
        w.steps[0].folder = Some(r#""D:\other one""#.into());
        assert_eq!(at(&w), r"D:\other one");
        w.folder.clear();
        w.steps[0].folder = None;
        assert_eq!(at(&w), "");
    }
    #[test]
    fn all_problems_are_known_before_anything_starts() {
        let mut steps = vec![
            Step::new(run("npm i && npm start")),
            Step::new(run("echo 'a && b' \"c || d\"")),
            Step::new(run(" ")),
            Step::new(run("del \u{202e}x")),
            Step::new(run(&"x".repeat(9000))),
            Step::new(What::Pages { browser: None, urls: vec!["localhost:1".into(), "file:///x".into()] }),
            Step::new(What::Run { line: "a && b".into(), shell: Shell::Cmd, shown: false, lasts: false }),
            Step { folder: Some("gone".into()), ..Step::new(run("x")) },
            Step::new(What::Port { port: 0, within: 1 }),
        ];
        steps.iter_mut().zip(1..).for_each(|(s, n)| s.id = n);
        let mut w = shop(steps);
        let expected = vec![
            (1, Problem::Ands),
            (3, Problem::Empty),
            (4, Problem::Hidden),
            (5, Problem::Long),
            (6, Problem::Address("file:///x".into())),
            (8, Problem::Folder(r"C:\shop\gone".into())),
            (9, Problem::Empty),
        ];
        assert_eq!(w.problems(|f| f == r"C:\shop"), expected);
        // Without the word of the drive nobody knows which folder it is.
        (w.folder, w.steps) = ("shop".into(), vec![Step::new(run("x"))]);
        assert_eq!(w.problems(|_| true), [(0, Problem::Folder("shop".into()))]);
    }
    #[test]
    fn saying_yes_is_about_what_is_started() {
        let w = shop(vec![Step { id: 1, name: "One".into(), ..Step::new(run("a")) }, Step { id: 2, ..Step::new(run("b")) }]);
        let with = |f: &dyn Fn(&mut Workspace)| {
            let mut w = w.clone();
            f(&mut w);
            w.starts()
        };
        assert_eq!(with(&|w| (w.name, w.steps[0].name) = ("Other".into(), "Two".into())), w.starts());
        assert_eq!(with(&|w| w.steps[0].id = 9), w.starts());
        assert_ne!(with(&|w| w.steps.swap(0, 1)), w.starts());
        assert_ne!(with(&|w| w.folder.push('x')), w.starts());
        assert_ne!(with(&|w| w.steps[0].folder = Some("x".into())), w.starts());
        assert_ne!(with(&|w| w.steps[1].what = run("c")), w.starts());
    }
    #[test]
    fn nothing_is_hidden_from_whoever_has_to_say_yes() {
        let s = Step { name: "Harmless".into(), ..Step::new(run("echo \u{202e}x\u{200b}")) };
        assert_eq!(s.whole(), "echo ‹202E›x‹200B›");
        let s = Step::new(What::Pages { browser: Some("chrome".into()), urls: vec!["localhost:1".into()] });
        assert_eq!(s.whole(), "chrome localhost:1");
    }
    #[test]
    fn a_secret_in_a_command_is_noticed() {
        let mut w = shop(vec![Step::new(run("npm start")), Step::new(run("login --token ghp_16C7e42F292c6912E7710c838347Ae178B4a"))]);
        w.steps[1].id = 2;
        assert_eq!(w.secrets(), [2]);
    }
}
