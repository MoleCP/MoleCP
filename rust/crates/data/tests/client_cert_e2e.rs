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
    runtime: Option<Runtime>,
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
    // the server trusts the test CA of `testdata` and the one made for this run
    let runtime = runtime_certs(&dir.0);
    let mut cas = std::fs::read_to_string(testdata("ca.pem")).unwrap();
    if let Some(rt) = &runtime {
        cas.push_str(&std::fs::read_to_string(&rt.ca).unwrap());
    }
    let cas_file = dir.0.join("cas.pem");
    std::fs::write(&cas_file, cas).unwrap();
    let mut child = Command::new("python3")
        .args(["-I", "-c", SERVER])
        .arg(&cert)
        .arg(&key)
        .arg(&cas_file)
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
        runtime,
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

/// Runs `openssl` quietly; `false` when it is missing or fails.
fn openssl(args: &[&str]) -> bool {
    Command::new("openssl")
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// A further CA made for this run with an RSA and an EC client certificate (PEM + `.p12` with and without the CA
/// in it) – Schannel (Windows) treats key types and chains differently from OpenSSL. `None` when openssl can't.
struct Runtime {
    ca: String,
    files: std::collections::BTreeMap<&'static str, String>,
}

/// Extensions of the runtime CA and client certificates – nothing from openssl's default config.
const RUNTIME_CNF: &str = "[req]
distinguished_name = dn
prompt = no
[dn]
CN = Erika Musterfrau
[ca]
basicConstraints = critical,CA:TRUE
keyUsage = critical,keyCertSign,cRLSign
subjectKeyIdentifier = hash
[client]
basicConstraints = CA:FALSE
keyUsage = critical,digitalSignature
extendedKeyUsage = clientAuth
subjectKeyIdentifier = hash
authorityKeyIdentifier = keyid
";

fn runtime_certs(dir: &Path) -> Option<Runtime> {
    let at = |name: &str| dir.join(name).to_string_lossy().into_owned();
    let (ca, ca_key) = (at("rt-ca.pem"), at("rt-ca.key"));
    // An own config: OpenSSL 1.1.1 (macOS runner) adds its default `v3_ca` extensions next to `-addext` – the
    // doubled basicConstraints made OpenSSL 4 refuse the CA ("unknown ca", 2026-12-19). `x509 -req` signs with every
    // openssl in use – `req -CA` needs OpenSSL 3.
    let cnf = at("rt.cnf");
    std::fs::write(&cnf, RUNTIME_CNF).ok()?;
    let ok = openssl(&[
        "req",
        "-x509",
        "-config",
        &cnf,
        "-extensions",
        "ca",
        "-newkey",
        "rsa:2048",
        "-nodes",
        "-days",
        "2",
        "-subj",
        "/CN=Shop Runtime CA",
        "-keyout",
        &ca_key,
        "-out",
        &ca,
    ]);
    if !ok {
        return None;
    }
    let mut files = std::collections::BTreeMap::new();
    for (kind, newkey, serial) in [("rsa", "rsa:2048", "1001"), ("ec", "ec", "1002")] {
        let (cert, key, csr) = (
            at(&format!("rt-{kind}.pem")),
            at(&format!("rt-{kind}.key")),
            at(&format!("rt-{kind}.csr")),
        );
        let mut args = vec!["req", "-new", "-config", &cnf, "-newkey", newkey];
        if kind == "ec" {
            args.extend(["-pkeyopt", "ec_paramgen_curve:P-256"]);
        }
        args.extend(["-nodes", "-subj", "/CN=Erika Musterfrau", "-keyout", &key, "-out", &csr]);
        let signed = openssl(&args)
            && openssl(&[
                "x509",
                "-req",
                "-in",
                &csr,
                "-CA",
                &ca,
                "-CAkey",
                &ca_key,
                "-set_serial",
                serial,
                "-days",
                "2",
                "-extfile",
                &cnf,
                "-extensions",
                "client",
                "-out",
                &cert,
            ]);
        if !signed {
            return None;
        }
        for (chain, name) in [(true, "chain"), (false, "leaf")] {
            let p12 = at(&format!("rt-{kind}-{name}.p12"));
            let mut args = vec![
                "pkcs12", "-export", "-inkey", &key, "-in", &cert, "-passout", "pass:rt", "-out", &p12,
            ];
            if chain {
                args.extend(["-certfile", &ca]);
            }
            if !openssl(&args) {
                return None;
            }
            files.insert(
                if kind == "rsa" {
                    if chain { "rsa-chain" } else { "rsa-leaf" }
                } else if chain {
                    "ec-chain"
                } else {
                    "ec-leaf"
                },
                p12,
            );
        }
        files.insert(if kind == "rsa" { "rsa-pem" } else { "ec-pem" }, cert);
        files.insert(if kind == "rsa" { "rsa-key" } else { "ec-key" }, key);
    }
    Some(Runtime { ca, files })
}

/// SHA-1 thumbprint (hex) of a PEM certificate – the Windows store's key for it.
fn thumbprint(pem: &str) -> Option<String> {
    let out = Command::new("openssl")
        .args(["x509", "-noout", "-fingerprint", "-sha1", "-in", pem])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    Some(text.split_once('=')?.1.trim().replace(':', "").to_ascii_lowercase())
}

/// A `.p12` imported into `CurrentUser\MY` for the test and removed again (Windows only).
struct Imported(String);

impl Imported {
    fn new(p12: &str, pem: &str, pass: &str) -> Option<Self> {
        let sha1 = thumbprint(pem)?;
        let ok = Command::new("certutil")
            .args(["-f", "-user", "-p", pass, "-importPFX", "My", p12])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        ok.then_some(Self(sha1))
    }
}

impl Drop for Imported {
    fn drop(&mut self) {
        let _ = Command::new("certutil")
            .args(["-user", "-delstore", "My", &self.0])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn client_certificates_with_curl() {
    let Some(server) = start_server() else {
        eprintln!("skipped: python3 / openssl not available");
        return;
    };
    let own_ca = server.cert.to_string_lossy().into_owned();
    let tls = |cert: &str, key: &str| TlsFiles {
        client_cert: cert.to_owned(),
        client_key: key.to_owned(),
        ca_file: own_ca.clone(),
        ..TlsFiles::default()
    };
    let data = |name: &str| testdata(name);
    let rt = server.runtime.as_ref();
    let rt_file = |name: &str| rt.and_then(|r| r.files.get(name).cloned()).unwrap_or_default();

    // every way a certificate can reach curl; all must say hello – collected first, so one CI run shows all of them
    let max = "hello Max Mustermann";
    let erika = "hello Erika Musterfrau";
    let mut files: Vec<(&str, &str, Result<String, String>)> = vec![
        (
            "p12 modern (EC + CA)",
            max,
            get(&server, &tls(&data("client-modern.p12"), ""), true, PASS),
        ),
        (
            "p12 legacy RC2/3DES (EC + CA)",
            max,
            get(&server, &tls(&data("client-legacy.p12"), ""), true, PASS),
        ),
        (
            "PEM cert + key",
            max,
            get(&server, &tls(&data("client.pem"), &data("client.key")), true, ""),
        ),
        (
            "PEM with key inside",
            max,
            get(&server, &tls(&data("client-with-key.pem"), ""), true, ""),
        ),
        (
            "PEM + encrypted key",
            max,
            get(
                &server,
                &tls(&data("client.pem"), &data("client-key-enc.pem")),
                true,
                PASS,
            ),
        ),
    ];
    if rt.is_some() {
        for name in ["rsa-chain", "rsa-leaf", "ec-chain", "ec-leaf"] {
            files.push((name, erika, get(&server, &tls(&rt_file(name), ""), true, "rt")));
        }
        files.push((
            "rsa-pem",
            erika,
            get(&server, &tls(&rt_file("rsa-pem"), &rt_file("rsa-key")), true, ""),
        ));
    }
    let windows = !client_cert::files_usable();
    let mut failed = Vec::new();
    for (name, expected, outcome) in &files {
        eprintln!("{name}: {outcome:?}");
        // Windows: Schannel's curl can't use a file (client_cert::WINDOWS_FILE) – refused before curl runs
        let good = if windows {
            outcome.as_ref().is_err_and(|e| e == client_cert::WINDOWS_FILE)
        } else {
            outcome.as_deref() == Ok(*expected)
        };
        if !good {
            failed.push(format!("{name}: {outcome:?}"));
        }
    }
    // Windows: the certificate store, with an RSA and an EC key – as a user's import (double-click) puts them there
    if windows && rt.is_some() {
        for kind in ["rsa", "ec"] {
            let imported = Imported::new(
                &rt_file(&format!("{kind}-leaf")),
                &rt_file(&format!("{kind}-pem")),
                "rt",
            );
            let outcome = match &imported {
                Some(Imported(sha1)) => get(
                    &server,
                    &TlsFiles {
                        client_store: sha1.clone(),
                        ca_file: own_ca.clone(),
                        ..TlsFiles::default()
                    },
                    true,
                    "",
                ),
                None => Err("certutil could not import the file".into()),
            };
            eprintln!("certificate store {kind}: {outcome:?}");
            if outcome.as_deref() != Ok(erika) {
                failed.push(format!("certificate store {kind}: {outcome:?}"));
            }
        }
    }
    assert!(
        failed.is_empty(),
        "client certificates that did not work:\n{}",
        failed.join("\n")
    );

    // a wrong passphrase is caught before curl runs
    let wrong = get(&server, &tls(&data("client-modern.p12"), ""), true, "wrong").unwrap_err();
    assert!(windows || wrong.to_lowercase().contains("passphrase"), "{wrong}");
    // mtls without a choice names where to choose
    let none = get(&server, &tls("", ""), true, "").unwrap_err();
    assert!(none.contains("Certificate"), "{none}");
    // no certificate offered: the server refuses. With TLS 1.3 the server checks the certificate after the
    // handshake – curl sees its alert ("certificate required", explained) or, when the server closed first, only a
    // reset (seen on the Linux CI runner 2026-12-19).
    let refused = get(&server, &tls("", ""), false, "").unwrap_err();
    let lower = refused.to_lowercase();
    // Apple's `LibreSSL` curl sees only "decode error" (TLS 1.3) or "handshake failure" – no retry without a certificate
    assert!(
        windows || lower.contains("libressl") || lower.contains("certificate") || lower.contains("reset"),
        "{refused}"
    );
    // without the own CA the server's certificate is not trusted – the hint points to Own CA
    let untrusted = get(&server, &TlsFiles::default(), false, "").unwrap_err();
    assert!(untrusted.contains("Own CA"), "{untrusted}");
}
