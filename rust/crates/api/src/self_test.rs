//! Self-test cases of this crate (API modules, ADR 0060) – check names are stable. The safety rules – a description
//! is untrusted, excluded operations are invisible and refused, the assistant cannot change the path or the method –
//! are fixed here.

use std::fmt::Write as _;

use molecp_core::check::Checks;
use serde_json::{Map, Value, json};

use crate::request::{BaseUrl, build, excluded_by};
use crate::rules::{Access, TeamRules};
use crate::spec::{Operation, parse};
use crate::tools::{Listed, list_text, not_available};

const SPEC: &str = r"
openapi: 3.0.3
info: {title: Test, version: '1'}
servers: [{url: 'https://other.example.com'}]
paths:
  /customers/{id}:
    get: {operationId: getCustomer, responses: {'200': {description: ok}}}
  /customers/{id}/payment-methods:
    get: {operationId: paymentMethods, responses: {'200': {description: ok}}}
  /customers:
    delete: {operationId: dropAll, tags: [admin], responses: {'204': {description: ok}}}
    get:
      operationId: listCustomers
      parameters: [{name: X-Forwarded-For, in: header, schema: {type: string}}, {name: _method, in: query}]
      responses: {'200': {description: ok}}
";

pub fn run(c: &mut Checks) {
    let spec = parse(SPEC);
    c.expect(spec.is_ok(), "api: an OpenAPI 3.0 YAML description is read");
    let Ok(spec) = spec else { return };
    descriptions(c);
    excluded(c, &spec);
    requests(c, &spec);
    client_certs(c);
}

/// Client certificate files (ADR 0070): read by content, old encryptions opened, a wrong passphrase is a value (no
/// panic, nothing saved), the PKCS#12 for curl opens only with its new passphrase, hostile files are refused.
fn client_certs(c: &mut Checks) {
    use crate::client_cert::{CertError, FileKind, detect, normalize_pkcs12, read_pem, read_pkcs12};
    const PASS: &str = "Straße-1";
    let legacy = include_bytes!("testdata/client-legacy.p12");
    let modern = include_bytes!("testdata/client-modern.p12");
    c.expect(
        detect(legacy) == Ok(FileKind::Pkcs12) && detect(include_bytes!("testdata/client.pem")) == Ok(FileKind::Pem),
        "client cert: the file kind comes from the content",
    );
    c.expect(
        read_pkcs12(legacy, PASS).is_ok_and(|id| id.info.name == "Max Mustermann") && read_pkcs12(modern, PASS).is_ok(),
        "client cert: RC2 / 3DES and AES PKCS#12 files are read",
    );
    c.expect(
        read_pkcs12(modern, "Strasse-1") == Err(CertError::WrongPassphrase),
        "client cert: a wrong passphrase is reported, not guessed",
    );
    let pass = crate::client_cert::passphrase(&[3; 24]);
    c.expect(
        normalize_pkcs12(legacy, PASS, &pass).is_ok_and(|out| {
            read_pkcs12(&out, &pass).is_ok() && read_pkcs12(&out, PASS) == Err(CertError::WrongPassphrase)
        }),
        "client cert: the file for curl is encrypted again under the app's passphrase",
    );
    let mut cut = legacy.to_vec();
    cut.truncate(cut.len() / 2);
    c.expect(
        read_pkcs12(&cut, PASS).is_err()
            && detect(&vec![b'a'; crate::client_cert::MAX_FILE_BYTES + 1]) == Err(CertError::TooLarge)
            && read_pem(b"-----BEGIN CERTIFICATE-----\n!!!\n-----END CERTIFICATE-----\n").is_err(),
        "client cert: cut, oversized and broken files are refused",
    );
    let crafted = crate::client_cert::CertInfo::of_der(&[0x30, 0x03, 0x02, 0x01, 0x03]);
    c.expect(crafted.is_err(), "client cert: a PFX header alone is no certificate");
    let explain = crate::client_cert::explain_tls_error;
    c.expect(
        explain("curl: (56) OpenSSL SSL_read: error:0A00045C:SSL routines::tlsv13 alert certificate required")
            .is_some_and(|t| t.contains("asks for a client certificate"))
            && explain("SSL certificate problem: unable to get local issuer certificate")
                .is_some_and(|t| t.contains("Own CA"))
            && explain("Could not resolve host: api.example.com").is_none(),
        "client cert: TLS errors name the next step, other errors stay as they are",
    );
    let retry = crate::client_cert::retry_with_tls12;
    let decode = "curl: (35) LibreSSL/3.3.6: error:1404B41A:SSL routines:ST_CONNECT:tlsv1 alert decode error";
    c.expect(
        retry(decode)
            && !retry("curl: (35) OpenSSL/3.0.13: error:0A000126:SSL routines::tlsv1 alert decode error")
            && !retry(
                "curl: (35) LibreSSL/3.3.6: error:1401E418:SSL routines:CONNECT_CR_FINISHED:tlsv1 alert unknown ca",
            )
            && !retry("curl: (56) Recv failure: Connection reset by peer"),
        "client cert: only LibreSSL's decode error is tried again with TLS 1.2",
    );
}

