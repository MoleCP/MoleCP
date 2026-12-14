//! The own `Redis` client (ADR 0054 addendum 2026-12-14): RESP over the module's tunnel (`127.0.0.1:<local port>`)
//! instead of `redis-cli`, which has no official Windows build (ADR 0064). Used on every OS for modules without TLS;
//! `tls: require` still runs `redis-cli --tls` (the app has no TLS stack of its own).
//!
//! Only commands that passed `redis::allowed` reach [`run`] (`DatabaseConnection::redis_replies` checks them right
//! before); the client adds `HELLO` / `AUTH` / `SELECT` of the module's login itself – like `redis-cli`'s `-n` and
//! `REDISCLI_AUTH`. The password exists only in the login command's bytes, never in a log or error.

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use molecp_sql::redis::{Command, Reply};
use molecp_sql::resp::{self, Resp};
use molecp_ssh::secrets::Secret;

/// The tunnel answers at once – a server that does not accept within this time is not there.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// How the module logs in (`AUTH` / `HELLO … AUTH`) and which database it reads.
#[derive(Clone, Copy)]
pub struct Login<'a> {
    /// ACL user (`None` = the `default` user, `AUTH <password>` only).
    pub user: Option<&'a str>,
    pub password: Option<&'a Secret>,
    /// `SELECT n` after the login (`None` / 0 = the server's default database).
    pub database: Option<u32>,
}

impl std::fmt::Debug for Login<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Login")
            .field("user", &self.user)
            .field("password", &self.password.map(|_| "***"))
            .field("database", &self.database)
            .finish()
    }
}

/// A connection after login: reads replies with a byte cap and an overall deadline.
struct Conn {
    stream: TcpStream,
    buffer: Vec<u8>,
    deadline: Instant,
    max_bytes: usize,
}

impl Conn {
    fn send(&mut self, words: &[Vec<u8>]) -> Result<(), String> {
        self.send_all(&[words])
    }

    /// Writes all commands at once (a pipeline – one round trip for a key browser page).
    fn send_all(&mut self, commands: &[&[Vec<u8>]]) -> Result<(), String> {
        let mut bytes = Vec::new();
        for words in commands {
            bytes.extend_from_slice(&resp::encode(words));
        }
        let result = self.stream.write_all(&bytes);
        // the login's password must not stay in a buffer longer than needed
        bytes.fill(0);
        result.map_err(|e| io_error(&e))
    }

    fn read(&mut self) -> Result<Resp, String> {
        loop {
            match resp::decode(&self.buffer, self.max_bytes) {
                Ok(Some((value, used))) => {
                    self.buffer.drain(..used);
                    return Ok(value);
                }
                Ok(None) => {}
                Err(resp::DecodeError::TooLarge) => {
                    return Err(format!(
                        "The result is larger than {} MB and was aborted – narrow the command.",
                        self.max_bytes / 1024 / 1024
                    ));
                }
                Err(e) => return Err(e.to_string() + " – is the module's target a Redis server without TLS?"),
            }
            let left = self.deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err("Redis did not answer in time – the command was aborted.".into());
            }
            self.stream.set_read_timeout(Some(left)).map_err(|e| io_error(&e))?;
            let mut chunk = [0u8; 16 * 1024];
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err("Redis closed the connection".into()),
                Ok(n) => self.buffer.extend_from_slice(&chunk[..n]),
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                    return Err("Redis did not answer in time – the command was aborted.".into());
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(io_error(&e)),
            }
        }
    }
}

fn io_error(e: &std::io::Error) -> String {
    format!("Redis connection failed: {e}")
}

fn words(parts: &[&[u8]]) -> Vec<Vec<u8>> {
    parts.iter().map(|p| p.to_vec()).collect()
}

/// `HELLO 3` with the login (Redis 6+: maps come back as maps, like `redis-cli --json`); a server without `HELLO`
/// gets `AUTH` and stays on RESP2. `Err` = connection or login failed – the server's text (`WRONGPASS …`).
fn login(conn: &mut Conn, login: Login<'_>) -> Result<(), String> {
    let user = login.user.filter(|u| !u.is_empty()).unwrap_or("default");
    let mut hello = words(&[b"HELLO", b"3"]);
    if let Some(password) = login.password {
        hello.extend(words(&[b"AUTH", user.as_bytes(), password.expose().as_bytes()]));
    }
    conn.send(&hello)?;
    // the password must not outlive the request
    for word in &mut hello {
        word.fill(0);
    }
    match conn.read()? {
        Resp::Error(e) if is_unknown_command(&e) => {
            if let Some(password) = login.password {
                let mut auth = if user == "default" {
                    words(&[b"AUTH", password.expose().as_bytes()])
                } else {
                    words(&[b"AUTH", user.as_bytes(), password.expose().as_bytes()])
                };
                conn.send(&auth)?;
                for word in &mut auth {
                    word.fill(0);
                }
                if let Resp::Error(e) = conn.read()? {
                    return Err(format!("AUTH failed: {e}"));
                }
            }
        }
        Resp::Error(e) => return Err(format!("AUTH failed: {e}")),
        _ => {}
    }
    if let Some(n) = login.database.filter(|n| *n != 0) {
        conn.send(&words(&[b"SELECT", n.to_string().as_bytes()]))?;
        if let Resp::Error(e) = conn.read()? {
            return Err(format!("Database {n}: {e}"));
        }
    }
    Ok(())
}

