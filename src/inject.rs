use crate::convert::StorageState;
use clap::ValueEnum;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use tempfile::Builder;

#[derive(Copy, Clone, Debug, Eq, PartialEq, ValueEnum)]
pub enum Target {
    /// Inject into agent-browser via `open` -> `state load` -> `open <url>`
    AgentBrowser,
    /// Inject into playwright-cli via `open` -> `state-load` -> `goto <url>`
    PlaywrightCli,
    /// Write standard Playwright storageState JSON (0600 permissions) to `--out`
    File,
}

#[derive(Debug, Clone)]
pub struct InjectOptions {
    pub target: Target,
    pub session: Option<String>,
    pub persist: bool,
    pub headed: bool,
    pub url: Option<String>,
    /// agent-browser `--engine` (e.g. `firefox`)
    pub ab_engine: Option<String>,
    /// playwright-cli `open --browser` (`chrome`, `firefox`, `webkit`, `msedge`)
    pub pw_browser: Option<String>,
    /// playwright-cli `open --profile <dir>`
    pub pw_profile: Option<PathBuf>,
    /// Output path when `target == Target::File`
    pub out: Option<PathBuf>,
}

/// Validates `--session` against `agent-browser` 0.45+ naming constraints
/// (Unicode letters/numbers, `-`, and `_` only).
pub fn validate_agent_browser_session(name: &str) -> Result<(), String> {
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!(
            "invalid agent-browser session name '{name}': only Unicode letters, numbers, '-' and '_' are allowed"
        ));
    }
    Ok(())
}

/// Writes `bytes` to `path` with owner-only (`0600`) permissions on Unix.
pub fn write_private_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        let mut file = fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(false)
            .mode(0o600)
            .open(path)?;
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        file.set_len(0)?;
        file.write_all(bytes)?;
        file.flush()
    }

    #[cfg(not(unix))]
    {
        fs::write(path, bytes)
    }
}

fn build_agent_browser_plan(
    opts: &InjectOptions,
    state_path: &str,
) -> Result<(Vec<String>, Vec<String>, Option<Vec<String>>), String> {
    let mut base = Vec::new();
    if let Some(ref s) = opts.session {
        validate_agent_browser_session(s)?;
        base.extend(["--session".to_owned(), s.clone()]);
    }

    let mut open_args = base.clone();
    if let Some(ref engine) = opts.ab_engine {
        open_args.extend(["--engine".to_owned(), engine.clone()]);
    }
    if opts.headed {
        open_args.push("--headed".to_owned());
    }
    if opts.persist {
        open_args.push("--restore".to_owned());
    }
    open_args.push("open".to_owned());

    let mut load_args = base.clone();
    load_args.extend([
        "state".to_owned(),
        "load".to_owned(),
        state_path.to_owned(),
    ]);

    let nav_args = opts.url.as_ref().map(|u| {
        let mut args = base;
        args.extend(["open".to_owned(), u.clone()]);
        args
    });

    Ok((open_args, load_args, nav_args))
}

fn build_playwright_cli_plan(
    opts: &InjectOptions,
    state_path: &str,
) -> (Vec<String>, Vec<String>, Option<Vec<String>>) {
    let mut base = Vec::new();
    if let Some(ref s) = opts.session {
        base.push(format!("-s={s}"));
    }

    let mut open_args = base.clone();
    open_args.push("open".to_owned());
    if opts.persist {
        open_args.push("--persistent".to_owned());
    }
    if let Some(ref profile) = opts.pw_profile {
        open_args.push("--profile".to_owned());
        open_args.push(profile.to_string_lossy().into_owned());
    }
    if opts.headed {
        open_args.push("--headed".to_owned());
    }
    if let Some(ref browser) = opts.pw_browser {
        open_args.push("--browser".to_owned());
        open_args.push(browser.clone());
    }

    let mut load_args = base.clone();
    load_args.extend(["state-load".to_owned(), state_path.to_owned()]);

    let nav_args = opts.url.as_ref().map(|u| {
        let mut args = base;
        args.extend(["goto".to_owned(), u.clone()]);
        args
    });

    (open_args, load_args, nav_args)
}

fn run_command(bin: &str, args: &[String]) -> Result<(), String> {
    let status = Command::new(bin)
        .args(args)
        .status()
        .map_err(|e| format!("failed to execute '{bin}': {e}"))?;
    if !status.success() {
        return Err(format!("'{bin}' exited with {status}"));
    }
    Ok(())
}

