//! A large file fetched with the system's curl, going on where it stopped: after a
//! line that broke, a cancel, or a new start of BAE.
use std::{
    fs, io,
    path::Path,
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    time::Duration,
};

/// Watched and stopped from another thread.
#[derive(Debug, Default)]
pub struct Progress {
    have: AtomicU64,
    stop: AtomicBool,
}

impl Progress {
    /// The bytes there so far.
    pub fn have(&self) -> u64 {
        self.have.load(Relaxed)
    }

    /// What is there stays, for the next time.
    pub fn cancel(&self) {
        self.stop.store(true, Relaxed);
    }

    pub fn canceled(&self) -> bool {
        self.stop.load(Relaxed)
    }

    /// Waits a moment for somebody else's download of `path`.
    #[cfg(all(windows, target_arch = "x86_64"))]
    pub(super) fn follow(&self, path: &Path) -> io::Result<()> {
        self.have.store(size(path), Relaxed);
        std::thread::sleep(Duration::from_millis(200));
        match self.canceled() {
            true => Err(io::ErrorKind::Interrupted.into()),
            false => Ok(()),
        }
    }
}

/// Tries in a row that brought nothing before it gives up.
const TRIES: u32 = 4;

pub(super) struct Source<'a> {
    pub url: &'a str,
    /// The protocol curl may use, also where it is sent on to.
    pub protocol: &'a str,
    pub length: u64,
}

/// Fetches `source` into `path`, which may have the beginning of it. Only a line that
/// brings nothing for `quiet` ends a try, however slow it is.
pub(super) fn fetch(
    curl: &Path,
    source: &Source<'_>,
    path: &Path,
    quiet: Duration,
    progress: &Progress,
) -> io::Result<()> {
    let there = || size(path);
    let mut nothing = 0;
    let mut last = String::new();
    loop {
        let before = there();
        progress.have.store(before, Relaxed);
        if before == source.length {
            return Ok(());
        }
        if before > source.length {
            // Not this file.
            fs::remove_file(path)?;
            continue;
        }
        if nothing == TRIES {
            return Err(io::Error::other(format!("Decoder download failed: {last}")));
        }
        if nothing > 0 {
            pause(Duration::from_secs(1 << nothing), progress);
        }
        if progress.canceled() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let mut child = start(curl, source, path, quiet)?;
        let ended = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if progress.canceled() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(io::ErrorKind::Interrupted.into());
            }
            progress.have.store(there(), Relaxed);
            std::thread::sleep(Duration::from_millis(100));
        };
        last = ended.to_string();
        nothing = if there() > before { 0 } else { nothing + 1 };
    }
}

fn size(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |m| m.len())
}