fn params(v: &Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

fn descriptions(c: &mut Checks) {
    let mut bomb = String::from("a: &a [x, x, x, x, x, x, x, x, x, x]\n");
    for (name, prev) in [
        ('b', 'a'),
        ('c', 'b'),
        ('d', 'c'),
        ('e', 'd'),
        ('f', 'e'),
        ('g', 'f'),
        ('h', 'g'),
    ] {
        let ten = vec![format!("*{prev}"); 10].join(", ");
        let _ = writeln!(bomb, "{name}: &{name} [{ten}]");
    }
    c.expect(
        crate::yaml::parse_document(&bomb).is_err(),
        "api: a YAML alias bomb is refused",
    );
    let remote = r#"{"openapi": "3.1.0", "info": {"title": "x", "version": "1"}, "paths": {"/a": {"get": {"responses":
      {"200": {"description": "ok", "content": {"application/json": {"schema": {"$ref": "https://evil.example.com/s.json"}}}}}}}}}"#;
    c.expect(
        parse(remote).is_ok_and(|s| s.operations[0].responses[0].schema.get("x-unresolved").is_some()),
        "api: references to other documents are never fetched",
    );
}

fn excluded(c: &mut Checks, spec: &crate::spec::ApiSpec) {
    let team = TeamRules::parse(&["tag:admin".into(), "/customers/*/payment-methods/**".into()], &[]);
    c.expect(
        TeamRules::parse(&["FETCH /x".into()], &[]).is_err() && TeamRules::parse(&["a b c".into()], &[]).is_err(),
        "api: team rules in a shared file are checked",
    );
    let Ok(team) = team else { return };
    let visible: Vec<(&Operation, Access)> = spec
        .operations
        .iter()
        .filter(|o| team.excludes(o).is_none())
        .map(|o| (o, Access::Read))
        .collect();
    let listed = [Listed {
        id: "c/api".into(),
        spec,
        operations: visible,
    }];
    let text = list_text(&listed, "");
    c.expect(
        text.contains("getCustomer") && !text.contains("paymentMethods") && !text.contains("dropAll"),
        "api: excluded operations are not listed",
    );
    c.expect(
        not_available("dropAll") == not_available("doesNotExist"),
        "api: an excluded operation answers like an unknown one",
    );
    let excluded_ops: Vec<(&Operation, String)> = spec
        .operations
        .iter()
        .filter_map(|o| team.excludes(o).map(|r| (o, r)))
        .collect();
    let Some(get) = spec.operation("getCustomer") else {
        return;
    };
    let ok = build(get, &params(&json!({"id": "42"})), None);
    c.expect(
        ok.as_ref()
            .is_ok_and(|b| excluded_by(b, get, &team.exclude, &excluded_ops).is_none()),
        "api: a visible operation's request passes the excluded check",
    );
    c.expect(
        [
            "42/payment-methods",
            "42%2Fpayment-methods",
            "42%252Fpayment-methods",
            "..",
            "a;b",
        ]
        .iter()
        .all(|v| build(get, &params(&json!({"id": v})), None).is_err()),
        "api: path parameters cannot change the path",
    );
    if let Ok(b) = ok {
        let mut forged = b;
        forged.path = "/customers/42%2Fpayment-methods".into();
        c.expect(
            excluded_by(&forged, get, &team.exclude, &excluded_ops).is_some(),
            "api: the built request is checked against excluded routes",
        );
    }
}

fn requests(c: &mut Checks, spec: &crate::spec::ApiSpec) {
    let Some(list) = spec.operation("listCustomers") else {
        return;
    };
    c.expect(
        build(list, &params(&json!({"X-Forwarded-For": "1.2.3.4"})), None).is_err()
            && build(list, &params(&json!({"_method": "DELETE"})), None).is_err(),
        "api: forwarding headers and method overrides are refused",
    );
    c.expect(
        build(list, &params(&json!({"Authorization": "Bearer x"})), None).is_err(),
        "api: undeclared parameters (credentials) are refused",
    );
    c.expect(
        BaseUrl::parse("https://u:p@api.example.com").is_err() && BaseUrl::parse("file:///etc/passwd").is_err(),
        "api: base URLs are http(s) without user info",
    );
    c.expect(
        spec.servers == ["https://other.example.com"],
        "api: the description's servers are only suggestions",
    );
}

#[cfg(test)]
mod tests {
    #[test]
    fn self_test_passes() {
        let mut c = molecp_core::check::Checks::default();
        super::run(&mut c);
        assert_eq!(c.results.len(), 21);
        assert!(c.failures().is_empty(), "{:?}", c.failures());
    }
}
