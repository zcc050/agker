//! npm-backed install / uninstall for the agent catalog.
//!
//! Installation runs the host's npm against a private prefix so the app owns
//! its binaries and never depends on a user's global node_modules. The command
//! is deliberately synchronous: callers run it on a blocking thread and stream
//! the captured lines to the UI.
//!
//! Every exec here goes through [`apply_runtime_env`]: on Linux npm is a
//! symlink to `npm-cli.js` with a `#!/usr/bin/env node` shebang, and every
//! installed agent binary is a shim of the same shape. A private runtime lives
//! in `$AGKER_HOME/node`, which is not on PATH, so spawning one of those shims
//! without first putting its `bin` in front of PATH fails inside `spawn()` —
//! before npm has printed a single line. That failure mode is why installs
//! used to leave a downloaded Node behind and no `npm-global` directory.

use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::locate;
use crate::runtime::{self, NodeRuntime};

/// Mirror of the public npm registry, reachable from mainland networks.
pub const REGISTRY: &str = "https://registry.npmmirror.com";
/// Hard cap for one install; a hung npm must not pin a worker forever.
pub const INSTALL_TIMEOUT: Duration = Duration::from_secs(600);
/// How many trailing output lines to keep for the failure message.
const TAIL_LINES: usize = 20;

/// One installable agent: npm package plus the binary name it provides.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentSpec {
    pub id: &'static str,
    pub package: &'static str,
    pub binary: &'static str,
}

/// Single source of truth for what each agent id maps to on npm.
pub const CATALOG: &[AgentSpec] = &[
    AgentSpec {
        id: "claude",
        package: "@anthropic-ai/claude-code",
        binary: "claude",
    },
    AgentSpec {
        id: "codex",
        package: "@openai/codex",
        binary: "codex",
    },
    AgentSpec {
        id: "opencode",
        package: "@opencode/cli",
        binary: "opencode",
    },
    AgentSpec {
        id: "gemini",
        package: "@google/gemini-cli",
        binary: "gemini",
    },
    AgentSpec {
        id: "kimi",
        package: "@moonshot-ai/kimi-code",
        binary: "kimi",
    },
    AgentSpec {
        id: "codebuddy",
        package: "@tencent-ai/codebuddy-code",
        binary: "codebuddy",
    },
    AgentSpec {
        id: "dsh",
        package: "@deepseek-ai/dsh",
        binary: "dsh",
    },
    AgentSpec {
        id: "pi",
        package: "@earendil-works/pi-coding-agent",
        binary: "pi",
    },
    AgentSpec {
        id: "mcode",
        package: "@minimax-ai/code",
        binary: "mcode",
    },
    AgentSpec {
        id: "zcode",
        package: "zcode-app-cli",
        binary: "zcode",
    },
];

pub fn spec_of(id: &str) -> Option<&'static AgentSpec> {
    CATALOG.iter().find(|spec| spec.id == id)
}

/// Error surface kept small so the UI can show one actionable line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentError {
    UnknownAgent(String),
    NpmMissing,
    Runtime(String),
    Spawn(String),
    Timeout,
    Failed { code: Option<i32>, tail: String },
    BinaryMissing(PathBuf),
}

impl std::fmt::Display for AgentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AgentError::UnknownAgent(id) => write!(f, "unknown agent: {id}"),
            AgentError::NpmMissing => write!(f, "npm not found: install Node.js or set AGKER_NPM"),
            AgentError::Runtime(message) => write!(f, "node runtime unavailable: {message}"),
            AgentError::Spawn(err) => write!(f, "cannot start npm: {err}"),
            AgentError::Timeout => write!(f, "npm timed out after {}s", INSTALL_TIMEOUT.as_secs()),
            AgentError::Failed { code, tail } => {
                let code = code
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "signal".into());
                if tail.is_empty() {
                    write!(f, "npm failed (exit {code})")
                } else {
                    write!(f, "npm failed (exit {code}): {tail}")
                }
            }
            AgentError::BinaryMissing(path) => {
                write!(f, "installed binary not found: {}", path.display())
            }
        }
    }
}

