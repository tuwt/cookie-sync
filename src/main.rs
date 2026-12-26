mod convert;
mod inject;

use clap::Parser;
use convert::{build_storage_state, normalize_targets};
use inject::{deliver, validate_agent_browser_session, InjectOptions, Target};
use rookie_cookies::{profiles, read, ReadRequest};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;

#[derive(Parser, Debug)]
#[command(
    name = "cookie-sync",
    version,
    about = "Extract local browser cookies via rookie-cookies and inject into agent-browser or playwright-cli"
)]
struct Cli {
    /// Target tool or output mode
    #[arg(short, long, value_enum, default_value_t = Target::AgentBrowser)]
    target: Target,

    /// Source browser ID (chrome, brave, edge, arc, firefox, safari, ...)
    #[arg(short, long, default_value = "chrome")]
    browser: String,

    /// List discovered profiles for --browser without decrypting cookies
    #[arg(long)]
    list_profiles: bool,

    /// Source browser profile (directory name, display name, or full path; e.g. Default, "Profile 1")
    #[arg(short, long)]
    profile: Option<String>,

    /// Include Firefox/Gecko session store cookies (no-op for Chromium)
    #[arg(long)]
    include_session: bool,

    /// Keep CHIPS-partitioned and Firefox container-isolated cookies (excluded by default)
    #[arg(long)]
    include_isolated: bool,

    /// Cookie domains to sync (repeatable, e.g. -d github.com -d githubusercontent.com).
    /// If omitted, defaults to the hostname of --url.
    #[arg(short, long)]
    domain: Vec<String>,

    /// Session name for agent-browser (--session) or playwright-cli (-s=)
    #[arg(short, long)]
    session: Option<String>,

    /// Persist session state (agent-browser `--restore` / playwright-cli `open --persistent`)
    #[arg(long)]
    persist: bool,

    /// Launch target browser in headed mode
    #[arg(long)]
    headed: bool,

    /// URL to open after cookies are injected (also provides default --domain if -d is omitted)
    #[arg(short, long)]
    url: Option<String>,

    /// agent-browser engine override (e.g. firefox)
    #[arg(long)]
    ab_engine: Option<String>,

    /// playwright-cli browser override (chrome, firefox, webkit, msedge)
    #[arg(long)]
    pw_browser: Option<String>,

    /// playwright-cli persistent profile directory (`open --profile <dir>`)
    #[arg(long)]
    pw_profile: Option<PathBuf>,

    /// Output file path when `--target file`
    #[arg(short, long)]
    out: Option<PathBuf>,

    /// Extraction timeout in seconds
    #[arg(long, default_value_t = 30)]
    timeout_secs: u64,

    /// Print matched cookie metadata (redacted values) without writing or injecting
    #[arg(long)]
    dry_run: bool,
}

fn run(cli: Cli) -> Result<(), String> {
    if cli.list_profiles {
        let list = profiles(&cli.browser)
            .map_err(|e| format!("failed to list profiles [{}]: {e}", e.code()))?;
        let rendered = serde_json::to_string_pretty(&list)
            .map_err(|e| format!("failed to serialize profiles: {e}"))?;
        println!("{rendered}");
        return Ok(());
    }

    let raw_domains = if !cli.domain.is_empty() {
        cli.domain.clone()
    } else if let Some(ref u) = cli.url {
        vec![u.clone()]
    } else {
        return Err(
            "at least one --domain (-d) or --url (-u) is required (or pass --list-profiles)"
                .to_owned(),
        );
    };

    let targets = normalize_targets(&raw_domains);
    if targets.is_empty() {
        return Err(format!(
            "could not parse any valid domain from {raw_domains:?}"
        ));
    }

    if cli.target == Target::File && cli.out.is_none() && !cli.dry_run {
        return Err("--out <path> is required when --target file".to_owned());
    }

    if cli.target == Target::AgentBrowser && !cli.dry_run {
        if let Some(ref s) = cli.session {
            validate_agent_browser_session(s)?;
        }
    }

    let mut req = ReadRequest::browser(&cli.browser)
        .timeout(Duration::from_secs(cli.timeout_secs));
    if let Some(ref profile) = cli.profile {
        req = req.profile(profile);
    }
    if cli.include_session {
        req = req.include_session();
    }

    let snapshot = read(req)
        .map_err(|e| format!("rookie-cookies read failed [{}]: {e}", e.code()))?;

    for warning in snapshot.warnings() {
        eprintln!("warning: {warning}");
    }

    let state = build_storage_state(
        snapshot.into_detailed_cookies(),
        &targets,
        cli.include_isolated,
    );

    if state.cookies.is_empty() {
        return Err(format!("no matching cookies found for {targets:?}"));
    }

    if cli.dry_run {
        for c in &state.cookies {
            println!(
                "{}\t{}\tpath={}\tsecure={}\thttpOnly={}\tsession={}\tsameSite={}",
                c.domain,
                c.name,
                c.path,
                c.secure,
                c.http_only,
                c.expires < 0.0,
                c.same_site.unwrap_or("Unspecified"),
            );
        }
        eprintln!(
            "Matched {} cookies for {:?} (dry-run, values redacted).",
            state.cookies.len(),
            targets
        );
        return Ok(());
    }

    let opts = InjectOptions {
        target: cli.target,
        session: cli.session,
        persist: cli.persist,
        headed: cli.headed,
        url: cli.url,
        ab_engine: cli.ab_engine,
        pw_browser: cli.pw_browser,
        pw_profile: cli.pw_profile,
        out: cli.out,
    };

    deliver(&state, &opts)
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}
