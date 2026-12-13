use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use super::{Command, DEFAULT_SOCKET};
use crate::sysfs::sys_path;

/// Generous enough for `restore` after suspend; without a timeout a hung daemon blocked the client forever.
pub const TIMEOUT: Duration = Duration::from_secs(5);

/// Connects to the daemon. An error here means "no daemon": the command was never sent.
pub fn connect() -> io::Result<UnixStream> {
    connect_to(&sys_path(DEFAULT_SOCKET))
}

/// Like `connect`, but to a specific socket (`rogctl --socket`, tests only); the path is used as-is.
pub fn connect_to(path: &Path) -> io::Result<UnixStream> {
    let stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    Ok(stream)
}

/// Sends `cmd` over an open connection. `Err` = transport failure (the daemon may have applied it);
/// `Ok(Err(msg))` = the daemon replied `ERR`.
pub fn request(mut stream: UnixStream, cmd: &Command) -> io::Result<Result<String, String>> {
    stream.write_all(format!("{cmd}\n").as_bytes())?;
    let mut resp = String::new();
    stream.read_to_string(&mut resp)?;
    parse_reply(&resp)
}

/// `connect` + `request`.
pub fn send(cmd: &Command) -> io::Result<Result<String, String>> {
    request(connect()?, cmd)
}

fn parse_reply(resp: &str) -> io::Result<Result<String, String>> {
    if let Some(body) = resp.strip_prefix("OK\n") {
        Ok(Ok(body.trim_end().to_string()))
    } else if let Some(body) = resp.strip_prefix("ERR\n") {
        Ok(Err(body.trim_end().to_string()))
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("invalid reply from the daemon: {resp:?}"),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sysfs::fake::FakeRoot;
    use std::io::{BufRead, BufReader};
    use std::os::unix::net::UnixListener;
    use std::thread;

    #[test]
    fn speaks_the_protocol() {
        let r = FakeRoot::new();
        assert_eq!(send(&Command::Status).unwrap_err().kind(), io::ErrorKind::NotFound);
        r.mkdir("/run");
        let listener = UnixListener::bind(r.path(DEFAULT_SOCKET)).unwrap();
        let srv = thread::spawn(move || {
            let mut seen = Vec::new();
            for reply in ["OK\ndone\nok\n\n", "ERR\nbad\n", "weird"] {
                let (s, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(&s).read_line(&mut line).unwrap();
                seen.push(line);
                (&s).write_all(reply.as_bytes()).unwrap();
            }
            seen
        });
        assert_eq!(send(&Command::ProfileGet).unwrap(), Ok("done\nok".into()));
        assert_eq!(send(&Command::AuraBrightness(2)).unwrap(), Err("bad".into()));
        assert_eq!(send(&Command::FanAuto).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(srv.join().unwrap(), ["profile get\n", "aura brightness 2\n", "fan auto\n"]);
    }

    #[test]
    fn silent_daemon_times_out_instead_of_hanging() {
        let r = FakeRoot::new();
        r.mkdir("/run");
        let listener = UnixListener::bind(r.path(DEFAULT_SOCKET)).unwrap();
        let t = std::time::Instant::now();
        let err = send(&Command::Status).unwrap_err();
        drop(listener);
        assert!(matches!(err.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut), "{err:?}");
        assert!(t.elapsed() >= TIMEOUT && t.elapsed() < TIMEOUT * 2);
    }
}
