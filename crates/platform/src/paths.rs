//! Where a path really leads, and where files may go at all. What can be told from the text alone is in `core/paths.rs`.
use crate::apps::known_dir;
use crate::util::data_dir;
use smooth_core::paths::{norm, under, Unfit};
use smooth_core::tidying::{Rules, Stand};
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use windows::core::HSTRING;
use windows::Win32::Storage::FileSystem::GetDriveTypeW;
use windows::Win32::UI::Shell::*;

const REMOTE: u32 = 4;

/// The path with every link on the way followed, in the one form of `norm`. `Ok(None)`: there is no such thing. Nothing is opened on a
/// server, nor on a drive that leads to one: that could take a minute.
pub fn real(path: &str) -> Result<Option<String>, Unfit> {
    let path = norm(path)?;
    near(&path)?;
    let Ok(p) = std::fs::canonicalize(&path) else { return Ok(None) };
    let p = norm(&p.to_string_lossy())?;
    near(&p)?;
    Ok(Some(p))
}
fn near(path: &str) -> Result<(), Unfit> {
    if unsafe { GetDriveTypeW(&HSTRING::from(&path[..3])) } == REMOTE {
        return Err(Unfit::Network);
    }
    Ok(())
}
/// Whether it is in the folder of Smooth, where the key and the conversations are.
pub fn ours(path: &str) -> bool {
    let dir = data_dir();
    let real = std::fs::canonicalize(&dir).ok().and_then(|d| norm(&d.to_string_lossy()).ok());
    [norm(&dir.to_string_lossy()).ok(), real].into_iter().flatten().any(|d| under(path, &d))
}

/// What may be done with files below these folders. The folders come back as they really are, without those that are nothing for this.
pub fn rules(roots: &[String]) -> Rules {
    const CLOSED: [&windows::core::GUID; 13] = [
        &FOLDERID_Startup,
        &FOLDERID_CommonStartup,
        &FOLDERID_StartMenu,
        &FOLDERID_CommonStartMenu,
        &FOLDERID_SendTo,
        &FOLDERID_RoamingAppData,
        &FOLDERID_LocalAppData,
        &FOLDERID_LocalAppDataLow,
        &FOLDERID_ProgramData,
        &FOLDERID_ProgramFiles,
        &FOLDERID_ProgramFilesX86,
        &FOLDERID_UserProgramFiles,
        &FOLDERID_Windows,
    ];
    let mut closed: Vec<std::path::PathBuf> = CLOSED.into_iter().filter_map(known_dir).collect();
    // A profile in there runs with every PowerShell.
    closed.extend(known_dir(&FOLDERID_Documents).into_iter().flat_map(|d| [d.join("PowerShell"), d.join("WindowsPowerShell")]));
    closed.push(data_dir());
    let text = |p: &Path| p.to_string_lossy().into_owned();
    let closed = closed.iter().flat_map(|p| [norm(&text(p)).ok(), std::fs::canonicalize(p).ok().and_then(|p| norm(&text(&p)).ok())]).flatten().collect();
    let mut rules = Rules { roots: vec![], closed };
    let roots = roots.iter().filter_map(|r| real(r).ok().flatten()).filter(|r| rules.open(r).is_ok() && Path::new(r).is_dir()).collect();
    rules.roots = roots;
    rules
}

/// Of a file itself, not of what a link leads to. `None` if it is no file.
pub fn stand(path: &str) -> Option<Stand> {
    let m = std::fs::symlink_metadata(path).ok().filter(|m| m.is_file())?;
    Some(Stand { size: m.len(), changed: m.last_write_time() })
}
/// Seconds since 1970 for a time as Windows counts it, in local time.
pub(crate) fn local(ticks: u64) -> i64 {
    crate::util::to_local((ticks / 10_000_000) as i64 - 11_644_473_600)
}
/// Hidden, or of Windows itself.
pub(crate) fn hidden(attributes: u32) -> bool {
    attributes & 6 != 0
}
/// The content is somewhere else and would be fetched.
pub(crate) fn away(attributes: u32) -> bool {
    const OFFLINE: u32 = 0x1000;
    const ON_OPEN: u32 = 0x4_0000;
    const ON_READ: u32 = 0x40_0000;
    attributes & (OFFLINE | ON_OPEN | ON_READ) != 0
}

/// A folder for a test. Not where others put theirs: nothing may be tidied there.
#[cfg(test)]
pub(crate) fn scratch(name: &str) -> String {
    let dir = std::env::current_exe().unwrap().parent().unwrap().join(format!("smooth-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    real(&dir.to_string_lossy()).unwrap().unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::paths::join;

    #[test]
    fn links_are_followed_and_what_starts_things_is_closed() {
        let dir = scratch("paths");
        std::fs::create_dir(join(&dir, "a")).unwrap();
        assert_eq!(real(&join(&dir, r"a\..\A")), Ok(Some(join(&dir, "a"))), "the letters are those of the disk");
        assert_eq!(real(&join(&dir, "none")), Ok(None));
        let link = join(&dir, "link");
        let windows = std::env::var("SystemRoot").unwrap();
        let made = std::process::Command::new("cmd").args(["/c", "mklink", "/J", &link, &windows]).status().unwrap();
        assert!(made.success());
        let r = rules(&[dir.clone(), link.clone(), windows, std::env::temp_dir().to_string_lossy().into_owned()]);
        assert_eq!(r.roots, std::slice::from_ref(&dir));
        assert!(r.allow(&real(&link).unwrap().unwrap()).is_err());
        let _ = std::fs::remove_dir(link);
        let _ = std::fs::remove_dir_all(dir);
    }
}
