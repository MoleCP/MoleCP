//! Headless CLI of MoleCP:
//! ```text
//! molecp-cli --print a,b [--servers connections.yaml] [--user name] [--add-keys yes|no]
//!       [--identity-file ~/.ssh/id_ed25519] [--app-internal]
//! molecp-cli --render-yaml connections.yaml    (prints the file as Connections would save it; connections
//!       without id get new ids)
//! molecp-cli --render-glossary glossary.yaml   (prints the file as the Glossary tab would save it)
//! molecp-cli --render-monitors monitors.yaml   (prints the file as the Monitor tab would save it – ADR 0058)
//! molecp-cli --print-topology connections.yaml (the connection map: one line per node, column and route)
//! molecp-cli --self-test                       (built-in checks, used by tests/regression.sh)
//! molecp-cli --mcp                             (MCP for Claude Code / Claude Desktop / Codex …: a relay from stdin/stdout
//!                                          to the MCP server inside the running app – ADR 0069)
//! molecp-cli --agent-hook <agent> add|remove   (adds / removes the hooks of a coding agent that tell MoleCP when a task
//!                                          ends – part of the copied setup commands, ADR 0076)
//! molecp-cli --agent-hook <agent> prompt|stop  (what those hooks run: reports the event to the running app)
//! molecp-cli --collect-catalog <server> --port <local port> --user <db user> [--postgres] [--database name]
//!                                         (collects the data catalog through an open tunnel and saves it;
//!                                          password: environment variable MOLECP_DB_PASSWORD, never an argument)
//! molecp-cli --reset cache|all [--dry-run]     (Reset, ADR 0039: cache = what the app rebuilds; all = every file,
//!                                          setting, secret and entry of MoleCP – only while the app does not run)
//! ```
//! Apart from `--collect-catalog` (catalog file), `--agent-hook … add|remove` and `--reset` it writes nothing, only prints to stdout. Any other "--" option
//! exits with 2 – it must never fall through to starting something else (an unknown option once started a second
//! GUI instance that took over the running app's sockets).

mod output;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use molecp_core::config::{self, GlobalOptions, SelectedServer};
use molecp_core::connections::{self, ConnectionsFile};
use molecp_platform::{paths, time};

/// Every option the CLI knows (keep in sync with the usage comment above).
const OPTIONS: &[&str] = &[
    "--print",
    "--render-yaml",
    "--render-glossary",
    "--render-monitors",
    "--print-topology",
    "--collect-catalog",
    "--self-test",
    "--servers",
    "--user",
    "--add-keys",
    "--identity-file",
    "--app-internal",
    "--port",
    "--postgres",
    "--database",
    "--mcp",
    "--agent-hook",
    "--reset",
    "--dry-run",
];

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().collect();
    match run(&args) {
        Ok(code) => code,
        Err(message) => {
            output::err(&message);
            ExitCode::from(1)
        }
    }
}