impl std::error::Error for AgentError {}

type LineSink = Arc<Mutex<Box<dyn FnMut(&'static str, String) + Send>>>;

/// Absolute path of npm, preferring the AGKER_NPM override.
pub fn npm_path() -> Option<PathBuf> {
    if let Some(raw) = std::env::var_os("AGKER_NPM") {
        let path = PathBuf::from(raw);
        // An explicit override that does not exist is a configuration error,
        // not a reason to fall back to a different npm.
        return is_executable(&path).then_some(path);
    }
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(if cfg!(windows) { "npm.cmd" } else { "npm" });
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

pub fn npm_available() -> bool {
    npm_path().is_some()
}

/// Install diagnostics, appended to `$AGKER_HOME/logs/agent-install.log`.
///
/// The packaged app runs on a NAS with no reachable shell, so this file and the
/// lines streamed to the UI are the only way to find out why an install failed.
/// Outside the package (`AGKER_HOME` unset) the lines go to stderr rather than
/// being dropped.
#[derive(Clone)]
struct InstallLog {
    file: Option<PathBuf>,
}

impl InstallLog {
    fn new() -> Self {
        let file = std::env::var_os("AGKER_HOME")
            .map(|_| runtime::data_home().join("logs").join("agent-install.log"));
        if let Some(dir) = file.as_ref().and_then(|path| path.parent()) {
            let _ = std::fs::create_dir_all(dir);
        }
        InstallLog { file }
    }

    fn line(&self, tag: &str, message: &str) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|elapsed| elapsed.as_secs())
            .unwrap_or(0);
        match &self.file {
            Some(path) => {
                if let Ok(mut file) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                {
                    let _ = writeln!(file, "[{stamp}] {tag}: {message}");
                }
            }
            None => eprintln!("agker install [{tag}]: {message}"),
        }
    }
}

/// The interpreter named by the shebang, e.g. `#!/usr/bin/env node`.
fn needs_node(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let mut line = String::new();
    if BufReader::new(file).read_line(&mut line).is_err() || !line.starts_with("#!") {
        return false;
    }
    line.split_whitespace().skip(1).any(|word| {
        Path::new(word)
            .file_stem()
            .is_some_and(|stem| stem == "node")
    })
}

/// Puts the private runtime in front of the child's search paths.
///
/// `#!/usr/bin/env node` is resolved through PATH and the bundled Node needs
/// `libatomic.so.1` from `lib_dir`; neither is in the parent's environment, so
/// both have to be handed to the child explicitly.
fn apply_runtime_env(cmd: &mut Command, runtime: &NodeRuntime) {
    cmd.env(
        "PATH",
        runtime::prepend_search_path(&runtime.bin_dir, std::env::var_os("PATH")),
    );
    #[cfg(unix)]
    if runtime.lib_dir.is_dir() {
        cmd.env(
            "LD_LIBRARY_PATH",
            runtime::prepend_search_path(&runtime.lib_dir, std::env::var_os("LD_LIBRARY_PATH")),
        );
    }
}

/// Builds the command for `program`, wiring in `runtime` when there is one.
///
/// A shim without a Node behind it dies inside `env` with no output at all, so
/// report that instead of spawning something that cannot work. When a runtime is
/// present it goes in front of PATH even for a plain shell script: npm spawns
/// the node shims of the packages it links, and those inherit this environment.
fn command_for(
    program: &Path,
    runtime: Option<&NodeRuntime>,
    log: &InstallLog,
) -> Result<Command, AgentError> {
    let mut command = Command::new(program);
    match runtime {
        Some(runtime) => apply_runtime_env(&mut command, runtime),
        None if needs_node(program) => {
            log.line(
                "runtime",
                &format!(
                    "{} needs node but no Node runtime was found",
                    program.display()
                ),
            );
            return Err(AgentError::Runtime(format!(
                "{} needs a Node runtime but none was found: set AGKER_NODE or allow the installer to download one",
                program.display()
            )));
        }
        None => {}
    }
    Ok(command)
}