fn pause(long: Duration, progress: &Progress) {
    let end = std::time::Instant::now() + long;
    while std::time::Instant::now() < end && !progress.canceled() {
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn start(curl: &Path, source: &Source<'_>, path: &Path, quiet: Duration) -> io::Result<Child> {
    let mut command = Command::new(curl);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0800_0000);
    }
    // (It has to be the first: then curl reads no settings of the user's.)
    command.arg("-q");
    // Windows' curl asks whether the server's certificate was taken back, and fails where
    // it gets no answer, as in many networks in China. What comes is checked by its digest.
    #[cfg(windows)]
    command.arg("--ssl-no-revoke");
    let only = format!("={}", source.protocol);
    command
        .args(["--fail", "--silent", "--location"])
        .args(["--proto", &only, "--proto-redir", &only])
        .args(["--connect-timeout", "15", "--speed-limit", "1"])
        .args(["--speed-time", &quiet.as_secs().max(1).to_string()])
        .args(["--max-filesize", &source.length.to_string()])
        .args(["--continue-at", "-", "--output"])
        .arg(path)
        .arg(source.url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead as _, BufReader, Write as _},
        net::{TcpListener, TcpStream},
        sync::{Arc, Mutex},
    };

    const LENGTH: usize = 300_000;

    fn whole() -> Vec<u8> {
        (0..LENGTH).map(|i| (i * 7 + i / 251) as u8).collect()
    }

    /// A server that sends a client on once (301), gives the parts asked for, and hangs up
    /// after `each` bytes; the places it was asked for.
    fn serve(each: usize) -> (String, Arc<Mutex<Vec<usize>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let root = format!("http://{}", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let (seen, host) = (asked.clone(), root.clone());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = answer(stream, each, &host, &seen);
            }
        });
        (format!("{root}/first"), asked)
    }

    fn answer(
        mut to: TcpStream,
        each: usize,
        host: &str,
        seen: &Mutex<Vec<usize>>,
    ) -> io::Result<()> {
        let (mut first, mut from) = (String::new(), 0);
        for (i, line) in BufReader::new(to.try_clone()?).lines().enumerate() {
            let line = line?.to_ascii_lowercase();
            if line.is_empty() {
                break;
            }
            if let Some(range) = line.strip_prefix("range: bytes=") {
                from = range.trim_end_matches('-').parse().unwrap();
            }
            if i == 0 {
                first = line;
            }
        }
        if first.contains("/first") {
            let head = "HTTP/1.1 301 Moved\r\nContent-Length: 0\r\nConnection: close";
            return write!(to, "{head}\r\nLocation: {host}/second\r\n\r\n");
        }
        seen.lock().unwrap().push(from);
        let rest = &whole()[from..];
        let status = match from {
            0 => "200 OK".to_owned(),
            _ => format!(
                "206 Partial Content\r\nContent-Range: bytes {from}-{}/{LENGTH}",
                LENGTH - 1
            ),
        };
        let head = format!("HTTP/1.1 {status}\r\nContent-Length: {}", rest.len());
        write!(to, "{head}\r\nConnection: close\r\n\r\n")?;
        to.write_all(&rest[..rest.len().min(each)])
    }

    fn curl() -> std::path::PathBuf {
        match std::env::var_os("SystemRoot") {
            Some(root) => Path::new(&root).join("System32/curl.exe"),
            None => "curl".into(),
        }
    }

    fn source(url: &str) -> Source<'_> {
        Source {
            url,
            protocol: "http",
            length: LENGTH as u64,
        }
    }

    const QUIET: Duration = Duration::from_secs(5);

    /// A line that breaks again and again: each try goes on from what is there.
    #[test]
    fn a_broken_line_goes_on_where_it_stopped() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("part");
        let (url, asked) = serve(100_000);
        let progress = Progress::default();
        fetch(&curl(), &source(&url), &file, QUIET, &progress).unwrap();
        assert!(fs::read(&file).unwrap() == whole());
        assert_eq!(*asked.lock().unwrap(), [0, 100_000, 200_000]);
        assert_eq!(progress.have(), LENGTH as u64);
        // It is there: nobody is asked again.
        fetch(&curl(), &source(&url), &file, QUIET, &progress).unwrap();
        assert_eq!(asked.lock().unwrap().len(), 3);
    }

    /// Canceled, what came so far stays, and the next time goes on from there.
    #[test]
    fn a_cancel_keeps_what_is_there() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("part");
        fs::write(&file, &whole()[..50_000]).unwrap();
        let (url, asked) = serve(LENGTH);
        let progress = Progress::default();
        progress.cancel();
        let ended = fetch(&curl(), &source(&url), &file, QUIET, &progress).unwrap_err();
        assert_eq!(ended.kind(), io::ErrorKind::Interrupted);
        assert_eq!(fs::metadata(&file).unwrap().len(), 50_000);
        fetch(&curl(), &source(&url), &file, QUIET, &Progress::default()).unwrap();
        assert!(fs::read(&file).unwrap() == whole());
        assert_eq!(*asked.lock().unwrap(), [50_000]);
    }

    /// Nobody there: it ends by itself and says so.
    #[test]
    fn it_gives_up_on_a_dead_address() {
        let dir = tempfile::tempdir().unwrap();
        let dead = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/first", dead.local_addr().unwrap());
        drop(dead);
        let progress = Progress::default();
        let file = dir.path().join("part");
        let ended = fetch(&curl(), &source(&url), &file, QUIET, &progress).unwrap_err();
        assert!(ended.to_string().contains("failed"), "{ended}");
    }
}