/// Executes the configured target action using `state`.
pub fn deliver(state: &StorageState, opts: &InjectOptions) -> Result<(), String> {
    match opts.target {
        Target::File => {
            let out_path = opts
                .out
                .as_ref()
                .ok_or_else(|| "--out <path> is required when --target file".to_owned())?;
            let bytes = serde_json::to_vec_pretty(state)
                .map_err(|e| format!("failed to serialize storageState: {e}"))?;
            write_private_file(out_path, &bytes)
                .map_err(|e| format!("failed to write '{}': {e}", out_path.display()))?;
            eprintln!(
                "Wrote {} cookies (0600) to {}",
                state.cookies.len(),
                out_path.display()
            );
            Ok(())
        }
        Target::AgentBrowser | Target::PlaywrightCli => {
            // Validate options before creating any secret temp file on disk.
            if opts.target == Target::AgentBrowser {
                if let Some(ref s) = opts.session {
                    validate_agent_browser_session(s)?;
                }
            }

            // `tempfile` creates files with 0600 permissions on Unix and unlinks on Drop.
            let mut tmp = Builder::new()
                .prefix("cookie-sync-")
                .suffix(".json")
                .tempfile()
                .map_err(|e| format!("failed to create temp state file: {e}"))?;
            serde_json::to_writer(&mut tmp, state)
                .map_err(|e| format!("failed to serialize temp state file: {e}"))?;
            tmp.flush()
                .map_err(|e| format!("failed to flush temp state file: {e}"))?;

            let tmp_path = tmp.path().to_string_lossy().into_owned();

            let (bin, open_args, load_args, nav_args) = match opts.target {
                Target::AgentBrowser => {
                    let (open_a, load_a, nav_a) = build_agent_browser_plan(opts, &tmp_path)?;
                    ("agent-browser", open_a, load_a, nav_a)
                }
                Target::PlaywrightCli => {
                    let (open_a, load_a, nav_a) = build_playwright_cli_plan(opts, &tmp_path);
                    ("playwright-cli", open_a, load_a, nav_a)
                }
                Target::File => unreachable!(),
            };

            // 1. Ensure session is running on `about:blank` before loading cookies.
            run_command(bin, &open_args)?;
            // 2. Load cookies in one batch, then immediately remove the temp file.
            let load_result = run_command(bin, &load_args);
            drop(tmp);
            load_result?;

            // 3. Optionally navigate to the target URL now that cookies are active.
            if let Some(args) = nav_args {
                run_command(bin, &args)?;
            }

            eprintln!("Injected {} cookies into {bin}.", state.cookies.len());
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_opts(target: Target) -> InjectOptions {
        InjectOptions {
            target,
            session: Some("gh-work".to_owned()),
            persist: true,
            headed: false,
            url: Some("https://github.com".to_owned()),
            ab_engine: None,
            pw_browser: None,
            pw_profile: None,
            out: None,
        }
    }

    #[test]
    fn agent_browser_plan_matches_045_cli() {
        let mut opts = base_opts(Target::AgentBrowser);
        opts.ab_engine = Some("firefox".to_owned());
        opts.headed = true;

        let (open, load, nav) = build_agent_browser_plan(&opts, "/tmp/s.json").unwrap();
        assert_eq!(
            open,
            vec![
                "--session",
                "gh-work",
                "--engine",
                "firefox",
                "--headed",
                "--restore",
                "open"
            ]
        );
        assert_eq!(
            load,
            vec!["--session", "gh-work", "state", "load", "/tmp/s.json"]
        );
        assert_eq!(
            nav.unwrap(),
            vec!["--session", "gh-work", "open", "https://github.com"]
        );
    }

    #[test]
    fn agent_browser_rejects_invalid_session_names() {
        assert!(validate_agent_browser_session("gh-work_1").is_ok());
        assert!(validate_agent_browser_session("my session").is_err());
        assert!(validate_agent_browser_session("a.b").is_err());
        assert!(validate_agent_browser_session("").is_err());
    }

    #[test]
    fn playwright_cli_plan_matches_0127_cli() {
        let mut opts = base_opts(Target::PlaywrightCli);
        opts.pw_browser = Some("chrome".to_owned());
        opts.pw_profile = Some(PathBuf::from("/tmp/pw-prof"));
        opts.headed = true;

        let (open, load, nav) = build_playwright_cli_plan(&opts, "/tmp/s.json");
        assert_eq!(
            open,
            vec![
                "-s=gh-work",
                "open",
                "--persistent",
                "--profile",
                "/tmp/pw-prof",
                "--headed",
                "--browser",
                "chrome"
            ]
        );
        assert_eq!(load, vec!["-s=gh-work", "state-load", "/tmp/s.json"]);
        assert_eq!(nav.unwrap(), vec!["-s=gh-work", "goto", "https://github.com"]);
    }
}