/// The Node that belongs to `npm`, when one can be found.
///
/// Every layout this app creates or inherits keeps `node` next to `npm`, so the
/// sibling wins; otherwise fall back to whatever `launch_runtime` can resolve.
fn runtime_for(npm: &Path) -> Option<NodeRuntime> {
    if let Some(bin_dir) = npm.parent() {
        let node = bin_dir.join(if cfg!(windows) { "node.exe" } else { "node" });
        if node.is_file() {
            let lib_dir = bin_dir
                .parent()
                .map(|parent| parent.join("lib"))
                .unwrap_or_else(|| PathBuf::from("lib"));
            return Some(NodeRuntime {
                node,
                npm: npm.to_path_buf(),
                bin_dir: bin_dir.to_path_buf(),
                lib_dir,
            });
        }
    }
    runtime::launch_runtime(&runtime::data_home())
}

/// Installs `id` into `prefix`, streaming every output line to `on_line`.
/// Returns the version reported by the freshly installed binary.
///
/// The runtime is resolved first so a host without Node still works: a private
/// Node is downloaded into the data directory on demand (see `runtime`).
pub fn install_agent(
    id: &str,
    prefix: &Path,
    mut on_line: impl FnMut(&'static str, String) + Send + 'static,
) -> Result<String, AgentError> {
    let home = crate::runtime::data_home();
    let log = InstallLog::new();
    log.line(
        "install",
        &format!("resolving Node runtime in {}", home.display()),
    );
    let runtime =
        crate::runtime::ensure_node_blocking(&home, |stage| on_line("runtime", stage.to_string()))
            .map_err(|message| {
                log.line("runtime", &message);
                AgentError::Runtime(message)
            })?;
    log.line(
        "runtime",
        &format!(
            "node={} npm={}",
            runtime.node.display(),
            runtime.npm.display()
        ),
    );
    install_inner(id, prefix, &runtime.npm, Some(&runtime), &log, on_line)
}

/// Core installer with an explicit npm path; `None` models a host without npm.
/// Callers that already ran `ensure_node` pass the absolute path of its npm; the
/// matching runtime is derived from it so npm's own `env node` shebang resolves.
pub fn install_agent_with_npm(
    id: &str,
    prefix: &Path,
    npm: Option<&Path>,
    on_line: impl FnMut(&'static str, String) + Send + 'static,
) -> Result<String, AgentError> {
    let npm = npm.ok_or(AgentError::NpmMissing)?;
    let log = InstallLog::new();
    let runtime = runtime_for(npm);
    match runtime.as_ref() {
        Some(runtime) => log.line(
            "runtime",
            &format!(
                "node={} bin={}",
                runtime.node.display(),
                runtime.bin_dir.display()
            ),
        ),
        None => log.line(
            "runtime",
            "no Node runtime resolved; only a non-node npm can run",
        ),
    }
    install_inner(id, prefix, npm, runtime.as_ref(), &log, on_line)
}

fn install_inner(
    id: &str,
    prefix: &Path,
    npm: &Path,
    runtime: Option<&NodeRuntime>,
    log: &InstallLog,
    on_line: impl FnMut(&'static str, String) + Send + 'static,
) -> Result<String, AgentError> {
    let spec = spec_of(id).ok_or_else(|| AgentError::UnknownAgent(id.to_string()))?;
    log.line(
        "install",
        &format!("{} ({}) into {}", id, spec.package, prefix.display()),
    );

    let args = [
        "install".to_string(),
        "--global".to_string(),
        "--prefix".to_string(),
        prefix.to_string_lossy().into_owned(),
        "--registry".to_string(),
        REGISTRY.to_string(),
        "--no-audit".to_string(),
        "--no-fund".to_string(),
        spec.package.to_string(),
    ];
    let (status, tail) = run_npm(npm, &args, runtime, log, on_line)?;
    if !status.success() {
        log.line(
            "install",
            &format!("npm failed (exit {:?}): {tail}", status.code()),
        );
        return Err(AgentError::Failed {
            code: status.code(),
            tail,
        });
    }

    let bin_dir = prefix.join("bin");
    let path = locate(spec.id, Some(&bin_dir))
        .ok_or_else(|| AgentError::BinaryMissing(bin_dir.join(spec.binary)))?;
    // locate also searches PATH; a pre-existing global install must not make a
    // failed private install look successful.
    if path.parent() != Some(bin_dir.as_path()) {
        log.line(
            "install",
            &format!(
                "{} resolved outside {}; treating as missing",
                path.display(),
                bin_dir.display()
            ),
        );
        return Err(AgentError::BinaryMissing(bin_dir.join(spec.binary)));
    }
    let version = probe_version_sync(&path, runtime, log).unwrap_or_else(|| "unknown".into());
    log.line("install", &format!("{} ready ({version})", path.display()));
    Ok(version)
}

/// Removes `id` from `prefix`; npm deletes the binary along with the package.
pub fn uninstall_agent(id: &str, prefix: &Path) -> Result<(), AgentError> {
    // Prefer the host npm, but a bootstrapped private npm must work too or an
    // install made by `install_agent` could never be undone.
    let npm = npm_path().or_else(|| crate::runtime::existing_npm(&crate::runtime::data_home()));
    uninstall_agent_with_npm(id, prefix, npm.as_deref())
}

pub fn uninstall_agent_with_npm(
    id: &str,
    prefix: &Path,
    npm: Option<&Path>,
) -> Result<(), AgentError> {
    let spec = spec_of(id).ok_or_else(|| AgentError::UnknownAgent(id.to_string()))?;
    let npm = npm.ok_or(AgentError::NpmMissing)?;
    let log = InstallLog::new();
    let runtime = runtime_for(npm);
    log.line(
        "uninstall",
        &format!("{} ({}) from {}", id, spec.package, prefix.display()),
    );
    let args = [
        "uninstall".to_string(),
        "--global".to_string(),
        "--prefix".to_string(),
        prefix.to_string_lossy().into_owned(),
        spec.package.to_string(),
    ];
    // Keep the output: an uninstall that fails silently is indistinguishable
    // from one that never ran.
    let sink_log = log.clone();
    let (status, tail) = run_npm(npm, &args, runtime.as_ref(), &log, move |stream, line| {
        sink_log.line(stream, &line);
    })?;
    if status.success() {
        log.line("uninstall", "done");
        Ok(())
    } else {
        log.line(
            "uninstall",
            &format!("npm failed (exit {:?}): {tail}", status.code()),
        );
        Err(AgentError::Failed {
            code: status.code(),
            tail,
        })
    }
}

/// Runs npm with piped output, forwarding lines and returning the exit status
/// plus the trailing output (for failure messages).
fn run_npm(
    npm: &Path,
    args: &[String],
    runtime: Option<&NodeRuntime>,
    log: &InstallLog,
    on_line: impl FnMut(&'static str, String) + Send + 'static,
) -> Result<(std::process::ExitStatus, String), AgentError> {
    log.line("npm", &format!("{} {}", npm.display(), args.join(" ")));
    let mut command = command_for(npm, runtime, log)?;
    let mut child = command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| {
            let message = format!("cannot start {}: {err}", npm.display());
            log.line("npm", &message);
            AgentError::Spawn(message)
        })?;

    let sink: LineSink = Arc::new(Mutex::new(Box::new(on_line)));
    let tail = Arc::new(Mutex::new(VecDeque::<String>::with_capacity(TAIL_LINES)));
    let stdout = child
        .stdout
        .take()
        .map(|out| spawn_reader("stdout", out, Arc::clone(&sink), Arc::clone(&tail)));
    let stderr = child
        .stderr
        .take()
        .map(|err| spawn_reader("stderr", err, Arc::clone(&sink), Arc::clone(&tail)));

    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() >= INSTALL_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                join_readers(stdout, stderr);
                log.line(
                    "npm",
                    &format!("timed out after {}s", INSTALL_TIMEOUT.as_secs()),
                );
                return Err(AgentError::Timeout);
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                join_readers(stdout, stderr);
                log.line("npm", &format!("wait failed: {err}"));
                return Err(AgentError::Spawn(err.to_string()));
            }
        }
    };

    // Drain remaining lines before reporting completion so the UI never sees
    // "done" ahead of the last install line.
    join_readers(stdout, stderr);
    let tail = tail
        .lock()
        .map(|lines| lines.iter().cloned().collect::<Vec<_>>().join("\n"))
        .unwrap_or_default();
    log.line("npm", &format!("exit {:?}", status.code()));
    Ok((status, tail))
}

