//! Bounded, explicitly requested argv jobs. This is not an interactive PTY or a sandbox.
use agker_protocol::workspace::CommandSnapshot;
use std::{
    collections::HashMap,
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{io::AsyncReadExt, process::Command, sync::oneshot};

const OUTPUT_LIMIT: usize = 256 * 1024;
const JOB_LIMIT: usize = 64;
type Jobs = Arc<Mutex<HashMap<String, Job>>>;
struct Job {
    snapshot: CommandSnapshot,
    cancel: Option<oneshot::Sender<()>>,
    out: Vec<u8>,
    err: Vec<u8>,
}
#[derive(Clone, Default)]
pub struct CommandManager {
    jobs: Jobs,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

impl CommandManager {
    pub fn start(
        &self,
        project_id: String,
        cwd: PathBuf,
        program: String,
        args: Vec<String>,
        timeout_secs: u64,
    ) -> Result<CommandSnapshot, String> {
        if program.is_empty()
            || program.len() > 4096
            || args.len() > 256
            || args.iter().any(|a| a.len() > 32_768)
        {
            return Err("invalid program or arguments".into());
        }
        let mut jobs = self.jobs.lock().map_err(|_| "command state poisoned")?;
        if jobs.len() >= JOB_LIMIT {
            let oldest = jobs
                .iter()
                .filter(|(_, j)| j.snapshot.state != "running")
                .min_by_key(|(_, j)| j.snapshot.started_at)
                .map(|(id, _)| id.clone());
            if let Some(id) = oldest {
                jobs.remove(&id);
            } else {
                return Err("too many running commands".into());
            }
        }
        let mut command = Command::new(&program);
        command
            .args(&args)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        // Children inherit no app/provider credentials; this is still the same OS user, not a sandbox.
        command.env_clear();
        for key in ["PATH", "HOME", "LANG", "LC_ALL", "TERM", "TMPDIR"] {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }
        #[cfg(unix)]
        command.process_group(0);
        let mut child = command
            .spawn()
            .map_err(|e| format!("cannot start command: {e}"))?;
        let pid = child.id();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let id = uuid::Uuid::new_v4().to_string();
        let snapshot = CommandSnapshot {
            id: id.clone(),
            project_id,
            program,
            args,
            state: "running".into(),
            exit_code: None,
            stdout: String::new(),
            stderr: String::new(),
            truncated: false,
            started_at: now(),
            finished_at: None,
        };
        let (cancel_tx, cancel_rx) = oneshot::channel();
        jobs.insert(
            id.clone(),
            Job {
                snapshot: snapshot.clone(),
                cancel: Some(cancel_tx),
                out: Vec::new(),
                err: Vec::new(),
            },
        );
        drop(jobs);
        let jobs = self.jobs.clone();
        tokio::spawn(async move {
            let out = stdout.map(|s| tokio::spawn(read_output(s, jobs.clone(), id.clone(), false)));
            let err = stderr.map(|s| tokio::spawn(read_output(s, jobs.clone(), id.clone(), true)));
            let (state, code) = tokio::select! {
                result = child.wait() => match result { Ok(status) => (if status.success() { "completed" } else { "failed" }, status.code()), Err(_) => ("failed", None) },
                _ = cancel_rx => { kill_group(pid); let _ = child.kill().await; let _ = child.wait().await; ("cancelled", None) },
                _ = tokio::time::sleep(Duration::from_secs(timeout_secs.clamp(1, 600))) => { kill_group(pid); let _ = child.kill().await; let _ = child.wait().await; ("timed_out", None) },
            };
            // A background descendant must not retain pipes or outlive its tracked job.
            kill_group(pid);
            for handle in [out, err].into_iter().flatten() {
                let abort = handle.abort_handle();
                if tokio::time::timeout(Duration::from_secs(2), handle)
                    .await
                    .is_err()
                {
                    abort.abort();
                }
            }
            if let Ok(mut jobs) = jobs.lock()
                && let Some(job) = jobs.get_mut(&id)
            {
                job.snapshot.state = state.into();
                job.snapshot.exit_code = code;
                job.snapshot.finished_at = Some(now());
                job.cancel = None;
            }
        });
        Ok(snapshot)
    }

    pub fn list(&self) -> Result<Vec<CommandSnapshot>, String> {
        let jobs = self.jobs.lock().map_err(|_| "command state poisoned")?;
        let mut list: Vec<_> = jobs.values().map(snapshot).collect();
        list.sort_by_key(|s| s.started_at);
        Ok(list)
    }

    pub fn get(&self, id: &str) -> Result<CommandSnapshot, String> {
        self.jobs
            .lock()
            .map_err(|_| "command state poisoned")?
            .get(id)
            .map(snapshot)
            .ok_or_else(|| "command not found (history is in-memory and bounded)".into())
    }

    pub fn cancel(&self, id: &str) -> Result<(), String> {
        let mut jobs = self.jobs.lock().map_err(|_| "command state poisoned")?;
        let job = jobs.get_mut(id).ok_or("command not found")?;
        if let Some(tx) = job.cancel.take() {
            let _ = tx.send(());
        }
        Ok(())
    }
}

fn snapshot(job: &Job) -> CommandSnapshot {
    let mut value = job.snapshot.clone();
    value.stdout = String::from_utf8_lossy(&job.out).into_owned();
    value.stderr = String::from_utf8_lossy(&job.err).into_owned();
    value
}

async fn read_output(
    mut reader: impl tokio::io::AsyncRead + Unpin,
    jobs: Jobs,
    id: String,
    stderr: bool,
) {
    let mut buffer = [0u8; 8192];
    while let Ok(n) = reader.read(&mut buffer).await {
        if n == 0 {
            break;
        }
        if let Ok(mut jobs) = jobs.lock()
            && let Some(job) = jobs.get_mut(&id)
        {
            let bytes = if stderr { &mut job.err } else { &mut job.out };
            let keep = n.min(OUTPUT_LIMIT.saturating_sub(bytes.len()));
            bytes.extend_from_slice(&buffer[..keep]);
            job.snapshot.truncated |= keep < n;
        }
    }
}

pub(crate) fn kill_group(pid: Option<u32>) {
    #[cfg(unix)]
    if let Some(pid) = pid {
        unsafe {
            libc::kill(-(pid as i32), libc::SIGKILL);
        }
    }
    #[cfg(not(unix))]
    let _ = pid;
}

#[cfg(test)]
mod tests {
    use super::*;
    async fn finished(manager: &CommandManager, id: &str) -> CommandSnapshot {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let result = manager.get(id).unwrap();
                if result.state != "running" {
                    break result;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap()
    }
    #[tokio::test]
    async fn argv_output_and_nonzero_status() {
        let manager = CommandManager::default();
        let cwd = std::env::temp_dir();
        let job = manager
            .start(
                "p".into(),
                cwd,
                "sh".into(),
                vec![
                    "-c".into(),
                    "printf '%s' \"$1\"; printf error >&2; exit 7".into(),
                    "--".into(),
                    "hello; not executed".into(),
                ],
                3,
            )
            .unwrap();
        let result = finished(&manager, &job.id).await;
        assert_eq!(result.stdout, "hello; not executed");
        assert_eq!(result.stderr, "error");
        assert_eq!(result.exit_code, Some(7));
        assert_eq!(result.state, "failed");
    }
    #[tokio::test]
    async fn cancel_and_timeout() {
        let manager = CommandManager::default();
        let a = manager
            .start(
                "p".into(),
                std::env::temp_dir(),
                "sleep".into(),
                vec!["30".into()],
                3,
            )
            .unwrap();
        manager.cancel(&a.id).unwrap();
        assert_eq!(finished(&manager, &a.id).await.state, "cancelled");
        let b = manager
            .start(
                "p".into(),
                std::env::temp_dir(),
                "sleep".into(),
                vec!["30".into()],
                1,
            )
            .unwrap();
        assert_eq!(finished(&manager, &b.id).await.state, "timed_out");
    }
    #[tokio::test]
    async fn output_is_bounded() {
        let manager = CommandManager::default();
        let job = manager
            .start(
                "p".into(),
                std::env::temp_dir(),
                "head".into(),
                vec!["-c".into(), "400000".into(), "/dev/zero".into()],
                3,
            )
            .unwrap();
        let result = finished(&manager, &job.id).await;
        assert_eq!(result.stdout.len(), OUTPUT_LIMIT);
        assert!(result.truncated);
        assert_eq!(result.state, "completed");
    }
}
