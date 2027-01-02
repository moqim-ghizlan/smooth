//! Reads a file the user has chosen for an AI. What may go out, and how much, is decided in `core/reading.rs`. All of this blocks.
mod filter;
pub use filter::print as print_text;

use crate::{ask, image, ocr, paths};
use smooth_core::paths::{name, Unfit};
use smooth_core::reading::*;
use smooth_core::{i18n, office};
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Instant;
use windows::core::Interface;
use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
use windows::Storage::Streams::{DataReader, IRandomAccessStream, InMemoryRandomAccessStream};
use windows::Win32::Globalization::{GetACP, MultiByteToWideChar, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
use windows::Win32::System::WinRT::{CreateRandomAccessStreamOverStream, BSOS_DEFAULT};
use windows::Win32::UI::Shell::SHCreateMemStream;

/// The longer side of a picture that goes out.
const SIDE: u32 = 1600;
/// Names a folder is looked through for, before it is only said that there are more.
const ENTRIES: usize = 5_000;

/// What is known without opening a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// Where it really is.
    pub path: String,
    pub name: String,
    pub sort: Sort,
    pub size: u64,
    /// The user has to agree to these first, or `read` refuses.
    pub warnings: Vec<Warning>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum No {
    Unfit(Unfit),
    Missing,
    Warned(Warning),
    Large,
    /// It wants a password.
    Locked,
    /// It is no text, and nothing else that can be read.
    Unknown,
    /// Windows has nothing here that could read it.
    NoReader,
    /// There are no words in it.
    Empty,
    Failed,
}
impl From<Unfit> for No {
    fn from(u: Unfit) -> No {
        No::Unfit(u)
    }
}
#[derive(Clone, Debug)]
pub enum Taken {
    Doc(Doc),
    /// As PNG, without the place where it was made.
    Picture(String, Vec<u8>),
}
/// A program that calls `print_text` with the path behind these arguments, so that what others have put into Windows to read files with
/// never runs in ours.
#[derive(Clone, Debug)]
pub struct Helper {
    pub program: PathBuf,
    pub argument: String,
}
pub struct Options<'a> {
    /// What the user has agreed to.
    pub agreed: &'a [Warning],
    /// In characters. `core` says how many as a rule: `reading::MOST`, or `ai::tidy::TEXT`.
    pub most: usize,
    /// `None`: a PDF is read by sight only, and what is of the time before not at all.
    pub helper: Option<&'a Helper>,
    pub stop: &'a AtomicBool,
}

pub fn look(path: &str) -> Result<Look, No> {
    // Before anything is asked of the disk.
    let named = smooth_core::paths::norm(path)?;
    let path = paths::real(path)?.ok_or(No::Missing)?;
    if paths::ours(&named) || paths::ours(&path) {
        return Err(Unfit::Ours.into());
    }
    let m = std::fs::metadata(&path).map_err(|_| No::Missing)?;
    let (name, low) = (name(&path).to_string(), name(&named));
    let sort = if m.is_dir() { Sort::Folder } else { sort(&name) };
    let mut warnings = vec![];
    if sort != Sort::Folder && (secret_name(&name) || secret_name(low)) {
        warnings.push(Warning::Secret);
    }
    if sort != Sort::Folder && paths::away(m.file_attributes()) {
        warnings.push(Warning::Cloud);
    }
    Ok(Look { name: if name.is_empty() { path.clone() } else { name }, size: if m.is_dir() { 0 } else { m.len() }, path, sort, warnings })
}

pub fn read(path: &str, o: &Options) -> Result<Taken, No> {
    let l = look(path)?;
    if let Some(w) = l.warnings.iter().find(|w| !o.agreed.contains(w)) {
        return Err(No::Warned(*w));
    }
    let until = Instant::now() + TIME;
    let goes_on = || !o.stop.load(Relaxed) && Instant::now() < until;
    let whole = |most: u64| if l.size > most { Err(No::Large) } else { bytes(&l.path, most, false).map(|b| b.0) };
    match l.sort {
        Sort::Folder => Ok(Taken::Doc(folder(&l))),
        Sort::Picture => {
            let p = image::decode(&whole(PICTURE)?, SIDE).map_err(|_| No::Failed)?;
            Ok(Taken::Picture(l.name, image::png(&p).map_err(|_| No::Failed)?))
        }
        Sort::Office => {
            let t = office::read(&l.name, &whole(DOCUMENT)?).ok_or(No::Failed)?;
            let d = doc(&l.name, &t.text, o.most);
            Ok(Taken::Doc(Doc { more: t.cut, ..d }))
        }
        Sort::Old => {
            let t = o.helper.and_then(|h| helped(h, &l.path, until)).ok_or(No::NoReader)?;
            Ok(Taken::Doc(doc(&l.name, &t, o.most)))
        }
        Sort::Pdf => {
            if l.size > DOCUMENT {
                return Err(No::Large);
            }
            // A page that was scanned has next to no text of its own.
            if let Some(t) = o.helper.and_then(|h| helped(h, &l.path, until)).filter(|t| t.chars().filter(|c| c.is_alphanumeric()).count() > 100) {
                return Ok(Taken::Doc(doc(&l.name, &t, o.most)));
            }
            pdf(&l, &whole(DOCUMENT)?, o.most, &goes_on).map(Taken::Doc)
        }
        Sort::Text => {
            let (b, cut) = bytes(&l.path, TEXT, l.name.to_lowercase().ends_with(".log"))?;
            let t = decode(&b, old).ok_or(No::Unknown)?;
            Ok(Taken::Doc(Doc { more: cut, ..doc(&l.name, &t, o.most) }))
        }
    }
}