fn spawn_reader<R: std::io::Read + Send + 'static>(
    stream: &'static str,
    reader: R,
    sink: LineSink,
    tail: Arc<Mutex<VecDeque<String>>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut lines = BufReader::new(reader).lines();
        while let Some(Ok(line)) = lines.next() {
            if let Ok(mut tail) = tail.lock() {
                if tail.len() == TAIL_LINES {
                    tail.pop_front();
                }
                tail.push_back(line.clone());
            }
            if let Ok(mut sink) = sink.lock() {
                (sink)(stream, line);
            }
        }
    })
}

/// Waits for the readers, but never forever: a killed npm can leave a
/// grandchild holding the pipe open, and the timeout must stay a timeout.
fn join_readers(
    stdout: Option<std::thread::JoinHandle<()>>,
    stderr: Option<std::thread::JoinHandle<()>>,
) {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let done = stdout.as_ref().is_none_or(|handle| handle.is_finished())
            && stderr.as_ref().is_none_or(|handle| handle.is_finished());
        if done || Instant::now() >= deadline {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    if let Some(handle) = stdout
        && handle.is_finished()
    {
        let _ = handle.join();
    }
    if let Some(handle) = stderr
        && handle.is_finished()
    {
        let _ = handle.join();
    }
}

/// Reads the version of a freshly installed binary.
///
/// Installed agent binaries are node shims, so they need the same runtime the
/// install used; a probe that fails is logged rather than silently reported as
/// "unknown", because it is the first sign that the shim cannot run.
fn probe_version_sync(
    path: &Path,
    runtime: Option<&NodeRuntime>,
    log: &InstallLog,
) -> Option<String> {
    let mut command = match command_for(path, runtime, log) {
        Ok(command) => command,
        Err(err) => {
            log.line("probe", &format!("{}: {err}", path.display()));
            return None;
        }
    };
    let out = match command.arg("--version").stdin(Stdio::null()).output() {
        Ok(out) => out,
        Err(err) => {
            log.line("probe", &format!("cannot start {}: {err}", path.display()));
            return None;
        }
    };
    let text = String::from_utf8_lossy(&out.stdout);
    match text.lines().map(str::trim).find(|line| !line.is_empty()) {
        Some(version) => Some(version.to_string()),
        None => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            let detail = stderr
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .unwrap_or("no output");
            log.line(
                "probe",
                &format!(
                    "{} --version produced nothing ({}): {detail}",
                    path.display(),
                    out.status
                ),
            );
            None
        }
    }
}