fn run(args: &[String]) -> Result<ExitCode, String> {
    if let Some(unknown) = args
        .iter()
        .skip(1)
        .find(|a| a.starts_with("--") && !OPTIONS.contains(&a.as_str()))
    {
        output::err(&format!(
            "Unknown option {unknown} – run without arguments for the usage"
        ));
        return Ok(ExitCode::from(2));
    }
    if args.iter().any(|a| a == "--self-test") {
        return Ok(self_test());
    }
    if args.iter().any(|a| a == "--mcp") {
        return Ok(mcp());
    }
    if args.iter().any(|a| a == "--agent-hook") {
        return agent_hook(args);
    }
    if args.iter().any(|a| a == "--reset") {
        return reset(value_of("--reset", args).unwrap_or_default(), args);
    }
    if let Some(server) = value_of("--collect-catalog", args) {
        return collect_catalog(server, args);
    }
    if let Some(path) = value_of("--render-yaml", args) {
        let mut file = load_file(Path::new(path))?;
        file.fill_ids(molecp_platform::ids::new_uuid);
        output::out(&connections::render(&file));
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(path) = value_of("--render-glossary", args) {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let glossary = molecp_catalog::glossary::load(&text).map_err(|e| e.to_string())?;
        output::out(&molecp_catalog::glossary::render(&glossary));
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(path) = value_of("--render-monitors", args) {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let file = molecp_core::monitor::parse(&text, &mut molecp_platform::ids::new_uuid)?;
        output::out(&molecp_core::monitor::render(&file));
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(path) = value_of("--print-topology", args) {
        let file = load_file(Path::new(path))?;
        output::out(&molecp_core::topology::build(&file).render());
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(names) = value_of("--print", args) {
        return print_config(names, args);
    }
    output::err(
        "Usage: molecp-cli --print <ids> [--servers f] [--user u] [--app-internal] | --render-yaml <f> | \
         --render-glossary <f> | --render-monitors <f> | --print-topology <f> | --self-test | --mcp | --agent-hook <agent> add|remove|prompt|stop | --collect-catalog <server> --port <p> --user <u> | \
         --reset cache|all [--dry-run]",
    );
    Ok(ExitCode::from(2))
}

/// `--reset cache|all [--dry-run]` (ADR 0039): the same plan as Settings → General → Reset, for when the app does not
/// start. Refused while MoleCP runs (two processes must not clean up the same files) and – for `all` – while a mount
/// of the app is still mounted (only the app tears mounts down safely).
fn reset(level: &str, args: &[String]) -> Result<ExitCode, String> {
    use std::fmt::Write as _;

    use molecp_data::reset::{self as reset_files, Context, Hooks, Paths};
    let Some(level) = molecp_core::reset::Level::parse(level) else {
        output::err("Usage: molecp-cli --reset cache|all [--dry-run]");
        return Ok(ExitCode::from(2));
    };
    let dry_run = args.iter().any(|a| a == "--dry-run");
    let running = [
        molecp_data::control::default_socket_path(),
        molecp_platform::peer::askpass_socket_path(),
    ]
    .iter()
    .any(|socket| molecp_platform::peer::is_served(socket));
    if running && !dry_run {
        return Err("MoleCP is running – quit it first, or use Settings → General → Reset in the app".into());
    }
    let settings =
        molecp_engine::settings::Settings::load(&molecp_engine::settings::settings_path()).unwrap_or_default();
    if level == molecp_core::reset::Level::All
        && let Some(mounted) = app_mount(&settings)
    {
        return Err(format!(
            "{mounted} is still mounted – start MoleCP and use Settings → General → Reset, or unmount it first"
        ));
    }
    let store = molecp_platform::secrets::system_store(molecp_auth::app_store_id());
    let ctx = Context {
        paths: Paths::system(),
        cli_binary: std::env::current_exe()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
        own_pid: std::process::id(),
        secrets_exist: molecp_auth::secret_items_exist(),
        claude_desktop_running: molecp_data::registration::claude_desktop_running(),
    };
    let plan = reset_files::plan(level, &ctx);
    let mut text = String::new();
    if plan.steps.is_empty() {
        text.push_str("Nothing to remove.\n");
    }
    for step in &plan.steps {
        let size = if step.bytes > 0 {
            format!(" ({})", size_text(step.bytes))
        } else {
            String::new()
        };
        let _ = writeln!(text, "- {}{size}: {}", step.title, step.detail);
    }
    for manual in &plan.manual {
        let _ = writeln!(text, "Do yourself: {}\n    {}", manual.title, manual.command);
    }
    output::out(&text);
    if dry_run || plan.steps.is_empty() {
        return Ok(ExitCode::SUCCESS);
    }
    if level == molecp_core::reset::Level::All {
        end_leftover_masters(&ctx.paths.runtime_dir);
        end_leftover_masters(&ctx.paths.former_dir);
    }
    let delete_secrets = || store.delete_all().map_err(|e| e.to_string());
    let hooks = Hooks {
        delete_secrets: &delete_secrets,
        clear_catalogs: None,
        clear_mcp_log: None,
    };
    let outcomes = reset_files::run(&plan, &ctx, &hooks);
    let failed: Vec<String> = outcomes
        .iter()
        .filter_map(|o| o.error.as_ref().map(|e| format!("{}: {e}", o.title)))
        .collect();
    if failed.is_empty() {
        output::out("Done.\n");
        Ok(ExitCode::SUCCESS)
    } else {
        Err(format!("Not everything was removed:\n{}", failed.join("\n")))
    }
}

/// A mount of the app that is still in the mount table (below the mount folder or at a personal mount point) – read
/// from the mount table only, the mount point itself is never touched.
fn app_mount(settings: &molecp_engine::settings::Settings) -> Option<String> {
    let base = paths::expand_tilde(&settings.mount_base);
    let personal: Vec<PathBuf> = settings
        .mount_overrides
        .values()
        .map(|p| paths::expand_tilde(p))
        .collect();
    molecp_platform::mounts::mounts().ok()?.into_iter().find_map(|m| {
        let point = PathBuf::from(&m.mount_point);
        (point.starts_with(&base) && point != base || personal.contains(&point)).then_some(m.mount_point)
    })
}

/// Masters of an earlier app run (`cm-*` sockets) end before their folder is removed (`ssh -O exit`).
fn end_leftover_masters(dir: &Path) {
    let ssh = molecp_engine::config::Tools::detect().ssh;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        if entry.file_name().to_string_lossy().starts_with("cm-") {
            let socket = format!("ControlPath={}", entry.path().display());
            let _ = molecp_platform::command::command(&ssh)
                .args(["-o", &socket, "-O", "exit", "molecp-reset"])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    }
}

fn size_text(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)] // display only
    let value = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1_048_576 {
        format!("{:.1} KB", value / 1024.0)
    } else {
        format!("{:.1} MB", value / 1_048_576.0)
    }
}

fn print_config(names: &str, args: &[String]) -> Result<ExitCode, String> {
    let servers_path = value_of("--servers", args)
        .map(PathBuf::from)
        .or_else(default_servers_path);
    let Some(servers_path) = servers_path else {
        return Err("No connections.yaml found (use --servers)".into());
    };
    let servers = load_file(&servers_path)?.servers();
    let Some(user) = value_of("--user", args).map(str::to_owned).filter(|u| !u.is_empty()) else {
        return Err("User missing (use --user)".into());
    };
    let mut selected = Vec::new();
    for name in names.split(',').map(str::trim) {
        let Some(server) = servers.iter().find(|s| s.names.iter().any(|n| n == name)) else {
            return Err(format!("Unknown server: {name}"));
        };
        selected.push(SelectedServer {
            server,
            forward_ports: server.forwards.iter().map(|f| f.port).collect(),
        });
    }
    let jumps: Vec<SelectedServer<'_>> = servers
        .iter()
        .filter(|s| s.is_jump_proxy())
        .map(|server| SelectedServer {
            server,
            forward_ports: server.forwards.iter().map(|f| f.port).collect(),
        })
        .collect();
    selected.retain(|s| !s.server.is_jump_proxy());
    let options = GlobalOptions {
        user,
        default_add_to_agent: value_of("--add-keys", args).is_some_and(|v| v.eq_ignore_ascii_case("yes")),
        // no key file unless given (ssh's own defaults)
        identity_file: value_of("--identity-file", args).map(str::to_owned),
        app_internal: args.iter().any(|a| a == "--app-internal"),
        ..GlobalOptions::default()
    };
    let text = config::render(
        &jumps,
        &selected,
        &options,
        &paths::tilde(&paths::generated_config()),
        &time::local_timestamp(time::unix_now()),
    );
    output::out(&text);
    Ok(ExitCode::SUCCESS)
}

/// `--agent-hook <agent> add|remove`: the user runs it with the copied setup command. `… prompt|stop`: a coding agent
/// runs it – always exit code 0 then (2 would stop the user's message in most of them).
fn agent_hook(args: &[String]) -> Result<ExitCode, String> {
    use molecp_data::task_hooks::{self, Agent, Event};
    let mut values = args.iter().skip_while(|a| *a != task_hooks::OPTION).skip(1);
    let agent = values.next().and_then(|a| Agent::from_id(a));
    let action = values.next().map(String::as_str).unwrap_or_default();
    if let Some(event) = Event::from_id(action) {
        if let Some(agent) = agent {
            task_hooks::report(agent, event, &molecp_data::control::default_socket_path());
            output::out(agent.answer(event));
        }
        return Ok(ExitCode::SUCCESS);
    }
    let (Some(agent), "add" | "remove") = (agent, action) else {
        let agents: Vec<&str> = Agent::ALL.into_iter().map(Agent::id).collect();
        output::err(&format!(
            "Usage: molecp-cli --agent-hook {} add|remove|prompt|stop",
            agents.join("|")
        ));
        return Ok(ExitCode::from(2));
    };
    let on = action == "add";
    let path = agent.path();
    let changed = task_hooks::set(agent, &path, &molecp_data::registration::cli_binary(), on)?;
    let (name, path) = (agent.name(), path.display());
    let mut text = match (on, changed) {
        (true, true) => {
            format!("MoleCP: {name} now reports when a task ends ({path}). Restart running sessions once.\n")
        }
        (true, false) => format!("MoleCP: {name} already reports when a task ends.\n"),
        (false, true) => format!("MoleCP: the hooks were removed from {path}.\n"),
        (false, false) => format!("MoleCP: no hooks of MoleCP in {path}.\n"),
    };
    if let Some(note) = agent.note().filter(|_| on) {
        text = format!("{text}{note}\n");
    }
    output::out(&text);
    Ok(ExitCode::SUCCESS)
}

/// `--mcp`: the relay between the AI client's stdio and the MCP server inside the running app (ADR 0069).
fn mcp() -> ExitCode {
    let env = molecp_data::mcp_relay::RelayEnv::new(env!("CARGO_PKG_VERSION"));
    match molecp_data::mcp_relay::run(std::io::stdin().lock(), output::protocol_writer(), &env) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            output::err(&format!("MCP input failed: {e}"));
            ExitCode::from(1)
        }
    }
}

