//! End-to-end check of API modules (ADR 0060) against the test environment's REST API (`testenv/api/server.py`):
//! loading the description from the API, every login kind the test server speaks (API key in header / query /
//! cookie, bearer, basic, digest, OAuth client credentials, device code, AWS Signature V4), excluded operations
//! (team rule and review) refused before anything is sent, and hostile descriptions refused or tamed.
//! Runs only with `MOLECP_TEST_API_URL` (e.g. `http://127.0.0.1:42190`) and `MOLECP_TEST_API_PASSWORD` (the one
//! test value the server uses as password, key, token, client secret and AWS secret – testenv `DEV_API_PASSWORD`).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::fmt::Write as _;
use std::io::Write as _;
use std::process::{Command, Stdio};

use molecp_api::rules::Access;
use molecp_data::TunnelInfo as _;
use molecp_data::api::{self, Apis, Refused};
use serde_json::json;

use common::{FakeApp, FakeSecrets};

/// GET with curl (body text) – the descriptions for `store_text`.
fn fetch(url: &str) -> String {
    let out = Command::new("curl").args(["-q", "-sS", url]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The user's part of the device login: the activation form with the code, user and password (on stdin).
fn activate(base: &str, user_code: &str, password: &str) {
    let config = format!(
        "url = \"{base}/oauth2/activate\"\ndata = \"user_code={user_code}&user=dev&password={}\"\noutput = \"/dev/null\"\n",
        molecp_catalog::remote::percent_encode(password)
    );
    let mut child = Command::new("curl")
        .args(["-q", "-sS", "-K", "-"])
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(config.as_bytes()).unwrap();
    assert!(child.wait().unwrap().success());
}

/// The user's part of the browser login: post the login form with the authorize parameters, then follow the
/// redirect to the app's loopback listener. The password goes to curl on stdin.
fn browser(url: &str, password: &str) {
    let (endpoint, query) = url.split_once('?').unwrap();
    let config = format!(
        "url = \"{endpoint}\"\ndata = \"{query}&user=dev&password={}\"\nwrite-out = \"%{{redirect_url}}\"\noutput = \"/dev/null\"\n",
        molecp_catalog::remote::percent_encode(password)
    );
    let mut child = Command::new("curl")
        .args(["-q", "-sS", "-K", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(config.as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    let location = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        location.starts_with("http://127.0.0.1:"),
        "no redirect to the loopback listener: {location}"
    );
    let status = Command::new("curl")
        .args(["-q", "-sS", "-o", "/dev/null", &location])
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
#[allow(clippy::too_many_lines)]
fn api_modules_end_to_end() {
    let (Ok(base), Ok(password)) = (
        std::env::var("MOLECP_TEST_API_URL"),
        std::env::var("MOLECP_TEST_API_PASSWORD"),
    ) else {
        eprintln!("skipped: MOLECP_TEST_API_URL / MOLECP_TEST_API_PASSWORD not set");
        return;
    };
    let base = base.trim_end_matches('/').to_owned();
    // (module name, path prefix, extra keys)
    let modules: &[(&str, &str, &str)] = &[
        ("open", "none", ""),
        (
            "key",
            "apikey",
            "        auth: api-key\n        key-in: header\n        key-name: X-Api-Key\n",
        ),
        (
            "keyquery",
            "apikey-query",
            "        auth: api-key\n        key-in: query\n        key-name: api_key\n",
        ),
        (
            "keycookie",
            "apikey-cookie",
            "        auth: api-key\n        key-in: cookie\n        key-name: api_key\n",
        ),
        ("bearer", "bearer", "        auth: bearer\n"),
        ("basic", "basic", "        auth: basic\n        user: dev\n"),
        ("digest", "digest", "        auth: digest\n        user: dev\n"),
        (
            "client",
            "oauth",
            &format!(
                "        auth: oauth-client\n        token-url: {base}/oauth2/token\n        client-id: molecp-test\n"
            ),
        ),
        (
            "device",
            "oauth",
            &format!(
                "        auth: oauth-device\n        device-url: {base}/oauth2/device\n        token-url: {base}/oauth2/token\n        client-id: molecp-test\n"
            ),
        ),
        (
            "aws",
            "aws",
            "        auth: aws-sigv4\n        region: eu-test-1\n        service: billing\n",
        ),
        (
            "code",
            "oauth",
            &format!(
                "        auth: oauth-code\n        authorization-url: {base}/oauth2/authorize\n        token-url: {base}/oauth2/token\n        client-id: molecp-test\n"
            ),
        ),
        (
            "oidc",
            "oauth",
            &format!(
                "        auth: oidc\n        discovery-url: {base}/.well-known/openid-configuration\n        client-id: molecp-test\n"
            ),
        ),
    ];
    let mut yaml = String::from(
        "format: molecp-connections\nversion: 1\nconnections:\n  - id: A1\n    name: test-api\n    group: t\n    modules:\n",
    );
    // the description by absolute URL on the API's host (a URL of the same origin carries the module's login)
    for (name, prefix, extra) in modules {
        let _ = write!(
            yaml,
            "      - type: api\n        name: {name}\n        base-url: {base}/{prefix}\n        spec: {base}/spec/openapi-3.0.json\n{extra}        exclude:\n          - deleteCustomer\n"
        );
    }
    let app = FakeApp::with_connections(&yaml);
    let catalog = app.servers();
    let secrets = FakeSecrets::default();
    let dir = common::temp_dir("api");
    let apis = Apis::new(dir.join("catalog"));
    let ep = |name: &str| api::endpoint(&catalog, &format!("A1/{name}")).unwrap();

    // the description from the API (a URL of the same host carries the module's login – none here)
    let stored = apis.load_from_url(app.as_ref(), &secrets, &ep("open")).unwrap();
    assert_eq!(stored.spec.operations.len(), 7, "{:?}", stored.spec.operations);
    let text = fetch(&format!("{base}/spec/openapi-3.0.json"));

    // review: every operation read, refundInvoice write (write access stays off → still not offered)
    for (name, _, _) in modules {
        let e = ep(name);
        apis.store_text(&e, "test", &text).unwrap();
        app.update_settings(&mut |s| {
            for op in &stored.spec.operations {
                let access = if op.id == "refundInvoice" {
                    Access::Write
                } else {
                    Access::Read
                };
                api::set_review(s, &e.key, op, access);
            }
        });
    }
    // secrets: one value for all; the AWS key id is fixed in the test server
    for (name, _, _) in modules
        .iter()
        .filter(|(n, _, _)| !["open", "device", "code", "oidc"].contains(n))
    {
        let id = (*name == "aws").then_some("AKIDMOLECPTEST");
        molecp_data::http_login::save_values(&secrets, &ep(name).secret_account(), Some(&password), id, None, false)
            .unwrap();
    }

    // device code login: the user confirms the code in the "browser" (here: curl)
    let device_base = base.clone();
    let device_password = password.clone();
    apis.login_device(&secrets, &ep("device"), &move |code: &str, url: &str| {
        assert!(url.starts_with(&device_base), "{url}");
        let (b, c, p) = (device_base.clone(), code.to_owned(), device_password.clone());
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(300));
            activate(&b, &c, &p);
        });
    })
    .unwrap();

    // browser logins (PKCE): the "browser" posts the login form and follows the redirect to the loopback listener
    for name in ["code", "oidc"] {
        let pw = password.clone();
        apis.login_browser(&secrets, &ep(name), &move |u: &str| {
            let (u, pw) = (u.to_owned(), pw.clone());
            std::thread::spawn(move || browser(&u, &pw));
            Ok(())
        })
        .unwrap_or_else(|e| panic!("{name}: {e}"));
    }

    let settings = app.settings();
    let call = |name: &str, operation: &str, params: serde_json::Value| {
        let prepared = apis
            .prepare(
                &catalog,
                &settings,
                &json!({"api": format!("test-api/{name}"), "operation": operation, "params": params}),
            )
            .unwrap_or_else(|e| panic!("{name} {operation}: refused {e:?}"));
        apis.send(app.as_ref(), &secrets, &settings, &prepared)
            .unwrap_or_else(|e| panic!("{name} {operation}: {}", e.text(&prepared.endpoint)))
    };
    for (name, _, _) in modules {
        let answer = call(name, "listInvoices", json!({"status": "paid"}));
        assert!(
            answer.starts_with("HTTP 200") && answer.contains("INV-1001"),
            "{name}: {answer}"
        );
        assert!(
            !answer.contains("\"open\""),
            "{name}: the query parameter did not arrive: {answer}"
        );
        let one = call(name, "getCustomer", json!({"id": "C-101"}));
        assert!(one.contains("Erika Musterfrau"), "{name}: {one}");
    }

    // a wrong password: the server's 401 reaches the assistant as the answer, nothing is retried
    molecp_data::http_login::save_values(
        &secrets,
        &ep("basic").secret_account(),
        Some("wrong"),
        None,
        None,
        false,
    )
    .unwrap();
    let refused = call("basic", "listCustomers", json!({}));
    assert!(refused.starts_with("HTTP 401"), "{refused}");

    // excluded by the team rule: neutral answer, reason only for the activity log, never sent
    let excluded = apis.prepare(
        &catalog,
        &settings,
        &json!({"api": "test-api/open", "operation": "deleteCustomer", "params": {"id": "C-100"}}),
    );
    match excluded {
        Err(Refused::Excluded(answer, reason, label)) => {
            assert!(!answer.contains("exclude"), "the answer must not say why: {answer}");
            assert!(!reason.is_empty());
            assert!(label.contains("DELETE"), "{label}");
        }
        other => panic!("not excluded: {other:?}"),
    }
    // a write operation while write access is off: not offered either
    assert!(matches!(
        apis.prepare(
            &catalog,
            &settings,
            &json!({"api": "test-api/open", "operation": "refundInvoice", "params": {"id": "INV-1001"}, "body": {"reason": "x"}}),
        ),
        Err(Refused::Excluded(..))
    ));
    // the assistant's list never shows excluded operations
    let list = apis.answer(&catalog, &settings, "api_list", &json!({"api": "test-api/open"}));
    assert!(!list.is_error && list.text.contains("listInvoices"), "{}", list.text);
    assert!(!list.text.contains("deleteCustomer"), "{}", list.text);

    // the other formats
    for file in ["openapi-3.1.yaml", "swagger-2.0.json"] {
        let s = apis
            .store_text(&ep("open"), file, &fetch(&format!("{base}/spec/{file}")))
            .unwrap();
        assert_eq!(s.spec.operations.len(), 7, "{file}");
    }
    // hostile descriptions: refused (alias bomb, nesting, size) or tamed ($ref loop, instructions in texts)
    for file in ["hostile-aliases.yaml", "hostile-deep.json", "hostile-big.yaml"] {
        let error = apis.store_text(&ep("open"), file, &fetch(&format!("{base}/spec/{file}")));
        assert!(error.is_err(), "{file} was accepted");
    }
    let looped = apis
        .store_text(
            &ep("open"),
            "loop",
            &fetch(&format!("{base}/spec/hostile-ref-loop.json")),
        )
        .unwrap();
    assert_eq!(looped.spec.operations.len(), 7);
    let describe = apis.answer(
        &catalog,
        &settings,
        "api_describe",
        &json!({"api": "test-api/open", "operation": "getInvoice"}),
    );
    assert!(!describe.is_error, "{}", describe.text);
    let _ = std::fs::remove_dir_all(dir);
}
