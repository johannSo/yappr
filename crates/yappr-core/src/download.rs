//! Downloading files that are known in advance, and keeping models.

use crate::{
    catalog::{Catalog, File, Model},
    hex,
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Seek, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(Debug, thiserror::Error)]
pub enum DownloadError {
    #[error("cancelled")]
    Cancelled,
    #[error("there isn't enough free space")]
    DiskFull,
    #[error("the file arrived damaged")]
    Damaged,
    #[error("no connection: {0}")]
    Connection(String),
    #[error("the file can't be saved: {0}")]
    File(io::Error),
}

impl From<io::Error> for DownloadError {
    fn from(e: io::Error) -> Self {
        if e.kind() == io::ErrorKind::StorageFull || e.kind() == io::ErrorKind::QuotaExceeded {
            Self::DiskFull
        } else {
            Self::File(e)
        }
    }
}

/// Set from another thread to stop a download.
#[derive(Debug, Clone, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn stop(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
    pub fn is_stopped(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

pub fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .user_agent("yappr")
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(60)))
        // A connection that died while the laptop slept says nothing.
        .timeout_per_read(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .build()
        .into()
}

pub fn free_space(path: &Path) -> u64 {
    use std::os::unix::ffi::OsStrExt;
    let Ok(path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return u64::MAX;
    };
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: a valid C string and room for the answer.
    if unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return u64::MAX;
    }
    // SAFETY: filled in, since the call succeeded.
    let stat = unsafe { stat.assume_init() };
    stat.f_bavail * stat.f_frsize
}

/// How often a broken connection is picked up again before giving up.
const ATTEMPTS: u32 = 5;
/// Space left over for everything else on the computer.
pub(crate) const RESERVE: u64 = 200 << 20;

/// Downloads `url` to `target`, which appears only once size and checksum
/// match. What an interrupted download already has is kept for next time.
pub fn fetch(
    agent: &ureq::Agent,
    url: &str,
    file: &File,
    target: &Path,
    stop: &Stop,
    progress: &mut dyn FnMut(u64),
) -> Result<(), DownloadError> {
    let checksum = Some(file.sha256.as_str());
    fetch_file(agent, url, file.size, checksum, target, stop, progress)
}

/// The same for a file whose checksum isn't known. The caller has to check
/// it in another way.
pub fn fetch_unchecked(
    agent: &ureq::Agent,
    url: &str,
    size: u64,
    target: &Path,
    stop: &Stop,
    progress: &mut dyn FnMut(u64),
) -> Result<(), DownloadError> {
    fetch_file(agent, url, size, None, target, stop, progress)
}

