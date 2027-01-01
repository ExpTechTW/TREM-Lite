//! One copy of the app at a time: a second launch brings the first one's
//! window up, and ends.
//!
//! The first holds a lock on a file, which the system lets go of however the
//! app ends, and listens on this machine alone. Beside the lock it writes
//! where, and a word that only someone who can read the file knows.

use std::fs::{self, File, TryLockError};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const ANSWER: &str = "ok";
/// How long to wait for the other copy: to answer, or to finish ending.
const PATIENCE: Duration = Duration::from_secs(5);
const TRY_EVERY: Duration = Duration::from_millis(100);
const CALL: Duration = Duration::from_millis(500);

/// Held for the app's life, or until it is about to start itself anew.
static LOCK: Mutex<Option<File>> = Mutex::new(None);

/// Whether this is the only copy. If not, the other one has been told.
/// Without a place for the lock the app runs anyway.
pub fn claim(dir: &Path) -> bool {
    if let Err(e) = fs::create_dir_all(dir) {
        eprintln!("no directory for the instance lock: {e}");
        return true;
    }
    let path = dir.join("instance.lock");
    let file = File::options().create(true).append(true).open(path);
    let file = match file {
        Ok(file) => file,
        Err(e) => {
            eprintln!("no instance lock: {e}");
            return true;
        }
    };
    let since = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => {
                *LOCK.lock().unwrap() = Some(file);
                return true;
            }
            Err(TryLockError::Error(e)) => {
                eprintln!("the instance lock cannot be used: {e}");
                return true;
            }
            // The other copy may be on its way out, and not answer.
            Err(TryLockError::WouldBlock) => {
                if call(dir).is_some() || since.elapsed() > PATIENCE {
                    return false;
                }
                std::thread::sleep(TRY_EVERY);
            }
        }
    }
}

/// Lets a new copy start in this one's place.
pub fn release() {
    LOCK.lock().unwrap().take();
}

/// Tells the running copy that it was started again, and with what.
fn call(dir: &Path) -> Option<()> {
    let note = fs::read_to_string(dir.join("instance")).ok()?;
    let (port, word) = note.split_once(' ')?;
    let at = SocketAddr::from((Ipv4Addr::LOCALHOST, port.parse().ok()?));
    let mut stream = TcpStream::connect_timeout(&at, CALL).ok()?;
    stream.set_read_timeout(Some(CALL)).ok()?;
    let args: Vec<_> = std::env::args().skip(1).collect();
    writeln!(stream, "{word}\t{}", args.join(" ")).ok()?;
    let mut answer = String::new();
    BufReader::new(stream).read_line(&mut answer).ok()?;
    (answer.trim() == ANSWER).then_some(())
}

/// Hears of second launches, with their arguments, on a thread of its own.
pub fn listen(dir: &Path, on_launch: impl Fn(&str) + Send + 'static) {
    if let Err(e) = try_listen(dir, on_launch) {
        log::warn!(target: "app", "再次啟動時無法叫出這個視窗：{e}");
    }
}

fn try_listen(dir: &Path, on_launch: impl Fn(&str) + Send + 'static) -> std::io::Result<()> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let word = word();
    let note = dir.join("instance");
    // Made anew, so that nobody else's rights to an old one are kept.
    let _ = fs::remove_file(&note);
    let mut options = File::options();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(note)?;
    write!(file, "{} {word}", listener.local_addr()?.port())?;

    std::thread::Builder::new()
        .name("trem-instance".into())
        .spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(CALL));
                let mut line = String::new();
                let heard = BufReader::new((&stream).take(4096)).read_line(&mut line);
                let args = line.trim_end_matches('\n').split_once('\t');
                if let (Ok(_), Some((said, args))) = (heard, args) {
                    if said == word {
                        let _ = writeln!(stream, "{ANSWER}");
                        on_launch(args);
                    }
                }
            }
        })?;
    Ok(())
}

/// 128 bits nobody can guess: the keys std seeds its hash maps with come from
/// the system's random source.
fn word() -> String {
    use std::hash::{BuildHasher, RandomState};
    let half = || RandomState::new().hash_one(std::process::id());
    format!("{:016x}{:016x}", half(), half())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn a_second_launch_reaches_the_first() {
        let dir = std::env::temp_dir().join(format!("trem-instance-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        assert!(call(&dir).is_none(), "nobody is there yet");

        let (tx, rx) = mpsc::channel();
        try_listen(&dir, move |args| tx.send(args.to_string()).unwrap()).unwrap();
        assert!(call(&dir).is_some());
        assert!(rx.recv_timeout(CALL).is_ok());

        // Someone who has not read the word is not heard.
        let note = fs::read_to_string(dir.join("instance")).unwrap();
        let port = note.split_once(' ').unwrap().0;
        fs::write(dir.join("instance"), format!("{port} wrong")).unwrap();
        assert!(call(&dir).is_none());
        assert!(rx.try_recv().is_err());
        let _ = fs::remove_dir_all(dir);
    }
}