/// `HELLO` missing (Redis < 6) or RESP3 refused – fall back to `AUTH` on RESP2.
fn is_unknown_command(error: &str) -> bool {
    error.starts_with("ERR unknown command") || error.starts_with("NOPROTO")
}

/// Runs checked commands as one pipeline on a fresh connection: one [`Reply`] per command (errors of single
/// commands are replies). `Err` = the connection or the login failed. Blocking – call off the UI thread.
pub fn run(
    port: u16,
    login_as: Login<'_>,
    commands: &[Command],
    raw_keys: bool,
    timeout: Duration,
    max_bytes: usize,
) -> Result<Vec<Reply>, String> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT)
        .map_err(|e| format!("Could not connect to Redis at 127.0.0.1:{port}: {e}"))?;
    let _ = stream.set_nodelay(true);
    stream.set_write_timeout(Some(timeout)).map_err(|e| io_error(&e))?;
    let mut conn = Conn {
        stream,
        buffer: Vec::new(),
        deadline: Instant::now() + timeout,
        max_bytes,
    };
    login(&mut conn, login_as)?;
    let all: Vec<&[Vec<u8>]> = commands.iter().map(|c| c.words.as_slice()).collect();
    conn.send_all(&all)?;
    let mut replies = Vec::with_capacity(commands.len());
    for command in commands {
        let value = conn.read()?;
        replies.push(molecp_sql::redis::reply_of(command, value, raw_keys));
    }
    let _ = conn.stream.shutdown(std::net::Shutdown::Both);
    Ok(replies)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A scripted server: reads until it saw `expect` requests (each a RESP array), answers with `answer`.
    fn server(answers: Vec<&'static [u8]>) -> (u16, std::thread::JoinHandle<Vec<u8>>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut seen = Vec::new();
            let mut buffer = Vec::new();
            for answer in answers {
                loop {
                    if let Ok(Some((_, used))) = resp::decode(&buffer, 1 << 20) {
                        seen.extend(buffer.drain(..used));
                        break;
                    }
                    let mut chunk = [0u8; 1024];
                    let n = socket.read(&mut chunk).unwrap();
                    if n == 0 {
                        return seen;
                    }
                    buffer.extend_from_slice(&chunk[..n]);
                }
                socket.write_all(answer).unwrap();
            }
            seen
        });
        (port, handle)
    }

    #[test]
    fn logs_in_selects_and_pipelines() {
        let (port, handle) = server(vec![
            b"%1\r\n+server\r\n+redis\r\n",
            b"+OK\r\n",
            b"$1\r\nv\r\n",
            b"%1\r\n$1\r\nf\r\n$1\r\nx\r\n",
        ]);
        let password = Secret::new("pw".into());
        let login = Login {
            user: Some("reader"),
            password: Some(&password),
            database: Some(2),
        };
        let commands = [Command::new(&[b"GET", b"k"]), Command::new(&[b"HGETALL", b"h"])];
        let replies = run(port, login, &commands, false, Duration::from_secs(5), 1 << 20).unwrap();
        assert_eq!(replies[0].as_str(), Some("v"));
        assert!(matches!(&replies[1], Reply::Value(molecp_sql::mongo::Doc::Object(m)) if m.len() == 1));
        let seen = String::from_utf8(handle.join().unwrap()).unwrap();
        assert!(seen.starts_with("*5\r\n$5\r\nHELLO\r\n$1\r\n3\r\n$4\r\nAUTH\r\n$6\r\nreader\r\n$2\r\npw\r\n"));
        assert!(seen.contains("$6\r\nSELECT\r\n$1\r\n2\r\n"));
    }

    #[test]
    fn old_servers_get_auth_and_refusals_name_the_cause() {
        let (port, handle) = server(vec![b"-ERR unknown command 'HELLO'\r\n", b"-WRONGPASS bad\r\n"]);
        let password = Secret::new("pw".into());
        let login = Login {
            user: None,
            password: Some(&password),
            database: None,
        };
        let error = run(
            port,
            login,
            &[Command::new(&[b"PING"])],
            false,
            Duration::from_secs(5),
            1024,
        )
        .unwrap_err();
        assert_eq!(error, "AUTH failed: WRONGPASS bad");
        assert!(molecp_sql::redis::is_access_denied(&error));
        let seen = String::from_utf8(handle.join().unwrap()).unwrap();
        assert!(seen.ends_with("*2\r\n$4\r\nAUTH\r\n$2\r\npw\r\n"), "{seen}");
    }

    #[test]
    fn foreign_services_and_big_answers_are_errors() {
        let (port, _handle) = server(vec![b"HTTP/1.1 400 Bad Request\r\n\r\n"]);
        let login = Login {
            user: None,
            password: None,
            database: None,
        };
        let error = run(
            port,
            login,
            &[Command::new(&[b"PING"])],
            false,
            Duration::from_secs(5),
            1024,
        )
        .unwrap_err();
        assert!(error.contains("not Redis protocol"), "{error}");
        let (port, _handle) = server(vec![b"+OK\r\n", b"$5000\r\n"]);
        let error = run(
            port,
            login,
            &[Command::new(&[b"GET", b"k"])],
            false,
            Duration::from_secs(5),
            1024,
        )
        .unwrap_err();
        assert!(error.contains("larger than"), "{error}");
    }
}