/// So much of a file, and whether there is more: the beginning, or the end.
fn bytes(path: &str, most: u64, end: bool) -> Result<(Vec<u8>, bool), No> {
    let mut f = std::fs::File::open(path).map_err(|_| No::Failed)?;
    let size = f.metadata().map_err(|_| No::Failed)?.len();
    if end && size > most {
        // At an even place, or all letters of two bytes would be wrong.
        f.seek(SeekFrom::Start((size - most) & !1)).map_err(|_| No::Failed)?;
    }
    let mut b = vec![];
    f.take(most).read_to_end(&mut b).map_err(|_| No::Failed)?;
    Ok((b, size > most))
}
/// What was written before there was Unicode, in the way of this computer.
fn old(b: &[u8]) -> String {
    const WESTERN: u32 = 1252;
    const UTF8: u32 = 65001;
    unsafe {
        let page = Some(GetACP()).filter(|p| *p != UTF8).unwrap_or(WESTERN);
        let flags = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
        let mut w = vec![0u16; MultiByteToWideChar(page, flags, b, None).max(0) as usize];
        let n = if w.is_empty() { 0 } else { MultiByteToWideChar(page, flags, b, Some(&mut w)) };
        String::from_utf16_lossy(&w[..n.max(0) as usize])
    }
}

fn helped(h: &Helper, path: &str, until: Instant) -> Option<String> {
    let dir = h.program.parent().unwrap_or(Path::new("."));
    let mut out = String::new();
    let hear = |line: &str| {
        out.push_str(line);
        out.push('\n');
        ask::Next::Listen
    };
    // Half of the time is left for reading by sight.
    let time = until.saturating_duration_since(Instant::now()) / 2;
    let fine = ask::talk(&h.program, &[&h.argument, path], dir, time, None, hear).unwrap_or(false);
    (fine && !out.trim().is_empty()).then_some(out)
}

/// Every page is drawn by Windows and read from the picture, all on this computer.
fn pdf(l: &Look, file: &[u8], most: usize, goes_on: &dyn Fn() -> bool) -> Result<Doc, No> {
    let open = || -> windows::core::Result<PdfDocument> {
        let stream: IRandomAccessStream = unsafe {
            let s = SHCreateMemStream(Some(file)).ok_or(windows::core::Error::from(windows::Win32::Foundation::E_OUTOFMEMORY))?;
            CreateRandomAccessStreamOverStream(&s, BSOS_DEFAULT)?
        };
        PdfDocument::LoadFromStreamAsync(&stream)?.join()
    };
    // ERROR_WRONG_PASSWORD
    let d = open().map_err(|e| if e.code().0 as u32 == 0x8007_052b { No::Locked } else { No::Failed })?;
    if d.IsPasswordProtected().unwrap_or(false) {
        return Err(No::Locked);
    }
    if !ocr::ready() {
        return Err(No::NoReader);
    }
    let all = d.PageCount().map_err(|_| No::Failed)?;
    let (mut text, mut n) = (String::new(), 0);
    while n < all.min(PAGES) && goes_on() && text.chars().count() <= most {
        // One page nobody can read is not the end of the others.
        if let Ok(lines) = page(&d, n) {
            text += &format!("[{}]\n{}\n\n", n + 1, lines.join("\n"));
        }
        n += 1;
    }
    if !text.lines().any(|l| !l.is_empty() && !l.starts_with('[')) {
        return Err(No::Empty);
    }
    Ok(Doc { by_sight: true, pages: Some((n, all)), ..doc(&l.name, &text, most) })
}
fn page(d: &PdfDocument, n: u32) -> windows::core::Result<Vec<String>> {
    let p = d.GetPage(n)?;
    let size = p.Size()?;
    // Its units are 96 to an inch, and small letters need about twice that.
    let most = ocr::most().min(3000) as f32;
    let scale = (most / size.Width.max(size.Height).max(1.0)).min(2.2);
    let o = PdfPageRenderOptions::new()?;
    o.SetDestinationWidth(((size.Width * scale) as u32).max(1))?;
    o.SetDestinationHeight(((size.Height * scale) as u32).max(1))?;
    o.SetIsIgnoringHighContrast(true)?;
    let out = InMemoryRandomAccessStream::new()?;
    p.RenderWithOptionsToStreamAsync(&out.cast::<IRandomAccessStream>()?, &o)?.join()?;
    let len = out.Size()? as u32;
    let reader = DataReader::CreateDataReader(&out.GetInputStreamAt(0)?)?;
    reader.LoadAsync(len)?.join()?;
    let mut b = vec![0; len as usize];
    reader.ReadBytes(&mut b)?;
    let _ = p.Close();
    ocr::words(&b)
}