fn fetch_file(
    agent: &ureq::Agent,
    url: &str,
    size: u64,
    checksum: Option<&str>,
    target: &Path,
    stop: &Stop,
    progress: &mut dyn FnMut(u64),
) -> Result<(), DownloadError> {
    let part = part_path(target);
    let mut out = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(&part)?;
    let mut hash = Sha256::new();
    let mut have = hash_existing(&mut out, size, &mut hash, stop)?;
    let needed = size - have;
    if needed > 0
        && free_space(target.parent().unwrap_or(target))
            < needed.saturating_add(RESERVE.min(needed))
    {
        return Err(DownloadError::DiskFull);
    }
    progress(have);
    let mut failures = 0;
    while have < size {
        let before = have;
        let result = receive(
            agent, url, size, &mut have, &mut out, &mut hash, stop, progress,
        );
        match result {
            Ok(()) => {}
            Err(DownloadError::Connection(e)) => {
                failures = if have > before { 1 } else { failures + 1 };
                if failures >= ATTEMPTS {
                    return Err(DownloadError::Connection(e));
                }
                log::info!("the download was interrupted ({e}); trying again");
                let pause = Duration::from_millis(500) * 2u32.pow(failures);
                for _ in 0..pause.as_millis() / 50 {
                    if stop.is_stopped() {
                        return Err(DownloadError::Cancelled);
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            Err(e) => return Err(e),
        }
    }
    out.sync_all()?;
    drop(out);
    let arrived = hex(&hash.finalize());
    if checksum.is_some_and(|c| c.to_lowercase() != arrived) {
        // Continuing from this could never succeed.
        fs::remove_file(&part)?;
        return Err(DownloadError::Damaged);
    }
    fs::rename(&part, target)?;
    Ok(())
}

pub(crate) fn part_path(target: &Path) -> PathBuf {
    let mut name = target.as_os_str().to_owned();
    name.push(".part");
    name.into()
}

/// Feeds what is already there into the checksum and leaves the file at its
/// end.
fn hash_existing(
    out: &mut fs::File,
    size: u64,
    hash: &mut Sha256,
    stop: &Stop,
) -> Result<u64, DownloadError> {
    let mut have = 0;
    if out.metadata()?.len() > size {
        out.set_len(0)?;
    }
    let mut buffer = vec![0; 1 << 20];
    loop {
        if stop.is_stopped() {
            return Err(DownloadError::Cancelled);
        }
        let n = out.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        have += n as u64;
    }
    Ok(have)
}

#[allow(clippy::too_many_arguments)]
fn receive(
    agent: &ureq::Agent,
    url: &str,
    size: u64,
    have: &mut u64,
    out: &mut fs::File,
    hash: &mut Sha256,
    stop: &Stop,
    progress: &mut dyn FnMut(u64),
) -> Result<(), DownloadError> {
    let lost = |e: String| DownloadError::Connection(e);
    let mut request = agent.get(url);
    if *have > 0 {
        request = request.header("Range", format!("bytes={have}-"));
    }
    let response = request.call().map_err(|e| lost(e.to_string()))?;
    match response.status().as_u16() {
        206 if *have > 0 => {}
        // The server starts over.
        200 => {
            out.set_len(0)?;
            out.rewind()?;
            hash.reset();
            *have = 0;
        }
        status => return Err(lost(format!("the server answered {status}"))),
    }
    let mut body = response.into_body().into_reader();
    let mut buffer = vec![0; 128 << 10];
    while *have < size {
        if stop.is_stopped() {
            return Err(DownloadError::Cancelled);
        }
        let n = body.read(&mut buffer).map_err(|e| lost(e.to_string()))?;
        if n == 0 {
            return Err(lost("it ended early".into()));
        }
        if *have + n as u64 > size {
            // Not the file we asked for. The checksum would fail anyway.
            out.set_len(0)?;
            return Err(DownloadError::Damaged);
        }
        out.write_all(&buffer[..n])?;
        hash.update(&buffer[..n]);
        *have += n as u64;
        progress(*have);
    }
    Ok(())
}

pub const MODEL_HOST: &str = "https://huggingface.co";

/// The models in one folder.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
    host: String,
}

impl Store {
    pub fn new(dir: PathBuf, host: &str) -> Self {
        Self {
            dir,
            host: host.to_owned(),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Every size of a model that works, first the one that is downloaded. The
    /// others can come from Handy.
    pub fn files(model: &Model) -> impl Iterator<Item = &File> {
        let usual = model.file();
        let others = model.files.values();
        std::iter::once(usual)
            .chain(others.filter(|f| f.filename != usual.filename && !f.filename.contains('/')))
    }

    /// Only checked files get their final name, so its size is enough.
    fn has(&self, file: &File) -> bool {
        fs::metadata(self.dir.join(&file.filename)).is_ok_and(|m| m.len() == file.size)
    }

    /// The file that is here, or else the one to download.
    pub fn file<'a>(&self, model: &'a Model) -> &'a File {
        Self::files(model)
            .find(|f| self.has(f))
            .unwrap_or_else(|| model.file())
    }

    pub fn path(&self, model: &Model) -> PathBuf {
        self.dir.join(&self.file(model).filename)
    }

    pub fn is_installed(&self, model: &Model) -> bool {
        Self::files(model).any(|f| self.has(f))
    }

    pub fn installed(&self, catalog: &'static Catalog) -> Vec<&'static Model> {
        catalog
            .speech_models()
            .filter(|m| self.is_installed(m))
            .collect()
    }

    pub fn download(
        &self,
        agent: &ureq::Agent,
        model: &Model,
        stop: &Stop,
        progress: &mut dyn FnMut(u64),
    ) -> Result<(), DownloadError> {
        if self.is_installed(model) {
            return Ok(());
        }
        let url = model.url(&self.host);
        fetch(agent, &url, model.file(), &self.path(model), stop, progress)
    }

    /// Deletes a model, or what an interrupted download left.
    pub fn delete(&self, model: &Model) -> io::Result<()> {
        for file in Self::files(model) {
            let path = self.dir.join(&file.filename);
            for path in [part_path(&path), path] {
                match fs::remove_file(path) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::paths::testing::Temp;
    use std::{
        io::{BufRead, BufReader},
        net::TcpListener,
        sync::Mutex,
    };

    /// What the local server does with one request.
    #[derive(Clone, Copy)]
    enum Reply {
        Normal,
        /// Drops the connection after this many bytes.
        CutAfter(usize),
        NoRanges,
        Status(u16),
    }

    /// A small web server. Returns its address and the ranges asked for.
    fn serve(body: Vec<u8>, replies: Vec<Reply>) -> (String, Arc<Mutex<Vec<Option<usize>>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/file", listener.local_addr().unwrap());
        let asked = Arc::new(Mutex::new(Vec::new()));
        let log = asked.clone();
        std::thread::spawn(move || {
            for reply in replies {
                let (mut stream, _) = listener.accept().unwrap();
                let mut start = None;
                for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                    let line = line.unwrap().to_lowercase();
                    if let Some(range) = line.strip_prefix("range: bytes=") {
                        start = range.trim_end_matches('-').parse().ok();
                    }
                    if line.is_empty() {
                        break;
                    }
                }
                log.lock().unwrap().push(start);
                let (status, from, len) = match reply {
                    Reply::Normal => (
                        if start.is_some() { 206 } else { 200 },
                        start.unwrap_or(0),
                        usize::MAX,
                    ),
                    Reply::CutAfter(n) => (
                        if start.is_some() { 206 } else { 200 },
                        start.unwrap_or(0),
                        n,
                    ),
                    Reply::NoRanges => (200, 0, usize::MAX),
                    Reply::Status(s) => (s, body.len(), 0),
                };
                let rest = &body[from..];
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    rest.len()
                );
                let _ = stream.write_all(&rest[..rest.len().min(len)]);
            }
        });
        (url, asked)
    }

    fn body() -> Vec<u8> {
        (0..300_000u32).map(|n| (n * 7 % 251) as u8).collect()
    }

    fn file(body: &[u8]) -> File {
        File {
            filename: "m.gguf".into(),
            size: body.len() as u64,
            sha256: hex(&Sha256::digest(body)),
        }
    }

    fn get(
        url: &str,
        file: &File,
        target: &Path,
        stop: &Stop,
    ) -> (Result<(), DownloadError>, Vec<u64>) {
        let mut seen = Vec::new();
        let result = fetch(&agent(), url, file, target, stop, &mut |n| seen.push(n));
        (result, seen)
    }

    #[test]
    fn a_file_arrives_and_is_checked() {
        let temp = Temp::new();
        let target = temp.0.join("m.gguf");
        let (url, _) = serve(body(), vec![Reply::Normal]);
        let (result, seen) = get(&url, &file(&body()), &target, &Stop::default());
        result.unwrap();
        assert_eq!(fs::read(&target).unwrap(), body());
        assert_eq!(seen.last(), Some(&300_000));
        assert!(!part_path(&target).exists());
    }

    #[test]
    fn an_interrupted_download_continues_where_it_stopped() {
        let temp = Temp::new();
        let target = temp.0.join("m.gguf");
        let (url, asked) = serve(body(), vec![Reply::CutAfter(100_000), Reply::Normal]);
        get(&url, &file(&body()), &target, &Stop::default())
            .0
            .unwrap();
        assert_eq!(fs::read(&target).unwrap(), body());
        assert_eq!(*asked.lock().unwrap(), [None, Some(100_000)]);
    }

    #[test]
    fn a_later_download_uses_what_is_already_there() {
        let temp = Temp::new();
        let target = temp.0.join("m.gguf");
        fs::write(part_path(&target), &body()[..200_000]).unwrap();
        let (url, asked) = serve(body(), vec![Reply::Normal]);
        let (result, seen) = get(&url, &file(&body()), &target, &Stop::default());
        result.unwrap();
        assert_eq!(seen[0], 200_000);
        assert_eq!(*asked.lock().unwrap(), [Some(200_000)]);
        assert_eq!(fs::read(&target).unwrap(), body());
    }

    #[test]
    fn a_server_that_cannot_continue_starts_over() {
        let temp = Temp::new();
        let target = temp.0.join("m.gguf");
        fs::write(part_path(&target), &body()[..5_000]).unwrap();
        let (url, _) = serve(body(), vec![Reply::NoRanges]);
        get(&url, &file(&body()), &target, &Stop::default())
            .0
            .unwrap();
        assert_eq!(fs::read(&target).unwrap(), body());
    }

    #[test]
    fn a_wrong_checksum_is_refused_and_nothing_is_left() {
        let temp = Temp::new();
        let target = temp.0.join("m.gguf");
        let mut other = body();
        other[1234] ^= 1;
        let (url, _) = serve(other, vec![Reply::Normal]);
        let (result, _) = get(&url, &file(&body()), &target, &Stop::default());
        assert!(matches!(result, Err(DownloadError::Damaged)), "{result:?}");
        assert_eq!(fs::read_dir(&temp.0).unwrap().count(), 0);
    }

    #[test]
    fn a_larger_file_than_announced_is_refused() {
        let temp = Temp::new();
        let mut larger = body();
        larger.extend([0; 200_000]);
        let (url, _) = serve(larger, vec![Reply::Normal]);
        let (result, _) = get(&url, &file(&body()), &temp.0.join("m"), &Stop::default());
        assert!(matches!(result, Err(DownloadError::Damaged)), "{result:?}");
        assert!(!temp.0.join("m").exists());
    }

    #[test]
    fn stopping_keeps_what_has_arrived() {
        let temp = Temp::new();
        let target = temp.0.join("m.gguf");
        let (url, _) = serve(body(), vec![Reply::Normal]);
        let stop = Stop::default();
        let result = fetch(&agent(), &url, &file(&body()), &target, &stop, &mut |n| {
            if n > 0 {
                stop.stop();
            }
        });
        assert!(matches!(result, Err(DownloadError::Cancelled)));
        assert!(!target.exists());
        assert!(fs::metadata(part_path(&target)).unwrap().len() > 0);
    }

    #[test]
    fn a_missing_file_gives_up_in_the_end() {
        let temp = Temp::new();
        let stop = Stop::default();
        let (url, _) = serve(body(), vec![Reply::Status(404); 2]);
        let later = stop.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            later.stop();
        });
        let (result, _) = get(&url, &file(&body()), &temp.0.join("m"), &stop);
        assert!(result.is_err());
    }

    #[test]
    fn too_little_space_is_noticed_before_downloading() {
        let temp = Temp::new();
        let huge = File {
            size: 1 << 60,
            ..file(b"x")
        };
        let (result, seen) = get(
            "http://127.0.0.1:1/",
            &huge,
            &temp.0.join("m"),
            &Stop::default(),
        );
        assert!(matches!(result, Err(DownloadError::DiskFull)), "{result:?}");
        assert!(seen.is_empty());
    }
}
