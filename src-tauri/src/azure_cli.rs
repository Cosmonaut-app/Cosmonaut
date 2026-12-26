//! Thin wrapper around the Azure CLI (`az`) used for credential and metadata lookups.
//!
//! Cosmonaut never stores Azure AD credentials itself. Whenever it needs an access
//! token, an account key, or account metadata, it shells out to the CLI the user has
//! already signed in with. Every call site needs the same three things: run `az`,
//! turn a non-zero exit into a useful [`AppError`], and reject empty output. This
//! module centralizes that so the failure messages stay consistent.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use crate::error::AppError;

/// Where the Azure CLI is commonly installed.
///
/// A macOS app launched from Finder inherits a bare `PATH`
/// (`/usr/bin:/bin:/usr/sbin:/sbin`), so the Homebrew and MacPorts locations
/// have to be looked in explicitly — otherwise every CLI-backed feature fails in
/// the bundled app while working in `tauri dev`, where the shell's PATH is
/// inherited.
const AZ_FALLBACK_PATHS: [&str; 5] = [
    "/opt/homebrew/bin/az",
    "/usr/local/bin/az",
    "/usr/bin/az",
    "/opt/local/bin/az",
    "/snap/bin/az",
];

/// Overrides the discovered binary, for an install in an unusual place.
const AZ_PATH_ENV: &str = "COSMONAUT_AZ_PATH";

/// How long any one `az` invocation may take before it is abandoned.
///
/// The CLI normally answers in seconds. Without a ceiling a wedged invocation —
/// one waiting on an interactive prompt it can never receive, say — leaves the
/// UI spinning with nothing to report.
const AZ_TIMEOUT: Duration = Duration::from_secs(45);

/// Picks the `az` binary to run.
///
/// Split from the filesystem so the search order is testable: an explicit
/// override wins, then `PATH`, then the well-known install locations, and
/// finally the bare name so the error message still names the command.
fn resolve_binary(
    override_path: Option<String>,
    path_var: Option<String>,
    exists: impl Fn(&Path) -> bool,
) -> PathBuf {
    if let Some(explicit) = override_path.map(PathBuf::from) {
        return explicit;
    }

    if let Some(path_var) = path_var {
        for directory in path_var.split(':').filter(|entry| !entry.is_empty()) {
            let candidate = Path::new(directory).join("az");
            if exists(&candidate) {
                return candidate;
            }
        }
    }

    for fallback in AZ_FALLBACK_PATHS {
        let candidate = Path::new(fallback);
        if exists(candidate) {
            return candidate.to_path_buf();
        }
    }

    PathBuf::from("az")
}

fn az_binary() -> PathBuf {
    resolve_binary(
        std::env::var(AZ_PATH_ENV)
            .ok()
            .filter(|v| !v.trim().is_empty()),
        std::env::var("PATH").ok(),
        |candidate| candidate.is_file(),
    )
}

/// Marker substrings that indicate the user simply is not signed in.
const NOT_LOGGED_IN_MARKERS: [&str; 3] = ["az login", "Please run", "not logged in"];

/// Builds the trailing hint appended to CLI failures, nudging users to `az login`
/// when the stderr looks like an authentication problem.
fn login_hint(stderr: &str) -> &'static str {
    if NOT_LOGGED_IN_MARKERS
        .iter()
        .any(|marker| stderr.contains(marker))
    {
        " Run 'az login' first."
    } else {
        ""
    }
}

/// Formats a failed `az` invocation into a user-facing error message.
///
/// `action` describes what was being attempted, e.g. `"list Cosmos accounts"`.
fn describe_failure(action: &str, stderr: &str) -> String {
    let stderr = stderr.trim();
    let detail = if stderr.is_empty() {
        "unknown error"
    } else {
        stderr
    };
    format!(
        "Azure CLI failed to {}: {}.{}",
        action,
        detail,
        login_hint(stderr)
    )
}

/// Runs `az` with the given arguments and returns trimmed stdout.
///
/// `action` is used to build the error message when the CLI is missing or fails.
/// Extra arguments can be appended by the caller via [`run_with`].
pub async fn run(args: &[&str], action: &str) -> Result<String, AppError> {
    run_with(args, &[], action).await
}

