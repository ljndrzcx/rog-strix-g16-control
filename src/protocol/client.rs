use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use super::{Command, DEFAULT_SOCKET, LEGACY_SOCKET};
use crate::sysfs::sys_path;

/// Holgado para `restore` tras suspender; sin timeout un daemon colgado bloqueaba al cliente para siempre.
pub const TIMEOUT: Duration = Duration::from_secs(5);

/// Conecta con el daemon. Un error aquí significa "no hay daemon": el comando no llegó a enviarse.
pub fn connect() -> io::Result<UnixStream> {
    match connect_to(&sys_path(DEFAULT_SOCKET)) {
        // Solo si no existe el socket nuevo: un daemon viejo (pre-rogd) puede seguir escuchando en la ruta antigua.
        Err(e) if e.kind() == io::ErrorKind::NotFound => connect_to(&sys_path(LEGACY_SOCKET)).map_err(|_| e),
        r => r,
    }
}

/// Como `connect`, pero a un socket concreto (`rogctl --socket`, solo pruebas); la ruta se usa tal cual.
pub fn connect_to(path: &Path) -> io::Result<UnixStream> {
    let stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    Ok(stream)
}

/// Envía `cmd` por una conexión abierta. `Err` = fallo de transporte (el daemon pudo haberlo aplicado);
/// `Ok(Err(msg))` = el daemon respondió `ERR`.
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
            format!("respuesta inválida del daemon: {resp:?}"),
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
            for reply in ["OK\nhecho\nya\n\n", "ERR\nmal\n", "raro"] {
                let (s, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(&s).read_line(&mut line).unwrap();
                seen.push(line);
                (&s).write_all(reply.as_bytes()).unwrap();
            }
            seen
        });
        assert_eq!(send(&Command::ProfileGet).unwrap(), Ok("hecho\nya".into()));
        assert_eq!(send(&Command::AuraBrightness(2)).unwrap(), Err("mal".into()));
        assert_eq!(send(&Command::FanAuto).unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert_eq!(srv.join().unwrap(), ["profile get\n", "aura brightness 2\n", "fan auto\n"]);
    }

    #[test]
    fn falls_back_to_legacy_socket_only_when_new_one_is_missing() {
        let r = FakeRoot::new();
        r.mkdir("/run");
        let legacy = UnixListener::bind(r.path(LEGACY_SOCKET)).unwrap();
        let srv = thread::spawn(move || {
            let (s, _) = legacy.accept().unwrap();
            BufReader::new(&s).read_line(&mut String::new()).unwrap();
            (&s).write_all(b"OK\nviejo\n").unwrap();
        });
        assert_eq!(send(&Command::Status).unwrap(), Ok("viejo".into()));
        srv.join().unwrap();
        // Con el socket nuevo presente se usa siempre ese, aunque el viejo siga ahí.
        let new = UnixListener::bind(r.path(DEFAULT_SOCKET)).unwrap();
        let srv = thread::spawn(move || {
            let (s, _) = new.accept().unwrap();
            BufReader::new(&s).read_line(&mut String::new()).unwrap();
            (&s).write_all(b"OK\nnuevo\n").unwrap();
        });
        assert_eq!(send(&Command::Status).unwrap(), Ok("nuevo".into()));
        srv.join().unwrap();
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
