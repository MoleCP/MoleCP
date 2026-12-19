//! End-to-end check of client certificates (ADR 0070) with the system curl against a local HTTPS server that asks
//! for one (Python's `ssl`, `CERT_REQUIRED` with the test CA): a modern and a legacy `.p12` (normalized to a
//! PKCS#12 under a random passphrase in a memory file), PEM certificate + key passed unchanged, the own CA (the
//! server's self-signed certificate), and the hints when no or a wrong certificate is offered.
//! Needs `python3` and `openssl` (for the server's throwaway certificate); skipped without them.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::io::{BufRead as _, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use molecp_data::client_cert::{self, CertProblem};
use molecp_data::remote::{self, Request};
use molecp_engine::settings::TlsFiles;

use common::FakeSecrets;

const PASS: &str = "Straße-1";

const SERVER: &str = r#"
import http.server, ssl, sys
cert, key, ca = sys.argv[1], sys.argv[2], sys.argv[3]
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        peer = self.connection.getpeercert() or {}
        cn = [v for rdn in peer.get("subject", ()) for (k, v) in rdn if k == "commonName"]
        body = ("hello " + (cn[0] if cn else "nobody")).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *a):
        pass
ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
ctx.load_cert_chain(cert, key)
ctx.load_verify_locations(ca)
ctx.verify_mode = ssl.CERT_REQUIRED
srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
srv.socket = ctx.wrap_socket(srv.socket, server_side=True)
print(srv.server_address[1], flush=True)
srv.serve_forever()
"#;

fn testdata(name: &str) -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../api/src/testdata")
        .join(name)
        .to_string_lossy()
        .into_owned()
}

struct Server {
    child: Child,
    port: u16,
    cert: PathBuf,
    _dir: tempdir::Dir,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A private temp folder removed on drop (no tempfile crate in the workspace).
mod tempdir {
    use std::path::PathBuf;
    pub struct Dir(pub PathBuf);
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn start_server() -> Option<Server> {
    let dir = std::env::temp_dir().join(format!("molecp-cert-e2e-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let dir = tempdir::Dir(dir);
    let (cert, key) = (dir.0.join("server.pem"), dir.0.join("server.key"));
    let made = Command::new("openssl")
        .args([
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:P-256",
            "-nodes",
            "-days",
            "2",
        ])
        .args(["-subj", "/CN=127.0.0.1", "-addext", "subjectAltName=IP:127.0.0.1"])
        .arg("-keyout")
        .arg(&key)
        .arg("-out")
        .arg(&cert)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !made {
        return None;
    }
    let mut child = Command::new("python3")
        .args(["-I", "-c", SERVER])
        .arg(&cert)
        .arg(&key)
        .arg(testdata("ca.pem"))
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut line = String::new();
    BufReader::new(child.stdout.take()?).read_line(&mut line).ok()?;
    let port = line.trim().parse().ok()?;
    Some(Server {
        child,
        port,
        cert,
        _dir: dir,
    })
}

fn get(server: &Server, tls: &TlsFiles, mtls: bool, pass: &str) -> Result<String, String> {
    let secrets = FakeSecrets::default();
    let parts = client_cert::shared()
        .parts(&secrets, tls, mtls, pass, false)
        .map_err(|e| match e {
            CertProblem::Locked => "locked".to_owned(),
            CertProblem::Failed(text) => text,
        })?;
    let request = Request {
        method: "GET",
        url: format!("https://127.0.0.1:{}/", server.port),
        headers: Vec::new(),
        body: None,
        connect_to: None,
        options: parts.options,
        files: parts.files,
    };
    let answer = remote::send(Path::new("curl"), &request)?;
    assert_eq!(answer.status, 200);
    Ok(answer.body)
}

#[test]
fn client_certificates_with_curl() {
    let Some(server) = start_server() else {
        eprintln!("skipped: python3 / openssl not available");
        return;
    };
    let own_ca = server.cert.to_string_lossy().into_owned();
    let tls = |cert: &str, key: &str| TlsFiles {
        client_cert: if cert.is_empty() { String::new() } else { testdata(cert) },
        client_key: if key.is_empty() { String::new() } else { testdata(key) },
        ca_file: own_ca.clone(),
        ..TlsFiles::default()
    };

    // both PKCS#12 flavors reach curl as one normalized file – the legacy one (RC2 / 3DES) included
    for file in ["client-modern.p12", "client-legacy.p12"] {
        assert_eq!(
            get(&server, &tls(file, ""), true, PASS).unwrap(),
            "hello Max Mustermann",
            "{file}"
        );
    }
    // PEM certificate + key, separately and in one file
    assert_eq!(
        get(&server, &tls("client.pem", "client.key"), true, "").unwrap(),
        "hello Max Mustermann"
    );
    assert_eq!(
        get(&server, &tls("client-with-key.pem", ""), true, "").unwrap(),
        "hello Max Mustermann"
    );
    // an encrypted PEM key with its passphrase
    assert_eq!(
        get(&server, &tls("client.pem", "client-key-enc.pem"), true, PASS).unwrap(),
        "hello Max Mustermann"
    );

    // a wrong passphrase is caught before curl runs
    let wrong = get(&server, &tls("client-modern.p12", ""), true, "wrong").unwrap_err();
    assert!(wrong.to_lowercase().contains("passphrase"), "{wrong}");
    // mtls without a choice names where to choose
    let none = get(&server, &tls("", ""), true, "").unwrap_err();
    assert!(none.contains("Certificate"), "{none}");
    // no certificate offered: the server refuses, the error names the next step
    let refused = get(&server, &tls("", ""), false, "").unwrap_err();
    assert!(refused.to_lowercase().contains("certificate"), "{refused}");
    // without the own CA the server's certificate is not trusted – the hint points to Own CA
    let untrusted = get(
        &server,
        &TlsFiles {
            client_cert: testdata("client-modern.p12"),
            ..TlsFiles::default()
        },
        true,
        PASS,
    )
    .unwrap_err();
    assert!(untrusted.contains("Own CA"), "{untrusted}");
}