/// Same as [`run`], with an additional set of arguments appended after `args`.
///
/// Used for optional flags such as `--subscription <id>` that are only present
/// for some calls.
pub async fn run_with(
    args: &[&str],
    extra_args: &[&str],
    action: &str,
) -> Result<String, AppError> {
    let program = az_binary();
    let owned: Vec<String> = args
        .iter()
        .chain(extra_args.iter())
        .map(|arg| arg.to_string())
        .collect();

    run_program(program, owned, AZ_TIMEOUT, action).await
}

/// Runs a program to completion, or kills it after `timeout`.
///
/// The child is driven on a blocking thread rather than through
/// `tokio::process`, whose child reaping depends on a signal driver being
/// installed on the runtime — when it is not, the future simply never completes
/// and the caller waits forever with nothing to show.
async fn run_program(
    program: PathBuf,
    args: Vec<String>,
    timeout: Duration,
    action: &str,
) -> Result<String, AppError> {
    let display = program.display().to_string();

    let outcome = tokio::task::spawn_blocking(move || run_blocking(&program, &args, timeout))
        .await
        .map_err(|err| {
            AppError::Connection(format!("Azure CLI task failed unexpectedly: {}", err))
        })?;

    match outcome {
        Outcome::Started(output) => {
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                return Err(AppError::Connection(describe_failure(action, &stderr)));
            }
            Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
        }
        Outcome::NotStarted(err) => Err(AppError::Connection(format!(
            "Failed to execute Azure CLI at '{}'. Ensure 'az' is installed, or set {} to its full \
             path: {}",
            display, AZ_PATH_ENV, err
        ))),
        Outcome::TimedOut => Err(AppError::Connection(format!(
            "Azure CLI did not respond within {} seconds while trying to {}, so it was stopped. \
             Run the command in a terminal to see what it is waiting for.",
            timeout.as_secs(),
            action
        ))),
    }
}

/// What became of one child process.
enum Outcome {
    Started(std::process::Output),
    NotStarted(std::io::Error),
    TimedOut,
}

/// How often the child is checked while waiting for it to finish.
const POLL_INTERVAL: Duration = Duration::from_millis(25);

/// Spawns the child, drains its output, and kills it if it overruns.
///
/// Both pipes are drained on their own threads: a child that fills the 64 KB
/// pipe buffer blocks until someone reads, and `az` output easily exceeds that,
/// so polling for exit without reading would deadlock.
fn run_blocking(program: &Path, args: &[String], timeout: Duration) -> Outcome {
    let mut child = match Command::new(program)
        .args(args)
        // Nothing can answer a prompt here, so a read of stdin must hit EOF
        // rather than block forever.
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(err) => return Outcome::NotStarted(err),
    };

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let stdout_reader = std::thread::spawn(move || read_all(stdout));
    let stderr_reader = std::thread::spawn(move || read_all(stderr));

    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Outcome::TimedOut;
                }
                std::thread::sleep(POLL_INTERVAL);
            }
            Err(err) => return Outcome::NotStarted(err),
        }
    };

    Outcome::Started(std::process::Output {
        status,
        stdout: stdout_reader.join().unwrap_or_default(),
        stderr: stderr_reader.join().unwrap_or_default(),
    })
}

fn read_all(stream: Option<impl std::io::Read>) -> Vec<u8> {
    let mut buffer = Vec::new();
    if let Some(mut stream) = stream {
        let _ = std::io::Read::read_to_end(&mut stream, &mut buffer);
    }
    buffer
}

/// Runs `az` and additionally rejects an empty (whitespace-only) stdout.
///
/// Use this for lookups where empty output means the value could not be resolved,
/// such as access tokens and account keys. `empty_message` is surfaced verbatim.
pub async fn run_non_empty(
    args: &[&str],
    action: &str,
    empty_message: &str,
) -> Result<String, AppError> {
    run_non_empty_with(args, &[], action, empty_message).await
}