/// The names in a folder, in the order of the alphabet, and of those in it. What programs keep for themselves is named, but not opened.
fn folder(l: &Look) -> Doc {
    fn go(dir: &Path, deep: usize, out: &mut Vec<Entry>, seen: &mut usize) {
        let mut all: Vec<(String, bool)> = vec![];
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            *seen += 1;
            if *seen > ENTRIES {
                break;
            }
            let Ok(m) = e.metadata() else { continue };
            if !paths::hidden(m.file_attributes()) && !m.is_symlink() {
                all.push((e.file_name().to_string_lossy().into_owned(), m.is_dir()));
            }
        }
        all.sort_by_cached_key(|(n, folder)| (!folder, i18n::without_accents(&n.to_lowercase())));
        for (name, folder) in all {
            let own = ["node_modules", "target", "__pycache__", "venv"].contains(&name.as_str()) || name.starts_with('.');
            out.push((deep, name.clone(), folder));
            if folder && !own && deep + 1 < DEEP && *seen <= ENTRIES {
                go(&dir.join(&name), deep + 1, out, seen);
            }
        }
    }
    let (mut out, mut seen) = (vec![], 0);
    go(Path::new(&l.path), 0, &mut out, &mut seen);
    listing(&l.name, &out, usize::from(seen > ENTRIES))
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_core::paths::join;

    static GO: AtomicBool = AtomicBool::new(false);
    fn take(path: &str, agreed: &[Warning]) -> Result<Doc, No> {
        match read(path, &Options { agreed, most: 1000, helper: None, stop: &GO })? {
            Taken::Doc(d) => Ok(d),
            Taken::Picture(..) => panic!("a picture"),
        }
    }
    #[test]
    fn reads_texts_and_folders_and_asks_before_secrets() {
        let dir = paths::scratch("reading");
        let file = |name: &str, b: &[u8]| {
            let p = join(&dir, name);
            std::fs::write(&p, b).unwrap();
            p
        };
        assert_eq!(take(&file("a.txt", "é\r\nb".as_bytes()), &[]).unwrap().text, "é\nb");
        assert_eq!(take(&file("b.exe", b"MZ\0\x01\x02\0\0\x03"), &[]), Err(No::Unknown));
        let env = file(".env", b"A=1");
        assert_eq!(look(&env).unwrap().warnings, [Warning::Secret]);
        assert_eq!(take(&env, &[]), Err(No::Warned(Warning::Secret)));
        assert_eq!(take(&env, &[Warning::Secret]).unwrap().text, "A=1");
        assert_eq!(take(&file("c.pdf", b"no pdf"), &[]), Err(No::Failed));
        let names = take(&dir, &[]).unwrap();
        assert!(names.text.contains("a.txt") && !names.text.contains(&dir), "{}", names.text);
        assert_eq!(take(&join(&dir, "none"), &[]), Err(No::Missing));
        assert_eq!(take(r"\\localhost\c$\a.txt", &[]), Err(No::Unfit(Unfit::Network)));
        assert_eq!(take(r"\\.\C:", &[]), Err(No::Unfit(Unfit::Device)));
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn a_page_is_drawn_and_read() {
        // As small as a PDF can be; readers mend the missing list of places.
        let stream = "BT /F1 48 Tf 40 100 Td (Invoice) Tj ET";
        let parts = [
            "<</Type/Catalog/Pages 2 0 R>>".to_string(),
            "<</Type/Pages/Kids[3 0 R]/Count 1>>".into(),
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 400 200]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>".into(),
            format!("<</Length {}>>stream\n{stream}\nendstream", stream.len()),
            "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".into(),
        ];
        let (mut out, mut at) = (String::from("%PDF-1.4\n"), vec![]);
        for (i, p) in parts.iter().enumerate() {
            at.push(out.len());
            out += &format!("{} 0 obj{p}endobj\n", i + 1);
        }
        let list = out.len();
        out += "xref\n0 6\n0000000000 65535 f \n";
        at.iter().for_each(|a| out += &format!("{a:010} 00000 n \n"));
        out += &format!("trailer<</Size 6/Root 1 0 R>>\nstartxref\n{list}\n%%EOF");
        let dir = paths::scratch("pdf");
        let p = join(&dir, "a.pdf");
        std::fs::write(&p, out).unwrap();
        match take(&p, &[]) {
            // A server of Windows may have no language it can read.
            Err(No::NoReader) => {}
            r => {
                let d = r.unwrap();
                assert!(d.by_sight && d.pages == Some((1, 1)) && d.text.to_lowercase().contains("invoice"), "{d:?}");
            }
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