/// Version of an installed agent binary, run with the same runtime installs use.
///
/// Agent binaries are node shims, so a bare `Command::new(path)` cannot run them
/// on a NAS where Node lives only in the app's data directory.
pub fn probe_agent_version(path: &Path) -> Option<String> {
    let log = InstallLog::new();
    let runtime = runtime::launch_runtime(&runtime::data_home());
    probe_version_sync(path, runtime.as_ref(), &log)
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        match std::fs::metadata(path) {
            Ok(meta) => meta.is_file() && meta.permissions().mode() & 0o111 != 0,
            Err(_) => false,
        }
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// Test-only helpers live below; they write throwaway scripts outside the crate.
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    fn scratch_dir(name: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "agker-install-{name}-{}-{stamp}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        dir
    }

    fn write_executable(path: &Path, body: &str) {
        let mut file = std::fs::File::create(path).expect("create script");
        file.write_all(body.as_bytes()).expect("write script");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))
                .expect("chmod script");
        }
    }

    /// Fake npm: records argv, creates `prefix/bin/<binary>` for the package,
    /// and prints a version. Unknown commands fail loudly.
    fn fake_npm(dir: &Path) -> PathBuf {
        let args_file = dir.join("args.txt");
        let script = dir.join("npm");
        let body = format!(
            r#"#!/bin/sh
printf '%s\n' "$@" > '{}'
cmd="$1"
prefix=""
pkg=""
prev=""
for arg in "$@"; do
  if [ "$prev" = "--prefix" ]; then prefix="$arg"; fi
  prev="$arg"
  pkg="$arg"
done
case "$cmd" in
  install)
    echo "fake npm installing $pkg into $prefix"
    mkdir -p "$prefix/bin"
    case "$pkg" in
      @openai/codex) bin=codex; ver="0.9.1-fake" ;;
      *) bin=claude; ver="9.9.9-fake" ;;
    esac
    printf '#!/bin/sh\necho "%s"\n' "$ver" > "$prefix/bin/$bin"
    chmod +x "$prefix/bin/$bin"
    echo "added 1 package"
    ;;
  uninstall)
    echo "fake npm removing $pkg"
    rm -f "$prefix/bin/codex"
    echo "removed 1 package"
    ;;
  *)
    echo "unknown command: $cmd" >&2
    exit 1
    ;;
