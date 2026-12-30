//! One window for each user: a second start hands its words to the first.
use crate::app::lock;
use std::{
    fs::{self, File, TryLockError},
    io::{self, BufRead, BufReader, Read, Write},
    net::Shutdown,
    os::{
        fd::OwnedFd,
        unix::{
            fs::{FileTypeExt, MetadataExt},
            net::{UnixListener, UnixStream},
        },
    },
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

const MAX_PACKET: usize = 1 << 20;
const ACK: &[u8; 3] = b"ok\n";

pub enum Place {
    First(Option<Endpoint>),
    /// The other one has it.
    Handed,
    /// Retrying an unconfirmed delivery could open the same files twice.
    Unconfirmed,
}

pub struct Endpoint {
    at: UnixListener,
    path: PathBuf,
    identity: (u64, u64),
    // Keep the lock inode in place so all contenders lock the same file.
    _lock: File,
}

fn identity(path: &Path) -> io::Result<(u64, u64)> {
    let m = path.symlink_metadata()?;
    if !m.file_type().is_socket() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "not a socket"));
    }
    Ok((m.dev(), m.ino()))
}

impl Drop for Endpoint {
    fn drop(&mut self) {
        // A new owner may have replaced our entry.
        if identity(&self.path).ok() == Some(self.identity) {
            let _ = fs::remove_file(&self.path);
        }
    }
}

// A peer sending one byte at a time must not renew its timeout on each read.
struct Transfer<'a> {
    peer: &'a UnixStream,
    until: Instant,
}

impl Transfer<'_> {
    fn remaining(&self) -> io::Result<Duration> {
        self.until.checked_duration_since(Instant::now()).ok_or(io::ErrorKind::TimedOut.into())
    }
}

impl Read for Transfer<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.peer.set_read_timeout(Some(self.remaining()?))?;
        self.peer.read(buf)
    }
}

impl Write for Transfer<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.peer.set_write_timeout(Some(self.remaining()?))?;
        self.peer.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.peer.flush()
    }
}

fn hand(peer: UnixStream, words: &[String]) -> io::Result<()> {
    // With this the compositor lets the other window come to the front.
    let token =
        ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"].iter().find_map(|k| std::env::var(k).ok()).unwrap_or_default();
    let mut packet = serde_json::to_vec(&(words, token))?;
    packet.push(b'\n');
    if packet.len() > MAX_PACKET {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "too many arguments"));
    }
    let mut io = Transfer { peer: &peer, until: Instant::now() + Duration::from_secs(5) };
    io.write_all(&packet)?;
    let mut said = [0; 3];
    io.read_exact(&mut said)?;
    if &said != ACK {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected reply"));
    }
    Ok(())
}

/// Without a runtime folder there is no safe place to meet: then each is the first.
pub fn claim(id: &str, words: &[String]) -> Place {
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty()) else { return Place::First(None) };
    claim_in(Path::new(&dir), id, words).unwrap_or_else(|e| {
        eprintln!("Rt: cannot listen for another start of {id}: {e}");
        Place::First(None)
    })
}

fn claim_in(dir: &Path, id: &str, words: &[String]) -> io::Result<Place> {
    if id.is_empty() || id.contains('/') {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "expected an application ID"));
    }
    let path = dir.join(format!("{id}.sock"));
    let lock_path = dir.join(format!("{id}.lock"));
    if lock_path.symlink_metadata().is_ok_and(|m| !m.is_file()) {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "expected a regular lock file"));
    }
    let file = File::options().create(true).append(true).open(lock_path)?;
    for _ in 0..40 {
        match file.try_lock() {
            Ok(()) => {
                // A crashed app can leave a socket. Never unlink an unrelated file.
                if identity(&path).is_ok()
                    && matches!(UnixStream::connect(&path), Err(e) if e.kind() == io::ErrorKind::ConnectionRefused)
                {
                    fs::remove_file(&path)?;
                }
                let at = UnixListener::bind(&path)?;
                return Ok(Place::First(Some(Endpoint { at, identity: identity(&path)?, path, _lock: file })));
            }
            Err(TryLockError::Error(e)) => return Err(e),
            Err(TryLockError::WouldBlock) => {}
        }
        if let Ok(peer) = UnixStream::connect(&path) {
            return Ok(match hand(peer, words) {
                Ok(()) => Place::Handed,
                Err(e) => {
                    eprintln!("Rt: {id} did not confirm the handoff: {e}");
                    Place::Unconfirmed
                }
            });
        }
        thread::sleep(Duration::from_millis(50)); // it is only just starting
    }
    Err(io::Error::new(io::ErrorKind::TimedOut, "another instance does not answer"))
}

fn receive(peer: &UnixStream, act: &impl Fn(Vec<String>, String) -> bool) -> io::Result<()> {
    let mut io = Transfer { peer, until: Instant::now() + Duration::from_secs(2) };
    let mut line = Vec::new();
    BufReader::new((&mut io).take(MAX_PACKET as u64)).read_until(b'\n', &mut line)?;
    if line.last() == Some(&b'\n') {
        let (words, token) = serde_json::from_slice(&line)?;
        if act(words, token) {
            io.write_all(ACK)?;
        }
    }
    Ok(())
}