/// `--collect-catalog`: the catalog of one server through an open tunnel (as the app does on connect).
fn collect_catalog(server: &str, args: &[String]) -> Result<ExitCode, String> {
    use molecp_core::models::DatabaseEngine;
    let engine = if args.iter().any(|a| a == "--postgres") {
        DatabaseEngine::Postgresql
    } else {
        DatabaseEngine::Mysql
    };
    let port = value_of("--port", args)
        .and_then(|p| p.parse::<u16>().ok())
        .filter(|p| *p > 0);
    let user = value_of("--user", args);
    let client = molecp_data::db::detect_client(engine);
    let (Some(port), Some(user), Some(client)) = (port, user, client) else {
        return Err("--port and --user are required (and a mysql/psql client)".into());
    };
    // password only via environment, never as an argument
    let password = std::env::var("MOLECP_DB_PASSWORD")
        .ok()
        .map(molecp_ssh::secrets::Secret::new);
    let database = value_of("--database", args)
        .map(str::to_owned)
        .or_else(|| (engine == DatabaseEngine::Postgresql).then(|| "postgres".to_owned()));
    let connection = molecp_data::DatabaseConnection {
        engine,
        wire: molecp_data::db::Wire::Client,
        client,
        port,
        user: user.to_owned(),
        password,
        database,
        tls: molecp_sql::client::ClientTls::default(),
        sqlite: None,
        keep_open: None,
    };
    let schema = molecp_data::updater::collect(server, &connection)
        .map_err(|e| format!("{server}: could not read information_schema – {e}"))?;
    molecp_data::catalog_store::CatalogStore::default()
        .save(&schema)
        .map_err(|e| e.to_string())?;
    let summary = if schema.access {
        format!("{} tables", schema.tables.len())
    } else {
        "no access".to_owned()
    };
    output::out(&format!("{server}: {summary}\n"));
    Ok(ExitCode::SUCCESS)
}

/// Runs the self-test cases of every crate; exit 1 if any failed.
fn self_test() -> ExitCode {
    let mut checks = molecp_core::check::Checks::default();
    molecp_core::self_test::run(&mut checks);
    molecp_ssh::self_test::run(&mut checks);
    molecp_catalog::self_test::run(&mut checks);
    molecp_sql::self_test::run(&mut checks);
    molecp_api::self_test::run(&mut checks);
    molecp_logs::self_test::run(&mut checks);
    output::out(&checks.report());
    if checks.failures().is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

/// A connections file.
fn load_file(path: &Path) -> Result<ConnectionsFile, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    connections::load(&text).map_err(|e| e.to_string())
}

/// The app's store, then `./connections.yaml`.
fn default_servers_path() -> Option<PathBuf> {
    [
        paths::data_dir().join("connections.yaml"),
        PathBuf::from("connections.yaml"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

fn value_of<'a>(flag: &str, args: &'a [String]) -> Option<&'a str> {
    let i = args.iter().position(|a| a == flag)?;
    args.get(i + 1).map(String::as_str)
}