esac
"#,
            args_file.display()
        );
        write_executable(&script, &body);
        script
    }

    #[test]
    fn fake_npm_receives_expected_arguments() {
        let dir = scratch_dir("args");
        let npm = fake_npm(&dir);
        let prefix = dir.join("prefix");

        let version = install_agent_with_npm("claude", &prefix, Some(&npm), |_, _| {})
            .expect("install succeeds");
        assert_eq!(version, "9.9.9-fake");

        let recorded = std::fs::read_to_string(dir.join("args.txt")).expect("argv recorded");
        let args: Vec<&str> = recorded.lines().collect();
        assert_eq!(args[0], "install");
        assert!(args.contains(&"--global"));
        assert!(args.contains(&"--prefix"), "argv: {args:?}");
        assert!(
            args.contains(&prefix.to_string_lossy().as_ref()),
            "argv: {args:?}"
        );
        assert!(args.contains(&"--registry"), "argv: {args:?}");
        assert!(args.contains(&REGISTRY), "argv: {args:?}");
        assert!(args.contains(&"--no-audit"));
        assert!(args.contains(&"--no-fund"));
        assert_eq!(args.last(), Some(&"@anthropic-ai/claude-code"));
    }

    #[test]
    fn install_places_binary_and_reports_version() {
        let dir = scratch_dir("locate");
        let npm = fake_npm(&dir);
        let prefix = dir.join("prefix");

        let version = install_agent_with_npm("codex", &prefix, Some(&npm), |_, _| {})
            .expect("install succeeds");
        assert_eq!(version, "0.9.1-fake");

        let found = locate("codex", Some(&prefix.join("bin"))).expect("locate finds codex");
        assert_eq!(found, prefix.join("bin").join("codex"));
        assert!(found.is_file());
    }

    #[test]
    fn missing_npm_is_actionable() {
        let dir = scratch_dir("nonpm");
        let err = install_agent_with_npm("claude", &dir.join("prefix"), None, |_, _| {})
            .expect_err("no npm");
        assert_eq!(
            err.to_string(),
            "npm not found: install Node.js or set AGKER_NPM"
        );
    }

    #[test]
    fn uninstall_removes_binary() {
        let dir = scratch_dir("uninstall");
        let npm = fake_npm(&dir);
        let prefix = dir.join("prefix");
        install_agent_with_npm("codex", &prefix, Some(&npm), |_, _| {}).expect("install succeeds");
        assert!(prefix.join("bin").join("codex").is_file());

        uninstall_agent_with_npm("codex", &prefix, Some(&npm)).expect("uninstall succeeds");
        assert!(!prefix.join("bin").join("codex").exists());
    }

    #[test]
    fn unknown_agent_is_rejected() {
        let dir = scratch_dir("unknown");
        let err = install_agent_with_npm("nope", &dir, Some(Path::new("/bin/true")), |_, _| {})
            .expect_err("unknown");
        assert!(matches!(err, AgentError::UnknownAgent(_)));
    }

    /// A private runtime laid out like the real one: `bin/node` plus `bin/npm`
    /// symlinked to a `#!/usr/bin/env node` script, exactly how npm ships.
    ///
    /// `node` is the fake interpreter: it records being called and then executes
    /// the install/uninstall logic in its place, which is what makes the test
    /// fail when the child environment is not wired up.
    fn shim_runtime(dir: &Path) -> PathBuf {
        let bin = dir.join("runtime").join("bin");
        std::fs::create_dir_all(&bin).expect("create runtime bin");
        let calls = dir.join("node-calls.txt");

        let node = bin.join("node");
        let body = format!(
            r#"#!/bin/sh
printf '%s\n' "$@" >> '{}'
shift
cmd="$1"
prefix=""
pkg=""
prev=""
for arg in "$@"; do
  if [ "$prev" = "--prefix" ]; then prefix="$arg"; fi
  prev="$arg"
  pkg="$arg"
done
case "$cmd" in
  install)
    mkdir -p "$prefix/bin"
    printf '#!/bin/sh\necho "shim-1.2.3"\n' > "$prefix/bin/claude"
    chmod +x "$prefix/bin/claude"
    echo "added 1 package"
    ;;
  uninstall)
    rm -f "$prefix/bin/claude"
    echo "removed 1 package"
    ;;
  *)
    echo "unknown command: $cmd" >&2
    exit 1
    ;;
