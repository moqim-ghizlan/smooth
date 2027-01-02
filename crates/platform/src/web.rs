//! Fetching documents, and new versions of the program. Sending something, and hearing the answer while it comes.
use smooth_core::ai::Request;
use std::cell::UnsafeCell;
use std::ffi::c_void;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::{ERROR_FILE_TOO_LARGE, ERROR_INVALID_PARAMETER, E_INVALIDARG};
use windows::Win32::Networking::WinHttp::*;

struct Handle(*mut c_void);
impl Handle {
    fn new(p: *mut c_void) -> Result<Handle> {
        if p.is_null() {
            Err(Error::from_thread())
        } else {
            Ok(Handle(p))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

const LIMIT: usize = 8 << 20;

pub fn get(url: &str) -> Result<String> {
    get_up_to(url, LIMIT)
}
/// The same for what may be longer.
pub fn get_up_to(url: &str, limit: usize) -> Result<String> {
    fetch(url, limit, |_| {}).map(|b| String::from_utf8_lossy(&b).into_owned())
}
/// The server has answered that there is no such thing.
pub fn missing(e: &Error) -> bool {
    e.code() == status(404)
}
fn status(code: u32) -> HRESULT {
    HRESULT(0x8019_0000u32 as i32 | code as i32)
}

/// What is longer than `limit` bytes is an error: a part of it could be taken for the whole. `so_far` hears how many there are.
pub fn fetch(url: &str, limit: usize, mut so_far: impl FnMut(usize)) -> Result<Vec<u8>> {
    unsafe {
        let wide: Vec<u16> = url.encode_utf16().collect();
        // A length of 0 tells WinHTTP to look for a terminating NUL, which wide does not have.
        if wide.is_empty() {
            return Err(E_INVALIDARG.into());
        }
        let mut u = URL_COMPONENTS { dwStructSize: size_of::<URL_COMPONENTS>() as u32, dwHostNameLength: u32::MAX, dwUrlPathLength: u32::MAX, ..Default::default() };
        WinHttpCrackUrl(&wide, 0, &mut u)?;
        // Nothing the shell fetches has a reason to travel unencrypted.
        if u.nScheme != WINHTTP_INTERNET_SCHEME_HTTPS {
            return Err(E_INVALIDARG.into());
        }
        let host = HSTRING::from_wide(std::slice::from_raw_parts(u.lpszHostName.0, u.dwHostNameLength as usize));
        // SAFETY: the host pointer lies inside wide, which outlives this block.
        let after = u.lpszHostName.0.offset_from(wide.as_ptr()) as usize + u.dwHostNameLength as usize;
        let path = HSTRING::from_wide(&request_path(&wide[after..]));
        let agent = HSTRING::from(concat!("Smooth/", env!("CARGO_PKG_VERSION")));
        let s = Handle::new(WinHttpOpen(&agent, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, None, None, 0))?;
        WinHttpSetTimeouts(s.0, 5000, 5000, 5000, 10000)?;
        // No compression: with it, reading fails on some machines, and the documents are small.
        let c = Handle::new(WinHttpConnect(s.0, &host, u.nPort, 0))?;
        let r = Handle::new(WinHttpOpenRequest(c.0, w!("GET"), &path, None, None, std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        WinHttpSendRequest(r.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut())?;
        let (mut code, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, None, Some(&mut code as *mut _ as _), &mut n, std::ptr::null_mut())?;
        if code != 200 {
            return Err(Error::new(status(code), format!("HTTP {code}")));
        }
        let mut out = vec![];
        let mut b = [0u8; 16384];
        loop {
            let mut n = 0;
            WinHttpReadData(r.0, b.as_mut_ptr() as _, b.len() as u32, &mut n)?;
            if n == 0 {
                break;
            }
            if out.len() + n as usize > limit {
                return Err(ERROR_FILE_TOO_LARGE.into());
            }
            out.extend_from_slice(&b[..n as usize]);
            so_far(out.len());
        }
        Ok(out)
    }
}

/// How a request came to nothing.
#[derive(Debug, PartialEq)]
pub enum Trouble {
    Stopped,
    /// The code of the answer if it is no good one, and the beginning of what it says.
    Refused(u32, Vec<u8>),
    /// The number of the error: of WinHTTP if it is above 12000, or of Windows.
    Lost(u32),
    /// More came than anybody can want.
    Long,
}
impl From<Error> for Trouble {
    fn from(e: Error) -> Trouble {
        Trouble::Lost(e.code().0 as u32 & 0xffff)
    }
}

/// Ends a request from another thread, at once, whatever it is waiting for. It is good for one request.
///
/// Windows does not let a handle be closed while another thread is in a call with it, and a reading call can take minutes. So
/// `send` has no such calls: Windows tells when something is there, the thread waits for that or for this, and is the
/// only one that ever touches the handle.
#[derive(Clone, Default)]
pub struct Stop(Arc<Line>);
impl Stop {
    pub fn stop(&self) {
        self.0.lock().stopped = true;
        self.0.bell.notify_all();
    }
}
#[derive(Default)]
struct Line {
    heard: Mutex<Heard>,
    bell: Condvar,
}
#[derive(Default)]
struct Heard {
    stopped: bool,
    /// Only one thing is ever asked at a time, so there is one answer.
    news: Option<News>,
    /// Nothing more will be told.
    closed: bool,
}
enum News {
    Sent,
    Answered,
    /// So many bytes are there to be read; 0 at the end.
    There(u32),
    Read(u32),
    Failed(u32),
}
impl Line {
    fn lock(&self) -> MutexGuard<'_, Heard> {
        // Also if a thread has ended with it: a callback must not panic.
        self.heard.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn tell(&self, n: News) {
        self.lock().news = Some(n);
        self.bell.notify_all();
    }
    /// What comes of the last thing that was asked.
    fn wait(&self) -> std::result::Result<News, Trouble> {
        let mut h = self.lock();
        loop {
            if h.stopped {
                return Err(Trouble::Stopped);
            }
            match h.news.take() {
                Some(News::Failed(e)) => return Err(Trouble::Lost(e)),
                Some(n) => return Ok(n),
                None => h = self.bell.wait(h).unwrap_or_else(|e| e.into_inner()),
            }
        }
    }
}

const CHUNK: usize = 16 << 10;
/// All that Windows reads and writes while a request is under way. The request owns a share of it until its very last
/// callback, so nothing here goes before that.
struct Talk {
    line: Arc<Line>,
    headers: Vec<u16>,
    body: Vec<u8>,
    buffer: UnsafeCell<[u8; CHUNK]>,
}
// SAFETY: the buffer is written by Windows between a call to read and its `News::Read`, and read by `send` only after that.
unsafe impl Sync for Talk {}

unsafe extern "system" fn told(_: *mut c_void, talk: usize, what: u32, info: *mut c_void, n: u32) {
    let talk = talk as *const Talk;
    if talk.is_null() {
        return;
    }
    if what == WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING {
        // SAFETY: the share that `Asked::new` gave away. This is the last callback, and comes once.
        let talk = unsafe { Arc::from_raw(talk) };
        talk.line.lock().closed = true;
        return talk.line.bell.notify_all();
    }
    // SAFETY: that share is still there.
    let talk = unsafe { &*talk };
    talk.line.tell(match what {
        WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE => News::Sent,
        WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE => News::Answered,
        // SAFETY: what `info` points to for these two is said in the documentation of the callback.
        WINHTTP_CALLBACK_STATUS_DATA_AVAILABLE => News::There(unsafe { *info.cast() }),
        WINHTTP_CALLBACK_STATUS_REQUEST_ERROR => News::Failed(unsafe { (*info.cast::<WINHTTP_ASYNC_RESULT>()).dwError }),
        WINHTTP_CALLBACK_STATUS_READ_COMPLETE => News::Read(n),
        _ => return,
    });
}

/// A request that tells `told` about itself.
struct Asked(Handle, Arc<Line>);
impl Asked {
    fn new(r: Handle, talk: &Arc<Talk>) -> Result<Asked> {
        let share = Arc::into_raw(talk.clone());
        let set = unsafe {
            WinHttpSetOption(Some(r.0), WINHTTP_OPTION_CONTEXT_VALUE, Some(&(share as usize).to_ne_bytes())).and_then(|()| {
                let before = WinHttpSetStatusCallback(r.0, Some(told), WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS, 0);
                // This one is no address but means that it did not work.
                if before.is_some_and(|f| f as usize == usize::MAX) {
                    Err(Error::from_thread())
                } else {
                    Ok(())
                }
            })
        };
        if let Err(e) = set {
            // SAFETY: nobody will call, so the share comes back here.
            drop(unsafe { Arc::from_raw(share) });
            return Err(e);
        }
        Ok(Asked(r, talk.line.clone()))
    }
}
impl Drop for Asked {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0 .0);
        }
        // Closed here, and not again by `Handle`.
        self.0 .0 = std::ptr::null_mut();
        // Its connection and its session are closed next, so let it be gone first. What it uses stays in any case.
        let h = self.1.lock();
        let _ = self.1.bell.wait_timeout_while(h, Duration::from_secs(3), |h| !h.closed);
    }
}

/// Send a request and hear the answer as it comes. It goes only where nobody can read along: through `https`, or to this computer. No
/// redirection is followed, as what is in the headers is meant for one address.
pub fn send(req: Request, stop: &Stop, mut hear: impl FnMut(&[u8])) -> std::result::Result<(), Trouble> {
    /// How much of an error is of interest.
    const ERROR: usize = 64 << 10;
    /// Some models think for minutes before the first word.
    const PATIENCE: i32 = 180_000;
    /// Around each word a service wraps some hundred bytes, so this is far more than any model writes, and still fits into memory.
    const ANSWER: usize = 256 << 20;
    const WRONG: Trouble = Trouble::Lost(ERROR_INVALID_PARAMETER.0);
    let wide: Vec<u16> = req.url.encode_utf16().collect();
    // A line break would begin another header.
    if wide.is_empty() || req.url.contains(char::is_control) || req.headers.iter().any(|h| h.1.contains(char::is_control)) {
        return Err(WRONG);
    }
    let headers = req.headers.iter().map(|(k, v)| format!("{k}: {v}\r\n")).collect::<String>().encode_utf16().collect();
    let post = req.body.is_some();
    let talk = Arc::new(Talk { line: stop.0.clone(), headers, body: req.body.unwrap_or_default(), buffer: UnsafeCell::new([0; CHUNK]) });
    let size = u32::try_from(talk.body.len()).map_err(|_| WRONG)?;
    unsafe {
        let mut u = URL_COMPONENTS {
            dwStructSize: size_of::<URL_COMPONENTS>() as u32,
            dwHostNameLength: u32::MAX,
            dwUserNameLength: u32::MAX,
            dwPasswordLength: u32::MAX,
            dwUrlPathLength: u32::MAX,
            ..Default::default()
        };
        WinHttpCrackUrl(&wide, 0, &mut u)?;
        let host = HSTRING::from_wide(std::slice::from_raw_parts(u.lpszHostName.0, u.dwHostNameLength as usize));
        let here = ["localhost", "127.0.0.1", "[::1]", "::1"].iter().any(|h| host.to_string_lossy().eq_ignore_ascii_case(h));
        let secure = u.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS;
        if !(secure || here && u.nScheme == WINHTTP_INTERNET_SCHEME_HTTP) || u.dwUserNameLength + u.dwPasswordLength > 0 {
            return Err(WRONG);
        }
        // SAFETY: the host pointer lies inside wide, which outlives this block.
        let after = u.lpszHostName.0.offset_from(wide.as_ptr()) as usize + u.dwHostNameLength as usize;
        let path = HSTRING::from_wide(&request_path(&wide[after..]));
        let agent = HSTRING::from(concat!("Smooth/", env!("CARGO_PKG_VERSION")));
        // What stays on this computer has no business with a proxy.
        let way = if here { WINHTTP_ACCESS_TYPE_NO_PROXY } else { WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY };
        let s = Handle::new(WinHttpOpen(&agent, way, None, None, WINHTTP_FLAG_ASYNC))?;
        WinHttpSetTimeouts(s.0, 10_000, 10_000, 30_000, PATIENCE)?;
        WinHttpSetOption(Some(s.0), WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, Some(&(PATIENCE as u32).to_ne_bytes()))?;
        let c = Handle::new(WinHttpConnect(s.0, &host, u.nPort, 0))?;
        let flags = if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
        let r = Handle::new(WinHttpOpenRequest(c.0, if post { w!("POST") } else { w!("GET") }, &path, None, None, std::ptr::null(), flags))?;
        WinHttpSetOption(Some(r.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&(WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES).to_ne_bytes()))?;
        // From here on `r` closes before the connection and the session, in whatever way this ends.
        let r = Asked::new(r, &talk)?;
        let (line, r) = (&talk.line, r.0 .0);
        if line.lock().stopped {
            return Err(Trouble::Stopped);
        }
        let body = post.then_some(talk.body.as_ptr() as *const c_void);
        // The context again: this call would put a 0 in its place.
        WinHttpSendRequest(r, (!talk.headers.is_empty()).then_some(&talk.headers[..]), body, size, size, Arc::as_ptr(&talk) as usize)?;
        line.wait()?;
        WinHttpReceiveResponse(r, std::ptr::null_mut())?;
        line.wait()?;
        let (mut code, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(r, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, None, Some(&mut code as *mut _ as _), &mut n, std::ptr::null_mut())?;
        let next = || -> std::result::Result<&[u8], Trouble> {
            // Without this question a read would wait until its buffer is full.
            WinHttpQueryDataAvailable(r, std::ptr::null_mut())?;
            let News::There(n @ 1..) = line.wait()? else { return Ok(&[]) };
            WinHttpReadData(r, talk.buffer.get() as _, n.min(CHUNK as u32), std::ptr::null_mut())?;
            let News::Read(n) = line.wait()? else { return Ok(&[]) };
            // SAFETY: it has been read, and nothing is asked again before the caller is done with it.
            Ok(std::slice::from_raw_parts(talk.buffer.get() as *const u8, (n as usize).min(CHUNK)))
        };
        if !(200..300).contains(&code) {
            let mut said = vec![];
            while said.len() < ERROR {
                match next() {
                    Ok([]) | Err(Trouble::Lost(_)) => break,
                    Ok(b) => said.extend_from_slice(b),
                    Err(e) => return Err(e),
                }
            }
            said.truncate(ERROR);
            return Err(Trouble::Refused(code, said));
        }
        let mut all = 0;
        loop {
            let b = next()?;
            if b.is_empty() {
                return Ok(());
            }
            all += b.len();
            if all > ANSWER {
                return Err(Trouble::Long);
            }
            hear(b);
        }
    }
}

/// What follows the host in a URL, as the path of a request: `:port` is dropped, a missing path
/// becomes `/` (also before a query), and the `#fragment` is never sent.
fn request_path(rest: &[u16]) -> Vec<u16> {
    let rest = rest.strip_prefix(&[b':' as u16]).map_or(rest, |r| {
        let n = r.iter().take_while(|c| (b'0' as u16..=b'9' as u16).contains(c)).count();
        &r[n..]
    });
    let rest = &rest[..rest.iter().position(|c| *c == b'#' as u16).unwrap_or(rest.len())];
    let mut out = vec![];
    if rest.first() != Some(&(b'/' as u16)) {
        out.push(b'/' as u16);
    }
    out.extend_from_slice(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn path(s: &str) -> String {
        String::from_utf16(&request_path(&s.encode_utf16().collect::<Vec<_>>())).unwrap()
    }
    #[test]
    fn a_missing_path_is_the_root() {
        assert_eq!(path(""), "/");
        assert_eq!(path("?ics=1"), "/?ics=1");
        assert_eq!(path(":8443"), "/");
        assert_eq!(path(":8443?x=1#f"), "/?x=1");
    }
    #[test]
    fn paths_stay_and_fragments_go() {
        assert_eq!(path("/a/b?x=1#frag"), "/a/b?x=1");
        assert_eq!(path(":443/cal.ics#top"), "/cal.ics");
    }
    #[test]
    fn only_https_is_fetched() {
        assert!(fetch("http://example.com/a", 10, |_| {}).is_err());
        assert!(fetch("", 10, |_| {}).is_err());
    }

    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::Instant;

    /// Somebody on this computer who answers the first request, on a thread of its own. Tells what was asked of it.
    fn server(answer: impl FnOnce(TcpStream) + Send + 'static) -> (String, std::sync::mpsc::Receiver<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/chat", l.local_addr().unwrap());
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let (mut all, mut b) = (vec![], [0; 4096]);
            loop {
                let n = s.read(&mut b).unwrap();
                all.extend_from_slice(&b[..n]);
                let t = String::from_utf8_lossy(&all);
                let long = t.to_lowercase().split("content-length: ").nth(1).and_then(|r| r.split("\r\n").next()?.parse().ok()).unwrap_or(0);
                if n == 0 || t.split_once("\r\n\r\n").is_some_and(|(_, body)| body.len() >= long) {
                    break;
                }
            }
            // Not every test wants to know.
            let _ = tx.send(String::from_utf8_lossy(&all).into_owned());
            answer(s);
        });
        (url, rx)
    }
    fn piece(s: &mut TcpStream, t: &str) {
        let _ = s.write_all(format!("{:x}\r\n{t}\r\n", t.len()).as_bytes());
        let _ = s.flush();
    }
    const CHUNKED: &[u8] = b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\n\r\n";
    fn post(url: &str) -> Request {
        Request { url: url.into(), headers: vec![("Authorization", "Bearer abc".into()), ("Content-Type", "application/json".into())], body: Some(b"{\"a\":1}".to_vec()) }
    }

    #[test]
    fn an_answer_is_heard_while_it_comes() {
        let (go, wait) = std::sync::mpsc::channel();
        let (url, asked) = server(move |mut s| {
            s.write_all(CHUNKED).unwrap();
            piece(&mut s, "one");
            // The rest only follows once the beginning was heard.
            wait.recv_timeout(Duration::from_secs(20)).unwrap();
            piece(&mut s, "two");
            piece(&mut s, "");
        });
        let mut all = vec![];
        let done = send(post(&url), &Stop::default(), |b| {
            all.extend_from_slice(b);
            let _ = go.send(());
        });
        assert_eq!((done, &all[..]), (Ok(()), &b"onetwo"[..]));
        let asked = asked.recv().unwrap();
        assert!(asked.starts_with("POST /v1/chat HTTP/1.1\r\n") && asked.contains("Authorization: Bearer abc\r\n") && asked.ends_with("\r\n\r\n{\"a\":1}"), "{asked}");
    }
    #[test]
    fn a_look_has_no_body() {
        let (url, asked) = server(|mut s| s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}").unwrap());
        let mut all = vec![];
        assert_eq!(send(Request { url, headers: vec![], body: None }, &Stop::default(), |b| all.extend_from_slice(b)), Ok(()));
        assert_eq!(all, b"{}");
        assert!(asked.recv().unwrap().starts_with("GET /v1/chat HTTP/1.1\r\n"));
    }
    #[test]
    fn stopping_takes_no_time_whatever_it_waits_for() {
        for begins in [true, false] {
            let (url, asked) = server(move |mut s| {
                if begins {
                    s.write_all(CHUNKED).unwrap();
                    piece(&mut s, "one");
                }
                std::thread::sleep(Duration::from_secs(30));
            });
            let stop = Stop::default();
            let (other, (tx, began)) = (stop.clone(), std::sync::mpsc::channel());
            let stopped = std::thread::spawn(move || {
                asked.recv_timeout(Duration::from_secs(20)).unwrap();
                if begins {
                    began.recv_timeout(Duration::from_secs(20)).unwrap();
                }
                std::thread::sleep(Duration::from_millis(200));
                other.stop();
                // Twice does no harm.
                other.stop();
                Instant::now()
            });
            let done = send(post(&url), &stop, |_| {
                let _ = tx.send(());
            });
            assert_eq!(done, Err(Trouble::Stopped));
            let took = stopped.join().unwrap().elapsed();
            assert!(took < Duration::from_secs(1), "{took:?}");
            assert_eq!(send(post(&url), &stop, |_| {}), Err(Trouble::Stopped), "it stays stopped");
        }
    }
    #[test]
    fn a_redirection_is_not_followed() {
        let other = TcpListener::bind("127.0.0.1:0").unwrap();
        other.set_nonblocking(true).unwrap();
        let to = other.local_addr().unwrap();
        for code in [301, 302, 307, 308] {
            let (url, _) = server(move |mut s| s.write_all(format!("HTTP/1.1 {code} Moved\r\nLocation: http://{to}/\r\nContent-Length: 0\r\n\r\n").as_bytes()).unwrap());
            assert_eq!(send(post(&url), &Stop::default(), |_| {}), Err(Trouble::Refused(code, vec![])));
        }
        assert!(other.accept().is_err(), "nobody came there with the key");
    }
    #[test]
    fn an_error_comes_with_what_it_says_but_not_all_of_it() {
        let (url, _) = server(|mut s| {
            let _ = s.write_all(format!("HTTP/1.1 400 Bad\r\nContent-Length: 100000\r\n\r\n{}", "x".repeat(100_000)).as_bytes());
        });
        let mut heard = false;
        let Err(Trouble::Refused(400, said)) = send(post(&url), &Stop::default(), |_| heard = true) else { panic!("no error") };
        assert!(said.len() == 64 << 10 && !heard);
        // Nobody is there.
        let free = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert!(matches!(send(post(&format!("http://{free}/")), &Stop::default(), |_| {}), Err(Trouble::Lost(12_000..))));
    }
    #[test]
    fn nothing_is_sent_where_others_can_read_along() {
        for url in ["http://example.com/a", "http://localhost.example.com/", "http://192.168.1.10/", "http://me:x@localhost/", "ftp://localhost/", "", "localhost"] {
            assert!(matches!(send(post(url), &Stop::default(), |_| {}), Err(Trouble::Lost(_))), "{url}");
        }
        let two = Request { headers: vec![("Authorization", "a\r\nX-Other: 1".into())], ..post("http://127.0.0.1:9/") };
        assert_eq!(send(two, &Stop::default(), |_| {}), Err(Trouble::Lost(87)));
    }
}
