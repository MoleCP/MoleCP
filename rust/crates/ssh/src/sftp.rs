//! Minimal SFTP version 3 codec (draft-ietf-secsh-filexfer-02, what OpenSSH's sftp-server speaks) for the own client
//! over `ssh -s <alias> sftp` – used by the SFTP browser (ADR 0026).
//! No FUSE, no `sftp` batch parsing: listings come with structured attributes. The process, pipes, request ids,
//! waiters and transfers (`SFTPClient`, `TransferCounter`) belong to the engine.

use std::collections::HashMap;
use std::fmt;
use std::time::{Duration, SystemTime};

/// Packet types, flags and status codes of SFTP v3.
pub mod codes {
    pub const INIT: u8 = 1;
    pub const VERSION: u8 = 2;
    pub const OPEN: u8 = 3;
    pub const CLOSE: u8 = 4;
    pub const READ: u8 = 5;
    pub const WRITE: u8 = 6;
    pub const LSTAT: u8 = 7;
    pub const OPENDIR: u8 = 11;
    pub const READDIR: u8 = 12;
    pub const REMOVE: u8 = 13;
    pub const MKDIR: u8 = 14;
    pub const RMDIR: u8 = 15;
    pub const REALPATH: u8 = 16;
    pub const STAT: u8 = 17;
    pub const RENAME: u8 = 18;
    pub const EXTENDED: u8 = 200;

    pub const STATUS: u8 = 101;
    pub const HANDLE: u8 = 102;
    pub const DATA: u8 = 103;
    pub const NAME: u8 = 104;
    pub const ATTRS: u8 = 105;

    pub const READ_FLAG: u32 = 0x01;
    pub const WRITE_FLAG: u32 = 0x02;
    pub const CREATE: u32 = 0x08;
    pub const TRUNCATE: u32 = 0x10;
    pub const EXCLUSIVE: u32 = 0x20;

    pub const OK: u32 = 0;
    pub const EOF: u32 = 1;
    pub const NO_SUCH_FILE: u32 = 2;
    pub const PERMISSION_DENIED: u32 = 3;
    pub const FAILURE: u32 = 4;
    pub const OP_UNSUPPORTED: u32 = 8;
}

/// Upper bound for one packet from the server (OpenSSH sends at most 256 KB). Anything bigger is garbage –
/// e.g. text a shell startup file printed into the subsystem's stdout.
pub const MAX_PACKET: usize = 4 * 1024 * 1024;
/// Bytes per READ/WRITE request and requests in flight (like OpenSSH's sftp: 32 KB, many outstanding).
pub const CHUNK: usize = 32 * 1024;
pub const DEPTH: usize = 32;
/// Most names accepted in one NAME response.
pub const MAX_NAMES: u32 = 100_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SftpError {
    Status {
        code: u32,
        message: String,
        path: Option<String>,
    },
    Closed(String),
    Protocol(String),
    Cancelled,
}

impl SftpError {
    pub fn is_no_such_file(&self) -> bool {
        matches!(
            self,
            SftpError::Status {
                code: codes::NO_SUCH_FILE,
                ..
            }
        )
    }

    /// Error for a response that is not the expected one (`SFTPClient.error(_:path:)`).
    pub fn unexpected(response: &Response, path: Option<&str>) -> Self {
        match response {
            Response::Status { code, message } => SftpError::Status {
                code: *code,
                message: message.clone(),
                path: path.map(str::to_owned),
            },
            _ => SftpError::Protocol("unexpected response".to_owned()),
        }
    }
}

impl fmt::Display for SftpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SftpError::Status { code, message, path } => {
                let text = match *code {
                    codes::NO_SUCH_FILE => "No such file or folder".to_owned(),
                    codes::PERMISSION_DENIED => "Permission denied".to_owned(),
                    codes::OP_UNSUPPORTED => "Not supported by the server".to_owned(),
                    _ if message.is_empty() => format!("Failed (SFTP status {code})"),
                    _ => message.clone(),
                };
                match path {
                    Some(path) => write!(f, "{text}: {path}"),
                    None => f.write_str(&text),
                }
            }
            SftpError::Closed(message) => f.write_str(message),
            SftpError::Protocol(message) => write!(f, "SFTP protocol error: {message}"),
            SftpError::Cancelled => f.write_str("Cancelled"),
        }
    }
}