esac
"#,
            calls.display()
        );
        write_executable(&node, &body);

        let cli = bin.join("npm-cli.js");
        write_executable(
            &cli,
            "#!/usr/bin/env node\n// replaced by the fake interpreter\n",
        );
        #[cfg(unix)]
        std::os::unix::fs::symlink("npm-cli.js", bin.join("npm")).expect("link npm");
        #[cfg(not(unix))]
        std::fs::copy(&cli, bin.join("npm")).expect("copy npm");

        calls
    }

    /// The defect this guards: `bin/npm` is only reachable through
    /// `#!/usr/bin/env node`, so without the private `bin` in PATH the spawn
    /// fails before npm prints anything.
    #[test]
    fn npm_shim_runs_through_its_private_node() {
        let dir = scratch_dir("shim");
        let calls = shim_runtime(&dir);
        let npm = dir.join("runtime").join("bin").join("npm");
        let prefix = dir.join("prefix");

        let version = install_agent_with_npm("claude", &prefix, Some(&npm), |_, _| {})
            .expect("install succeeds");
        assert_eq!(version, "shim-1.2.3");
        assert!(prefix.join("bin").join("claude").is_file());

        let recorded = std::fs::read_to_string(&calls).expect("fake node was invoked");
        // The kernel hands the interpreter the script path as argv[1]; the point
        // is that our node ran at all, which only happens with the wired PATH.
        assert!(recorded.contains("install"), "node argv: {recorded}");
        assert!(
            recorded.contains(&prefix.to_string_lossy().as_ref().to_string()),
            "node argv: {recorded}"
        );

        uninstall_agent_with_npm("claude", &prefix, Some(&npm)).expect("uninstall succeeds");
        assert!(!prefix.join("bin").join("claude").exists());
    }

    /// A node shim with no runtime must be reported, not spawned into silence.
    #[test]
    fn node_shim_without_runtime_is_reported() {
        let dir = scratch_dir("noruntime");
        let script = dir.join("claude");
        write_executable(&script, "#!/usr/bin/env node\n");
        let log = InstallLog { file: None };
        let err = command_for(&script, None, &log).expect_err("no runtime");
        assert!(matches!(err, AgentError::Runtime(_)), "{err:?}");
    }
}