/// [`run_non_empty`] with the extra-argument support of [`run_with`].
pub async fn run_non_empty_with(
    args: &[&str],
    extra_args: &[&str],
    action: &str,
    empty_message: &str,
) -> Result<String, AppError> {
    reject_empty(run_with(args, extra_args, action).await?, empty_message)
}

/// Turns empty CLI output into the caller's own error message.
///
/// Some lookups answer with a blank line rather than failing — an account key
/// the signed-in user cannot read, for instance — and an empty string stored as
/// a credential fails much later, somewhere unrelated.
fn reject_empty(value: String, empty_message: &str) -> Result<String, AppError> {
    if value.is_empty() {
        return Err(AppError::Connection(empty_message.to_string()));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_login_hint_detects_signed_out_stderr() {
        assert_eq!(
            login_hint("Please run 'az login' to setup account"),
            " Run 'az login' first."
        );
        assert_eq!(login_hint("ERROR: not logged in"), " Run 'az login' first.");
        assert_eq!(login_hint("Please run something"), " Run 'az login' first.");
    }

    #[test]
    fn test_login_hint_omitted_for_unrelated_errors() {
        assert_eq!(login_hint("ResourceNotFound: no such account"), "");
        assert_eq!(login_hint(""), "");
    }

    #[test]
    fn test_describe_failure_includes_action_and_detail() {
        let message = describe_failure("list Cosmos accounts", "  BadRequest: nope  ");
        assert_eq!(
            message,
            "Azure CLI failed to list Cosmos accounts: BadRequest: nope."
        );
    }

    #[test]
    fn test_describe_failure_falls_back_to_unknown_error() {
        let message = describe_failure("fetch Cosmos DB key", "   ");
        assert_eq!(
            message,
            "Azure CLI failed to fetch Cosmos DB key: unknown error."
        );
    }

    #[test]
    fn test_describe_failure_appends_login_hint() {
        let message = describe_failure("fetch an Azure Monitor token", "Please run 'az login'");
        assert!(message.ends_with(" Run 'az login' first."));
        assert!(message.starts_with("Azure CLI failed to fetch an Azure Monitor token:"));
    }

    #[test]
    fn reject_empty_turns_blank_output_into_the_callers_message() {
        assert_eq!(
            reject_empty("a-key".to_string(), "no key").expect("non-empty passes"),
            "a-key"
        );

        let Err(err) = reject_empty(String::new(), "Cosmos DB returned no key") else {
            panic!("empty output must fail");
        };
        assert!(err.to_string().contains("Cosmos DB returned no key"));
    }

    #[test]
    fn resolve_binary_prefers_an_explicit_override() {
        let resolved = resolve_binary(
            Some("/custom/az".to_string()),
            Some("/usr/bin".to_string()),
            |_| true,
        );
        assert_eq!(resolved, PathBuf::from("/custom/az"));
    }

    #[test]
    fn resolve_binary_ignores_a_blank_path_entry() {
        let resolved = resolve_binary(None, Some("::/tools".to_string()), |candidate| {
            candidate == Path::new("/tools/az")
        });
        assert_eq!(resolved, PathBuf::from("/tools/az"));
    }

    #[test]
    fn resolve_binary_walks_path_in_order() {
        let resolved = resolve_binary(None, Some("/first:/second".to_string()), |candidate| {
            candidate == Path::new("/second/az")
        });
        assert_eq!(resolved, PathBuf::from("/second/az"));
    }

    #[test]
    fn resolve_binary_falls_back_to_the_usual_install_locations() {
        // This is the bundled-app case: a Finder-launched app gets a bare PATH
        // that contains no Homebrew directory.
        let resolved = resolve_binary(
            None,
            Some("/usr/bin:/bin:/usr/sbin:/sbin".to_string()),
            |candidate| candidate == Path::new("/opt/homebrew/bin/az"),
        );
        assert_eq!(resolved, PathBuf::from("/opt/homebrew/bin/az"));
    }

    #[test]
    fn resolve_binary_searches_the_fallbacks_when_path_is_absent_entirely() {
        // A process started with no PATH at all still finds a normal install.
        let resolved = resolve_binary(None, None, |candidate| {
            candidate == Path::new("/usr/local/bin/az")
        });
        assert_eq!(resolved, PathBuf::from("/usr/local/bin/az"));
    }

    #[test]
    fn resolve_binary_ends_at_the_bare_command_name() {
        // Nothing was found, so the plain name is used and the failure message
        // still names the command the user has to install.
        let resolved = resolve_binary(None, Some("/usr/bin".to_string()), |_| false);
        assert_eq!(resolved, PathBuf::from("az"));
    }

    #[tokio::test]
    async fn run_program_returns_trimmed_stdout() {
        let output = run_program(
            PathBuf::from("/bin/echo"),
            vec!["hello".to_string()],
            Duration::from_secs(5),
            "say hello",
        )
        .await
        .expect("echo should succeed");

        assert_eq!(output, "hello");
    }

    #[tokio::test]
    async fn run_program_reports_a_non_zero_exit_with_its_stderr() {
        let output = run_program(
            PathBuf::from("/bin/sh"),
            vec!["-c".to_string(), "echo boom >&2; exit 1".to_string()],
            Duration::from_secs(5),
            "do the thing",
        )
        .await;

        let Err(err) = output else {
            panic!("a non-zero exit must fail");
        };
        assert!(err.to_string().contains("do the thing"), "got {}", err);
        assert!(err.to_string().contains("boom"), "got {}", err);
    }

    #[tokio::test]
    async fn run_program_gives_up_rather_than_waiting_forever() {
        // A CLI that never returns used to leave the UI spinning with nothing
        // to report; now it fails with something actionable.
        let result = run_program(
            PathBuf::from("/bin/sleep"),
            vec!["30".to_string()],
            Duration::from_millis(200),
            "list Cosmos accounts",
        )
        .await;

        let Err(err) = result else {
            panic!("a hung command must time out");
        };
        assert!(err.to_string().contains("did not respond"), "got {}", err);
        assert!(
            err.to_string().contains("list Cosmos accounts"),
            "got {}",
            err
        );
    }

    #[tokio::test]
    async fn run_program_names_the_binary_it_could_not_start() {
        let result = run_program(
            PathBuf::from("/nonexistent/az"),
            vec![],
            Duration::from_secs(5),
            "list Cosmos accounts",
        )
        .await;

        let Err(err) = result else {
            panic!("a missing binary must fail");
        };
        assert!(err.to_string().contains("/nonexistent/az"), "got {}", err);
        // The message points at the override, which is the way out when the CLI
        // lives somewhere unusual.
        assert!(err.to_string().contains(AZ_PATH_ENV), "got {}", err);
    }

    #[tokio::test]
    async fn output_larger_than_a_pipe_buffer_is_read_in_full() {
        // A pipe holds ~64 KB; a child that fills it blocks until someone reads,
        // so output this size is what proves the pipes are drained while the
        // process is still being waited on. `az cosmosdb list` easily exceeds it.
        let output = run_program(
            PathBuf::from("/bin/sh"),
            vec![
                "-c".to_string(),
                "for i in $(seq 1 20000); do echo 0123456789; done".to_string(),
            ],
            Duration::from_secs(30),
            "produce a lot of output",
        )
        .await
        .expect("large output should be read");

        assert_eq!(output.len(), 20000 * 11 - 1);
    }

    #[tokio::test]
    async fn a_command_that_reads_stdin_does_not_block() {
        // stdin is closed, so a prompt gets EOF instead of hanging the app.
        let output = run_program(
            PathBuf::from("/bin/cat"),
            vec![],
            Duration::from_secs(5),
            "read stdin",
        )
        .await
        .expect("cat should finish on EOF");

        assert_eq!(output, "");
    }

    #[tokio::test]
    async fn test_run_reports_missing_binary_as_connection_error() {
        // `az` may or may not exist on the test machine; either way an unknown
        // subcommand must surface as a Connection error rather than a panic.
        let result = run(
            &["cosmonaut-nonexistent-subcommand"],
            "run a nonexistent command",
        )
        .await;
        let err = result.expect_err("nonexistent subcommand must fail");
        assert!(matches!(err, AppError::Connection(_)));
    }
}
