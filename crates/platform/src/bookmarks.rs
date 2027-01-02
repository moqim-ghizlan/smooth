//! Where the browsers of this account keep their bookmarks. Nothing else of theirs is looked at, and nothing is written.
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const BROWSERS: [&str; 3] = [r"Google\Chrome\User Data", r"Microsoft\Edge\User Data", r"BraveSoftware\Brave-Browser\User Data"];
/// Chrome keeps those of the account it is signed in with apart.
const FILES: [&str; 2] = ["Bookmarks", "AccountBookmarks"];
/// Nobody has that many.
const LARGEST: u64 = 32 << 20;

/// The files with bookmarks of every profile, and when they were last written.
pub fn files() -> Vec<(PathBuf, SystemTime)> {
    let Some(base) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else { return vec![] };
    BROWSERS.iter().flat_map(|b| of_profiles(&base.join(b))).collect()
}
/// Each folder right below is asked for the two files by name. Further down there are hundreds of thousands.
fn of_profiles(dir: &Path) -> Vec<(PathBuf, SystemTime)> {
    let mut profiles: Vec<PathBuf> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect();
    profiles.sort();
    let file = |p: PathBuf| {
        let m = std::fs::metadata(&p).ok()?;
        (m.is_file() && m.len() <= LARGEST).then_some(())?;
        Some((p, m.modified().ok()?))
    };
    profiles.iter().flat_map(|p| FILES.map(|f| p.join(f))).filter_map(file).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_profile_is_looked_at() {
        let dir = std::env::temp_dir().join(format!("smooth-bookmarks-{}", std::process::id()));
        for p in ["Default", "Profile 1", "Profile 2", "Cache/Deep"] {
            std::fs::create_dir_all(dir.join(p)).unwrap();
        }
        for f in ["Default/Bookmarks", "Default/Other", "Profile 1/Bookmarks", "Profile 1/AccountBookmarks", "Cache/Deep/Bookmarks", "Bookmarks"] {
            std::fs::write(dir.join(f), "{}").unwrap();
        }
        std::fs::File::create(dir.join("Profile 2/Bookmarks")).unwrap().set_len(LARGEST + 1).unwrap();
        let found: Vec<_> = of_profiles(&dir).into_iter().map(|f| f.0.strip_prefix(&dir).unwrap().to_path_buf()).collect();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(found, [r"Default\Bookmarks", r"Profile 1\Bookmarks", r"Profile 1\AccountBookmarks"].map(PathBuf::from));
        assert!(of_profiles(&dir).is_empty());
    }
}
