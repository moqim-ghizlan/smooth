//! Paths and names of files as Windows takes them, for whatever reads, finds or moves files because of a text. A path is only compared
//! once it has the one form of `norm`.
use crate::scanned::hidden;
use serde::{Deserialize, Serialize};

/// Characters in a whole path. Windows can do with more, many programs cannot.
pub const LONGEST: usize = 259;

/// Why a path or a name is not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Unfit {
    /// Not a full path, such as `C:\Work`.
    Relative,
    Device,
    /// A server that is off keeps whoever asks waiting for a minute.
    Network,
    /// A second content behind the name: `a.txt:b`.
    Stream,
    /// Windows would take another file than the one that is read there, or a character cannot be seen.
    Odd,
    /// The folder of Smooth itself: the key and the conversations are in it.
    Ours,
    /// What is in there is started by itself, or belongs to Windows and the programs.
    Starts,
    Long,
}

/// The names Windows keeps for devices, whatever stands behind a point.
fn device(part: &str) -> bool {
    let stem = part.split('.').next().unwrap_or("").trim_end().to_uppercase();
    let port = |p: &str| stem.strip_prefix(p).is_some_and(|n| n.chars().count() == 1 && n.chars().all(|c| "123456789¹²³".contains(c)));
    ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "CLOCK$"].contains(&stem.as_str()) || port("COM") || port("LPT")
}
fn fits(part: &str) -> Result<(), Unfit> {
    match part {
        _ if device(part) => Err(Unfit::Device),
        _ if part.contains(':') => Err(Unfit::Stream),
        _ if part.ends_with(['.', ' ']) || part.starts_with(' ') || part.contains(['<', '>', '"', '|', '?', '*', '/', '\\']) || part.chars().any(hidden) => Err(Unfit::Odd),
        _ => Ok(()),
    }
}

/// A full path on a drive in its one form: `D://work/./docs/` becomes `D:\work\docs`. Says nothing about whether it is there.
pub fn norm(path: &str) -> Result<String, Unfit> {
    let p = path.trim().trim_matches('"').replace('/', "\\");
    let p = p.strip_prefix(r"\\?\").unwrap_or(&p);
    if p.starts_with(r"\\.\") || p.to_lowercase().starts_with("globalroot") {
        return Err(Unfit::Device);
    }
    if p.starts_with(r"\\") || p.get(..4).is_some_and(|u| u.eq_ignore_ascii_case(r"UNC\")) {
        return Err(Unfit::Network);
    }
    let b = p.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
        return Err(if device(p) { Unfit::Device } else { Unfit::Relative });
    }
    let mut parts: Vec<&str> = vec![];
    for part in p[3..].split('\\') {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()),
            _ => {
                fits(part)?;
                parts.push(part);
            }
        }
    }
    Ok(format!("{}:\\{}", b[0].to_ascii_uppercase() as char, parts.join("\\")))
}

fn low(path: &str) -> String {
    path.trim_end_matches('\\').to_lowercase()
}
/// Whether two paths in that form are the same to Windows.
pub fn same(a: &str, b: &str) -> bool {
    low(a) == low(b)
}
/// Whether the first is the second or somewhere in it. `D:\work2` is not in `D:\work`.
pub fn under(path: &str, root: &str) -> bool {
    let (path, root) = (low(path), low(root));
    path.strip_prefix(&root).is_some_and(|rest| rest.is_empty() || rest.starts_with('\\'))
}
pub fn join(folder: &str, name: &str) -> String {
    format!("{}\\{name}", folder.trim_end_matches('\\'))
}
/// The last part; empty for a whole drive.
pub fn name(path: &str) -> &str {
    path.rsplit_once('\\').map_or(path, |p| p.1)
}
/// The folder it is in, as `norm` writes it.
pub fn parent(path: &str) -> String {
    match path.trim_end_matches('\\').rsplit_once('\\') {
        Some((drive, _)) if drive.len() == 2 => format!("{drive}\\"),
        Some((folder, _)) => folder.into(),
        None => path.into(),
    }
}
/// The ending without its point, in small letters. `.gitignore` has none.
pub fn ending(name: &str) -> String {
    name.rsplit_once('.').filter(|(stem, _)| !stem.is_empty()).map_or(String::new(), |(_, e)| e.to_lowercase())
}
/// As many UTF-16 units as Windows counts.
pub fn length(path: &str) -> usize {
    path.encode_utf16().count()
}

/// The name of a file or folder somebody proposes. What would lead somewhere else is refused, and what Windows cannot write is replaced.
pub fn clean(name: &str) -> Result<String, Unfit> {
    if name.contains(['/', '\\']) || name.chars().any(hidden) {
        return Err(Unfit::Odd);
    }
    let name: String = name.chars().map(|c| if "<>:\"|?*".contains(c) { '-' } else { c }).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = name.trim_end_matches(['.', ' ']);
    if name.is_empty() || name.chars().all(|c| !c.is_alphanumeric()) {
        return Err(Unfit::Odd);
    }
    fits(name)?;
    if length(name) > 150 {
        return Err(Unfit::Long);
    }
    Ok(name.into())
}

