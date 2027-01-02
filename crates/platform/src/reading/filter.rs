//! The text in a file, by what Windows uses for its own search. That may be code of anybody who has installed a program, so it only ever
//! runs in a process of its own, which `reading` starts and ends.
use std::io::Write;
use windows::core::{Interface, HSTRING, PWSTR};
use windows::Win32::Storage::IndexServer::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};

/// UTF-16 units; more than goes out in any case.
const MOST: usize = 2 << 20;

/// Writes the text of a file to the standard output, as UTF-8. For a process that does nothing else; it ends with this code.
pub fn print(path: &str) -> i32 {
    match text(path) {
        Some(t) => i32::from(std::io::stdout().write_all(t.as_bytes()).is_err()),
        None => 1,
    }
}
fn text(path: &str) -> Option<String> {
    unsafe {
        // Many of them know no other kind.
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let mut p = std::ptr::null_mut();
        LoadIFilter(&HSTRING::from(path), None, &mut p).ok()?;
        let f = windows::core::IUnknown::from_raw(p).cast::<IFilter>().ok()?;
        let how = IFILTER_INIT_CANON_PARAGRAPHS.0 | IFILTER_INIT_HARD_LINE_BREAKS.0 | IFILTER_INIT_CANON_SPACES.0 | IFILTER_INIT_DISABLE_EMBEDDED.0;
        let mut flags = 0;
        if f.Init(how as u32, &[], &mut flags) < 0 {
            return None;
        }
        let mut out: Vec<u16> = vec![];
        let (mut buffer, mut wrong) = (vec![0u16; 4096], 0);
        while out.len() < MOST && wrong < 100 {
            let mut chunk = STAT_CHUNK::default();
            let r = f.GetChunk(&mut chunk);
            if r == FILTER_E_END_OF_CHUNKS.0 {
                break;
            }
            // A part with a password, or one that nothing is there for. Others may follow.
            if r < 0 {
                wrong += 1;
                continue;
            }
            if chunk.flags.0 & CHUNK_TEXT.0 == 0 {
                continue;
            }
            if chunk.breakType != CHUNK_NO_BREAK {
                out.push(if chunk.breakType == CHUNK_EOW { b' ' } else { b'\n' }.into());
            }
            while out.len() < MOST {
                let mut n = buffer.len() as u32;
                let r = f.GetText(&mut n, PWSTR(buffer.as_mut_ptr()));
                if r < 0 {
                    break;
                }
                let n = (n as usize).min(buffer.len());
                out.extend(buffer[..n].iter().filter(|c| **c != 0));
                if r == FILTER_S_LAST_TEXT.0 || n == 0 {
                    break;
                }
            }
        }
        let t = String::from_utf16_lossy(&out);
        (!t.trim().is_empty()).then_some(t)
    }
}