impl std::error::Error for SftpError {}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Attributes {
    pub size: Option<u64>,
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub permissions: Option<u32>,
    pub atime: Option<u32>,
    pub mtime: Option<u32>,
}

impl Attributes {
    fn file_type(&self) -> Option<u32> {
        self.permissions.map(|p| p & 0o170_000)
    }

    pub fn is_directory(&self) -> bool {
        self.file_type() == Some(0o040_000)
    }

    pub fn is_symlink(&self) -> bool {
        self.file_type() == Some(0o120_000)
    }

    pub fn is_regular_file(&self) -> bool {
        self.file_type() == Some(0o100_000)
    }

    pub fn modified(&self) -> Option<SystemTime> {
        self.mtime
            .map(|t| SystemTime::UNIX_EPOCH + Duration::from_secs(u64::from(t)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FileKind {
    Directory,
    File,
    Symlink,
    Other,
}

/// One entry of a listing.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RemoteFile {
    pub name: String,
    pub attributes: Attributes,
}

impl RemoteFile {
    pub fn kind(&self) -> FileKind {
        let a = &self.attributes;
        if a.is_directory() {
            FileKind::Directory
        } else if a.is_symlink() {
            FileKind::Symlink
        } else if a.is_regular_file() || a.permissions.is_none() {
            FileKind::File
        } else {
            FileKind::Other
        }
    }

    pub fn is_hidden(&self) -> bool {
        self.name.starts_with('.')
    }

    pub fn sort_size(&self) -> u64 {
        if self.kind() == FileKind::Directory {
            0
        } else {
            self.attributes.size.unwrap_or(0)
        }
    }

    /// None sorts first.
    pub fn sort_date(&self) -> Option<SystemTime> {
        self.attributes.modified()
    }

    /// `drwxr-xr-x` like `ls -l`.
    pub fn permissions_text(&self) -> String {
        let Some(mode) = self.attributes.permissions else {
            return String::new();
        };
        let type_char = match self.kind() {
            FileKind::Directory => 'd',
            FileKind::Symlink => 'l',
            FileKind::File => '-',
            FileKind::Other => '?',
        };
        std::iter::once(type_char)
            .chain(
                "rwxrwxrwx"
                    .chars()
                    .enumerate()
                    .map(|(i, c)| if mode & (1 << (8 - i)) != 0 { c } else { '-' }),
            )
            .collect()
    }
}

/// Remote paths (always `/`-separated) and the checks for untrusted remote names.
pub mod path {
    pub fn join(directory: &str, name: &str) -> String {
        if directory.is_empty() || directory == "." {
            return name.to_owned();
        }
        if directory.ends_with('/') {
            format!("{directory}{name}")
        } else {
            format!("{directory}/{name}")
        }
    }

    fn trim_one_slash(path: &str) -> &str {
        if path.chars().count() > 1 {
            path.strip_suffix('/').unwrap_or(path)
        } else {
            path
        }
    }

    pub fn parent(path: &str) -> String {
        let trimmed = trim_one_slash(path);
        match trimmed.rfind('/') {
            None => ".".to_owned(),
            Some(0) => "/".to_owned(),
            Some(slash) => trimmed[..slash].to_owned(),
        }
    }

    pub fn last_component(path: &str) -> String {
        let trimmed = trim_one_slash(path);
        crate::text::split_nonempty(trimmed, '/')
            .next_back()
            .unwrap_or(trimmed)
            .to_owned()
    }

    /// A name from the server (or typed by the user) that may become a file name: no `.`/`..`, no `/`, no NUL or
    /// other control characters – a listing could otherwise make a download write outside the target folder.
    pub fn is_safe_name(name: &str) -> bool {
        !name.is_empty()
            && name != "."
            && name != ".."
            && !name.contains('/')
            && !molecp_core::text::has_control_characters(name)
            && !name.contains('\0')
    }
}

/// Length prefix of a byte string. SFTP lengths are 32 bit; nothing the app sends comes near it (32 KB chunks),
/// so saturating only guards an impossible case instead of panicking.
fn length_u32(len: usize) -> u32 {
    u32::try_from(len).unwrap_or(u32::MAX)
}

/// Builds packets (big-endian integers, length-prefixed strings).
#[derive(Debug, Clone, Default)]
pub struct Writer {
    pub data: Vec<u8>,
}

impl Writer {
    pub fn byte(&mut self, value: u8) {
        self.data.push(value);
    }

    pub fn uint32(&mut self, value: u32) {
        self.data.extend_from_slice(&value.to_be_bytes());
    }

    pub fn uint64(&mut self, value: u64) {
        self.data.extend_from_slice(&value.to_be_bytes());
    }

    pub fn bytes(&mut self, value: &[u8]) {
        self.uint32(length_u32(value.len()));
        self.data.extend_from_slice(value);
    }

    pub fn string(&mut self, value: &str) {
        self.bytes(value.as_bytes());
    }

    pub fn attributes(&mut self, value: &Attributes) {
        let mut flags: u32 = 0;
        if value.size.is_some() {
            flags |= 0x1;
        }
        if value.uid.is_some() && value.gid.is_some() {
            flags |= 0x2;
        }
        if value.permissions.is_some() {
            flags |= 0x4;
        }
        if value.atime.is_some() && value.mtime.is_some() {
            flags |= 0x8;
        }
        self.uint32(flags);
        if let Some(size) = value.size {
            self.uint64(size);
        }
        if let (Some(uid), Some(gid)) = (value.uid, value.gid) {
            self.uint32(uid);
            self.uint32(gid);
        }
        if let Some(permissions) = value.permissions {
            self.uint32(permissions);
        }
        if let (Some(atime), Some(mtime)) = (value.atime, value.mtime) {
            self.uint32(atime);
            self.uint32(mtime);
        }
    }

    /// Complete packet: length, type, request id (not for INIT), body.
    pub fn packet(packet_type: u8, id: Option<u32>, body: impl FnOnce(&mut Writer)) -> Vec<u8> {
        let mut payload = Writer::default();
        payload.byte(packet_type);
        if let Some(id) = id {
            payload.uint32(id);
        }
        body(&mut payload);
        let mut packet = Writer::default();
        packet.bytes(&payload.data);
        packet.data
    }
}

/// The requests the client sends, encoded like `SFTPClient` does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request<'a> {
    /// INIT with version 3 (no request id)
    Init,
    Realpath(&'a str),
    Stat(&'a str),
    Lstat(&'a str),
    Opendir(&'a str),
    Readdir {
        handle: &'a [u8],
    },
    Close {
        handle: &'a [u8],
    },
    /// mkdir with empty attributes
    Mkdir(&'a str),
    Rmdir(&'a str),
    Remove(&'a str),
    /// Plain SFTP v3 rename (fails if the target exists)
    Rename {
        from: &'a str,
        to: &'a str,
    },
    /// open for reading, empty attributes
    OpenRead(&'a str),
    /// open for writing (create + truncate); `permissions`: mode of a new file
    OpenWrite {
        path: &'a str,
        permissions: Option<u32>,
    },
    Read {
        handle: &'a [u8],
        offset: u64,
        length: u32,
    },
    Write {
        handle: &'a [u8],
        offset: u64,
        data: &'a [u8],
    },
}

impl Request<'_> {
    /// The packet bytes; `id` is ignored for INIT.
    pub fn encode(&self, id: u32) -> Vec<u8> {
        use codes::{
            CLOSE, CREATE, INIT, LSTAT, MKDIR, OPEN, OPENDIR, READ, READ_FLAG, READDIR, REALPATH, REMOVE, RENAME,
            RMDIR, STAT, TRUNCATE, WRITE, WRITE_FLAG,
        };
        let path_packet = |t: u8, path: &str| Writer::packet(t, Some(id), |w| w.string(path));
        match *self {
            Request::Init => Writer::packet(INIT, None, |w| w.uint32(3)),
            Request::Realpath(p) => path_packet(REALPATH, p),
            Request::Stat(p) => path_packet(STAT, p),
            Request::Lstat(p) => path_packet(LSTAT, p),
            Request::Opendir(p) => path_packet(OPENDIR, p),
            Request::Rmdir(p) => path_packet(RMDIR, p),
            Request::Remove(p) => path_packet(REMOVE, p),
            Request::Readdir { handle } => Writer::packet(READDIR, Some(id), |w| w.bytes(handle)),
            Request::Close { handle } => Writer::packet(CLOSE, Some(id), |w| w.bytes(handle)),
            Request::Mkdir(p) => Writer::packet(MKDIR, Some(id), |w| {
                w.string(p);
                w.attributes(&Attributes::default());
            }),
            Request::Rename { from, to } => Writer::packet(RENAME, Some(id), |w| {
                w.string(from);
                w.string(to);
            }),
            Request::OpenRead(p) => Writer::packet(OPEN, Some(id), |w| {
                w.string(p);
                w.uint32(READ_FLAG);
                w.attributes(&Attributes::default());
            }),
            Request::OpenWrite { path, permissions } => Writer::packet(OPEN, Some(id), |w| {
                w.string(path);
                w.uint32(WRITE_FLAG | CREATE | TRUNCATE);
                w.attributes(&Attributes {
                    permissions,
                    ..Attributes::default()
                });
            }),
            Request::Read { handle, offset, length } => Writer::packet(READ, Some(id), |w| {
                w.bytes(handle);
                w.uint64(offset);
                w.uint32(length);
            }),
            Request::Write { handle, offset, data } => Writer::packet(WRITE, Some(id), |w| {
                w.bytes(handle);
                w.uint64(offset);
                w.bytes(data);
            }),
        }
    }
}

/// Reads a packet body; every read is bounds-checked (the server is not trusted).
#[derive(Debug, Clone)]
pub struct Reader<'a> {
    data: &'a [u8],
    offset: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, offset: 0 }
    }

    pub fn is_at_end(&self) -> bool {
        self.offset >= self.data.len()
    }

    fn take(&mut self, count: usize) -> Result<&'a [u8], SftpError> {
        let end = self.offset.checked_add(count).filter(|end| *end <= self.data.len());
        let Some(end) = end else {
            return Err(SftpError::Protocol("truncated packet".to_owned()));
        };
        let slice = &self.data[self.offset..end];
        self.offset = end;
        Ok(slice)
    }

    pub fn byte(&mut self) -> Result<u8, SftpError> {
        Ok(self.take(1)?[0])
    }

    pub fn uint32(&mut self) -> Result<u32, SftpError> {
        Ok(self.take(4)?.iter().fold(0, |acc, b| acc << 8 | u32::from(*b)))
    }

    pub fn uint64(&mut self) -> Result<u64, SftpError> {
        Ok(self.take(8)?.iter().fold(0, |acc, b| acc << 8 | u64::from(*b)))
    }

    pub fn bytes(&mut self) -> Result<Vec<u8>, SftpError> {
        let length = self.uint32()?;
        let length = usize::try_from(length).map_err(|_| SftpError::Protocol("truncated packet".to_owned()))?;
        Ok(self.take(length)?.to_vec())
    }

    /// None for bytes that are not UTF-8 (such names are skipped by the browser).
    pub fn string(&mut self) -> Result<Option<String>, SftpError> {
        Ok(String::from_utf8(self.bytes()?).ok())
    }

    pub fn attributes(&mut self) -> Result<Attributes, SftpError> {
        let flags = self.uint32()?;
        let mut result = Attributes::default();
        if flags & 0x1 != 0 {
            result.size = Some(self.uint64()?);
        }
        if flags & 0x2 != 0 {
            result.uid = Some(self.uint32()?);
            result.gid = Some(self.uint32()?);
        }
        if flags & 0x4 != 0 {
            result.permissions = Some(self.uint32()?);
        }
        if flags & 0x8 != 0 {
            result.atime = Some(self.uint32()?);
            result.mtime = Some(self.uint32()?);
        }
        if flags & 0x8000_0000 != 0 {
            for _ in 0..self.uint32()? {
                self.bytes()?;
                self.bytes()?;
            }
        }
        Ok(result)
    }
}

/// One name of a NAME response; `name` is None when it is not UTF-8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameEntry {
    pub name: Option<String>,
    pub attributes: Attributes,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    Status {
        code: u32,
        message: String,
    },
    Handle(Vec<u8>),
    Data(Vec<u8>),
    /// names that are not UTF-8 are None
    Name(Vec<NameEntry>),
    Attrs(Attributes),
}

impl Response {
    /// Parses a response packet body (type byte first; VERSION is handled by [`parse_version`]).
    pub fn parse(body: &[u8]) -> Result<(u32, Response), SftpError> {
        let mut reader = Reader::new(body);
        let packet_type = reader.byte()?;
        let id = reader.uint32()?;
        let response = match packet_type {
            codes::STATUS => {
                let code = reader.uint32()?;
                // message and language tag are optional in very old servers
                let message = if reader.is_at_end() {
                    String::new()
                } else {
                    reader.string()?.unwrap_or_default()
                };
                Response::Status { code, message }
            }
            codes::HANDLE => Response::Handle(reader.bytes()?),
            codes::DATA => Response::Data(reader.bytes()?),
            codes::ATTRS => Response::Attrs(reader.attributes()?),
            codes::NAME => {
                let count = reader.uint32()?;
                if count > MAX_NAMES {
                    return Err(SftpError::Protocol("too many names".to_owned()));
                }
                let mut names = Vec::new();
                for _ in 0..count {
                    let name = reader.string()?;
                    reader.bytes()?; // longname (ls -l text) – not used
                    names.push(NameEntry {
                        name,
                        attributes: reader.attributes()?,
                    });
                }
                Response::Name(names)
            }
            other => return Err(SftpError::Protocol(format!("unexpected packet type {other}"))),
        };
        Ok((id, response))
    }
}

/// A packet body is the server's VERSION answer to INIT.
pub fn is_version_packet(packet: &[u8]) -> bool {
    packet.first() == Some(&codes::VERSION)
}

/// VERSION → the server's extensions (name → data; a non-UTF-8 name becomes ""). Version below 3 is an error.
pub fn parse_version(packet: &[u8]) -> Result<HashMap<String, Vec<u8>>, SftpError> {
    let mut reader = Reader::new(packet);
    reader.byte()?;
    let version = reader.uint32()?;
    if version < 3 {
        return Err(SftpError::Protocol(format!("server speaks SFTP version {version}")));
    }
    let mut extensions = HashMap::new();
    while !reader.is_at_end() {
        let name = reader.string()?.unwrap_or_default();
        extensions.insert(name, reader.bytes()?);
    }
    Ok(extensions)
}

/// Splits the byte stream from ssh's stdout into packet bodies (length prefix removed).
#[derive(Debug, Clone, Default)]
pub struct PacketBuffer {
    buffer: Vec<u8>,
}

impl PacketBuffer {
    /// Appends received bytes and returns the complete packets, plus an error when a length prefix is invalid –
    /// the packets before it are still handled, then the connection must be failed and the process terminated.
    pub fn push(&mut self, data: &[u8]) -> (Vec<Vec<u8>>, Option<SftpError>) {
        self.buffer.extend_from_slice(data);
        let mut packets = Vec::new();
        let mut problem = None;
        let mut start = 0;
        while self.buffer.len() - start >= 4 {
            let length = self.buffer[start..start + 4]
                .iter()
                .fold(0usize, |acc, b| acc << 8 | usize::from(*b));
            if length == 0 || length > MAX_PACKET {
                problem = Some(SftpError::Protocol(format!(
                    "invalid packet length {length} – does a shell startup file print text?"
                )));
                break;
            }
            if self.buffer.len() - start < 4 + length {
                break;
            }
            packets.push(self.buffer[start + 4..start + 4 + length].to_vec());
            start += 4 + length;
        }
        self.buffer.drain(..start);
        (packets, problem)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn requests_encode_as_expected() {
        assert_eq!(Request::Init.encode(99), vec![0, 0, 0, 5, codes::INIT, 0, 0, 0, 3]);
        assert_eq!(
            Request::Realpath(".").encode(7),
            vec![0, 0, 0, 10, 16, 0, 0, 0, 7, 0, 0, 0, 1, 0x2E]
        );
        let open = Request::OpenWrite {
            path: "a",
            permissions: Some(0o644),
        }
        .encode(1);
        assert_eq!(
            open,
            vec![
                0, 0, 0, 22, 3, 0, 0, 0, 1, 0, 0, 0, 1, b'a', 0, 0, 0, 0x1A, 0, 0, 0, 4, 0, 0, 1, 0xA4
            ]
        );
        let read = Request::Read {
            handle: b"h",
            offset: 1 << 32,
            length: 32768,
        }
        .encode(2);
        assert_eq!(read.len(), 4 + 1 + 4 + 5 + 8 + 4);
    }

    #[test]
    fn framing() {
        let mut buffer = PacketBuffer::default();
        let packet = Request::Realpath(".").encode(7);
        let (first, problem) = buffer.push(&packet[..6]);
        assert!(first.is_empty() && problem.is_none());
        let mut rest = packet[6..].to_vec();
        rest.extend_from_slice(&packet);
        let (packets, problem) = buffer.push(&rest);
        assert_eq!(packets.len(), 2);
        assert!(problem.is_none() && packets[0] == packet[4..]);
        let (packets, problem) = buffer.push(b"Welcome to the server\n");
        assert!(packets.is_empty());
        assert!(
            problem
                .unwrap()
                .to_string()
                .starts_with("SFTP protocol error: invalid packet length ")
        );
    }

    #[test]
    fn version_and_errors() {
        let mut w = Writer::default();
        w.byte(codes::VERSION);
        w.uint32(3);
        w.string("limits@openssh.com");
        w.string("1");
        assert!(is_version_packet(&w.data));
        assert_eq!(
            parse_version(&w.data).unwrap().get("limits@openssh.com"),
            Some(&b"1".to_vec())
        );
        let mut old = Writer::default();
        old.byte(codes::VERSION);
        old.uint32(2);
        assert_eq!(
            parse_version(&old.data).unwrap_err().to_string(),
            "SFTP protocol error: server speaks SFTP version 2"
        );
        let status = |code, message: &str| SftpError::Status {
            code,
            message: message.to_owned(),
            path: None,
        };
        assert_eq!(status(codes::FAILURE, "").to_string(), "Failed (SFTP status 4)");
        assert_eq!(status(codes::FAILURE, "disk full").to_string(), "disk full");
        assert!(status(codes::NO_SUCH_FILE, "").is_no_such_file());
        let mut old_status = Writer::default();
        old_status.byte(codes::STATUS);
        old_status.uint32(1);
        old_status.uint32(codes::EOF);
        assert_eq!(
            Response::parse(&old_status.data).unwrap().1,
            Response::Status {
                code: codes::EOF,
                message: String::new()
            }
        );
        let mut unknown = Writer::default();
        unknown.byte(99);
        unknown.uint32(1);
        assert!(Response::parse(&unknown.data).is_err());
    }

    #[test]
    fn extended_attributes_skipped() {
        let mut w = Writer::default();
        w.uint32(0x8000_0004);
        w.uint32(0o100_600);
        w.uint32(1);
        w.string("k");
        w.string("v");
        let mut r = Reader::new(&w.data);
        assert_eq!(r.attributes().unwrap().permissions, Some(0o100_600));
        assert!(r.is_at_end());
        let file = RemoteFile {
            name: ".x".to_owned(),
            attributes: Attributes::default(),
        };
        assert!(file.kind() == FileKind::File && file.is_hidden() && file.permissions_text().is_empty());
    }
}