pub struct Server {
    // The descriptor blocked in accept or read. None means shutdown.
    current: Arc<Mutex<Option<UnixStream>>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(socket) = lock(&self.current).take() {
            let _ = socket.shutdown(Shutdown::Both);
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub fn listen(endpoint: Endpoint, act: impl Fn(Vec<String>, String) -> bool + Send + 'static) -> io::Result<Server> {
    // Linux shutdown wakes accept on a listening stream socket too. Rust
    // exposes that operation on UnixStream, so keep a duplicate for shutdown.
    let listener = UnixStream::from(OwnedFd::from(endpoint.at.try_clone()?));
    let current = Arc::new(Mutex::new(Some(listener)));
    let blocked = current.clone();
    let worker = thread::Builder::new().name("rt-open".into()).spawn(move || {
        for incoming in endpoint.at.incoming() {
            let peer = match incoming {
                Ok(peer) => peer,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            let Ok(copy) = peer.try_clone() else { continue };
            let Some(listener) = lock(&blocked).replace(copy) else { break };
            let _ = receive(&peer, &act);
            if lock(&blocked).replace(listener).is_none() {
                break;
            }
        }
    })?;
    Ok(Server { current, worker: Some(worker) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::unix::fs::symlink, sync::mpsc};

    struct Runtime(PathBuf);

    impl Runtime {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("rt-{}-{name}", std::process::id()));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }

        fn claim(&self) -> Endpoint {
            let Place::First(Some(endpoint)) = claim_in(&self.0, "a", &[]).unwrap() else {
                panic!("unexpected secondary launch")
            };
            endpoint
        }
    }

    impl Drop for Runtime {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn stopping_wakes_a_partial_request_and_releases_the_address_and_lock() {
        let folder = Runtime::new("stop");
        let (tx, rx) = mpsc::channel();
        let server = listen(folder.claim(), move |words, _| tx.send(words).is_ok()).unwrap();
        let words = vec!["tea".to_owned(), "milk\nand toast".to_owned()];
        assert!(matches!(claim_in(&folder.0, "a", &words).unwrap(), Place::Handed));
        assert_eq!(rx.recv().unwrap(), words);

        let path = folder.0.join("a.sock");
        let mut peer = UnixStream::connect(&path).unwrap();
        peer.write_all(b"[").unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while lock(&server.current).as_ref().unwrap().peer_addr().is_err() {
            assert!(Instant::now() < deadline, "listener did not accept the partial request");
            thread::yield_now();
        }
        drop(server);
        assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Disconnected)));
        assert!(!path.exists());
        drop(folder.claim());
    }

    #[test]
    fn only_an_abandoned_socket_is_replaced() {
        let folder = Runtime::new("bind");
        let path = folder.0.join("a.sock");
        assert!(claim_in(&folder.0, "../a", &[]).is_err());
        let lock_path = folder.0.join("a.lock");
        symlink("other", &lock_path).unwrap();
        assert!(claim_in(&folder.0, "a", &[]).is_err());
        assert!(!folder.0.join("other").exists());
        fs::remove_file(lock_path).unwrap();
        fs::write(&path, "keep").unwrap();
        assert!(claim_in(&folder.0, "a", &[]).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "keep");
        fs::remove_file(&path).unwrap();
        symlink("other", &path).unwrap();
        assert!(claim_in(&folder.0, "a", &[]).is_err());
        assert!(path.is_symlink());
        fs::remove_file(&path).unwrap();

        let foreign = UnixListener::bind(&path).unwrap();
        assert!(claim_in(&folder.0, "a", &[]).is_err());
        drop(foreign);
        let endpoint = folder.claim();
        fs::remove_file(&path).unwrap();
        let _replacement = UnixListener::bind(&path).unwrap();
        drop(endpoint);
        assert!(path.exists());
    }

    #[test]
    fn a_failed_handoff_is_never_acknowledged_or_repeated() {
        let folder = Runtime::new("ack");
        let (tx, rx) = mpsc::channel();
        let _server = listen(folder.claim(), move |words, _| {
            tx.send(words).unwrap();
            false
        })
        .unwrap();
        assert!(matches!(claim_in(&folder.0, "a", &[]).unwrap(), Place::Unconfirmed));
        assert_eq!(rx.try_iter().count(), 1);

        let (mut a, b) = UnixStream::pair().unwrap();
        a.write_all(b"no\n").unwrap();
        assert_eq!(hand(b, &[]).unwrap_err().kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn malformed_or_truncated_packets_never_open_the_window() {
        for packet in ["[]\n", "[[1],\"x\"]\n", "[[],true]\n", "[[],\"x\"]", "[[],\"x\",0]\n"] {
            let (mut a, b) = UnixStream::pair().unwrap();
            a.write_all(packet.as_bytes()).unwrap();
            a.shutdown(Shutdown::Write).unwrap();
            let _ = receive(&b, &|_, _| panic!("accepted {packet}"));
            drop(b);
            assert_eq!(a.read(&mut [0]).unwrap(), 0);
        }
        let (_a, b) = UnixStream::pair().unwrap();
        assert_eq!(hand(b, &["x".repeat(MAX_PACKET)]).unwrap_err().kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn more_data_does_not_extend_the_transfer_deadline() {
        let (mut a, b) = UnixStream::pair().unwrap();
        a.write_all(b"ok\n").unwrap();
        let mut io = Transfer { peer: &b, until: Instant::now() - Duration::from_secs(1) };
        assert_eq!(io.read(&mut [0]).unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert_eq!(io.write(b"a").unwrap_err().kind(), io::ErrorKind::TimedOut);
    }
}