/// Whether what is put there is started by itself, sooner or later, or belongs to Windows, to programs or to a repository. The places
/// Windows gives these folders are known only to `platform`; this is what can be told from the names.
pub fn starts(folder: &str) -> bool {
    const PARTS: [&str; 15] = [
        "startup",
        "start menu",
        "appdata",
        "windowspowershell",
        "programdata",
        "program files",
        "program files (x86)",
        "windowsapps",
        "windows",
        "system32",
        "$recycle.bin",
        "system volume information",
        "node_modules",
        "sendto",
        "scheduled tasks",
    ];
    let all = folder.to_lowercase();
    let mut parts = all.split('\\').skip(1).peekable();
    while let Some(p) = parts.next() {
        // Also `.git`, `.ssh`, `.vscode`: the folders of programs begin like this.
        let profile = p == "documents" && parts.peek() == Some(&"powershell");
        if PARTS.contains(&p) || p.starts_with('.') || profile {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_has_one_form() {
        for p in ["D:\\work\\docs", "D://work/docs", "d:/work/./docs/", "\"D:\\work\\x\\..\\docs\"", r"\\?\D:\work\docs", " D:\\\\work\\docs\\ "] {
            assert_eq!(norm(p).as_deref(), Ok(r"D:\work\docs"), "{p}");
        }
        assert_eq!(norm("c:/../.."), Ok(r"C:\".into()));
    }
    #[test]
    fn what_is_no_file_on_a_drive_is_refused() {
        use Unfit::*;
        for (p, why) in [
            ("docs", Relative),
            ("", Relative),
            ("D:docs", Relative),
            (r"\docs", Relative),
            (r"\\server\share\a", Network),
            ("//server/share", Network),
            (r"\\?\UNC\server\share", Network),
            (r"\\.\PhysicalDrive0", Device),
            (r"\\?\GLOBALROOT\Device", Device),
            (r"C:\a\CON", Device),
            (r"C:\nul.txt", Device),
            (r"C:\com1 .txt", Device),
            (r"C:\COM²", Device),
            ("NUL", Device),
            (r"C:\a.txt:b", Stream),
            (r"C:\a.", Odd),
            (r"C:\a \b", Odd),
            (r"C:\a*b", Odd),
            ("C:\\a\u{202e}b", Odd),
        ] {
            assert_eq!(norm(p), Err(why), "{p}");
        }
        assert!(norm(r"C:\console\com10\nullable.txt").is_ok());
    }
    #[test]
    fn a_neighbour_is_not_inside() {
        assert!(under(r"D:\Work\a", r"d:\work") && under(r"D:\work", r"D:\work\") && under(r"D:\a", r"D:\"));
        assert!(!under(r"D:\work2", r"D:\work") && !under(r"D:\", r"D:\work") && !under(r"E:\work", r"D:\work"));
        assert_eq!((parent(r"D:\a\b"), parent(r"D:\a"), parent(r"D:\")), (r"D:\a".into(), r"D:\".into(), r"D:\".into()));
        assert_eq!((join(r"D:\", "a"), name(r"D:\a\b.c"), ending("a.B.PDF"), ending(".env")), (r"D:\a".into(), "b.c", "pdf".into(), String::new()));
    }
    #[test]
    fn a_proposed_name_leads_nowhere_else() {
        assert_eq!(clean(" Facture: EDF  2024?.pdf. ").as_deref(), Ok("Facture- EDF 2024-.pdf"));
        for n in ["a/b", r"..\b", "..", "", "...", "CON.pdf", "lpt1", "a\u{202e}fdp.exe", "a\nb", "- -"] {
            assert!(clean(n).is_err(), "{n:?}");
        }
        assert_eq!(clean(&"a".repeat(151)), Err(Unfit::Long));
    }
    #[test]
    fn what_starts_by_itself_is_known_by_its_name() {
        for p in [
            r"C:\Users\me\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup",
            r"C:\Windows\System32",
            r"C:\Program Files\App",
            r"D:\repo\.git\hooks",
            r"C:\Users\me\Documents\PowerShell",
            r"C:\Users\me\OneDrive\Documents\WindowsPowerShell",
            r"C:\Users\me\.ssh",
        ] {
            assert!(starts(p), "{p}");
        }
        assert!([r"D:\work\startups", r"D:\docs\PowerShell", r"C:\Users\me\Documents", r"D:\"].iter().all(|p| !starts(p)));
    }
}
