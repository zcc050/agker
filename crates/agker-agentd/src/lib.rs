//! In-process agent pipes and an optional bounded Supervisor; not a daemon or PTY host.
pub mod commands;
pub mod supervisor;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
pub use supervisor::{Supervisor, SupervisorConfig, SupervisorError, TaskSnapshot, TaskState};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};

#[derive(Debug, Clone)]
pub struct SpawnSpec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<String>,
    pub env: Vec<(String, String)>,
    /// Written to the child's stdin before it is closed. `None` leaves stdin
    /// empty but still open, which is what an interactive CLI expects.
    pub stdin: Option<String>,
}

#[derive(Debug)]
pub struct Running {
    pub child: Child,
}

/// Starts an agent with stdout/stderr piped; lines are forwarded to `on_line`.
pub fn spawn(
    spec: SpawnSpec,
    on_line: impl FnMut(&'static str, String) + Send + 'static,
) -> std::io::Result<Running> {
    let cb = Arc::new(Mutex::new(on_line));
    let mut child = spawn_piped(&spec, false)?;
    if let Some(out) = child.stdout.take() {
        let cb = Arc::clone(&cb);
        tokio::spawn(async move {
            let mut lines = BufReader::new(out).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                (cb.lock().unwrap())("stdout", line);
            }
        });
    }
    if let Some(err) = child.stderr.take() {
        let cb = Arc::clone(&cb);
        tokio::spawn(async move {
            let mut lines = BufReader::new(err).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                (cb.lock().unwrap())("stderr", line);
            }
        });
    }
    Ok(Running { child })
}

/// Common pipe transport for the legacy streaming API and bounded Supervisor.
fn spawn_piped(spec: &SpawnSpec, managed_group: bool) -> std::io::Result<Child> {
    let mut cmd = Command::new(&spec.program);
    cmd.args(&spec.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(cwd) = &spec.cwd {
        cmd.current_dir(cwd);
    }
    for (k, v) in &spec.env {
        cmd.env(k, v);
    }
    // Keep the legacy caller's group semantics unchanged; only the Supervisor
    // takes responsibility for an independently killable group.
    #[cfg(unix)]
    if managed_group {
        cmd.process_group(0);
    }
    #[cfg(not(unix))]
    let _ = managed_group;
    let mut child = cmd.spawn()?;
    if let Some(input) = spec.stdin.clone() {
        let mut stdin = child.stdin.take();
        tokio::spawn(async move {
            if let Some(stdin) = stdin.as_mut() {
                use tokio::io::AsyncWriteExt;
                let _ = stdin.write_all(input.as_bytes()).await;
                let _ = stdin.shutdown().await;
            }
        });
    }
    Ok(child)
}

/// Runs `<program> --version` and returns the first non-empty line, or None when it cannot start.
pub async fn probe_version(program: &str) -> Option<String> {
    let out = Command::new(program)
        .arg("--version")
        .kill_on_drop(true)
        .output()
        .await
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text.lines().next().unwrap_or_default().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn capture_lines_and_exit() {
        let lines = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let sink = lines.clone();
        let mut run = spawn(
            SpawnSpec {
                program: "sh".into(),
                args: vec!["-c".into(), "echo one; echo two".into()],
                cwd: None,
                env: vec![],
                stdin: None,
            },
            move |_stream, line| sink.lock().unwrap().push(line),
        )
        .unwrap();
        let status = run.child.wait().await.unwrap();
        assert!(status.success());
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        let got = lines.lock().unwrap().clone();
        assert!(got.contains(&"one".to_string()) && got.contains(&"two".to_string()));
    }

    #[tokio::test]
    async fn probe_missing_program_is_none() {
        assert!(
            probe_version("definitely-not-a-real-cli-xyz")
                .await
                .is_none()
        );
    }
}
