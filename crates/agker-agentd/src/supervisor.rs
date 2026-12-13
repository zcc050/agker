//! In-process, bounded pipe-job supervision, not a persistent daemon or PTY.
//!
//! Completed records survive until the next admission needs their history slot.
//! Dropping the last supervisor requests termination of all owned process groups;
//! callers should use `shutdown().await` before stopping the Tokio runtime.
use crate::{SpawnSpec, spawn_piped};
use std::{
    collections::{BTreeMap, VecDeque},
    fmt, io,
    sync::{Arc, Mutex, Weak},
    time::{Duration, SystemTime},
};
use tokio::{io::AsyncReadExt, sync::oneshot};

/// Upper bounds for active children, retained records and bytes per output stream.
#[derive(Debug, Clone, Copy)]
pub struct SupervisorConfig {
    pub max_running: usize,
    pub max_history: usize,
    pub output_bytes: usize,
}
impl Default for SupervisorConfig {
    fn default() -> Self {
        Self {
            max_running: 16,
            max_history: 128,
            output_bytes: 64 * 1024,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskState {
    Running,
    Exited,
    Failed,
    Killed,
}

/// Snapshot contains argv, but never the supplied environment or stdin.
/// Argv and child output may still contain secrets; do not log them indiscriminately.
#[derive(Debug, Clone)]
pub struct TaskSnapshot {
    pub id: String,
    pub program: String,
    pub args: Vec<String>,
    pub pid: Option<u32>,
    pub started_at: SystemTime,
    pub finished_at: Option<SystemTime>,
    pub state: TaskState,
    pub exit_code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub stdout_dropped: u64,
    pub stderr_dropped: u64,
    pub error: Option<String>,
}

#[derive(Debug)]
pub enum SupervisorError {
    InvalidSpec,
    InvalidConfig,
    AtCapacity,
    NotFound,
    Poisoned,
    NoRuntime,
    Io(io::Error),
}
impl fmt::Display for SupervisorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSpec => f.write_str("invalid or oversized process specification"),
            Self::InvalidConfig => f.write_str("limits must be nonzero and history >= running"),
            Self::AtCapacity => f.write_str("supervisor at capacity; retry after a task finishes"),
            Self::NotFound => f.write_str("task not found (history is bounded and in-memory)"),
            Self::Poisoned => f.write_str("supervisor lock poisoned"),
            Self::NoRuntime => f.write_str("spawn requires an active Tokio runtime"),
            Self::Io(e) => write!(f, "process I/O: {e}"),
        }
    }
}
impl std::error::Error for SupervisorError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

#[derive(Default)]
struct Tail {
    bytes: VecDeque<u8>,
    dropped: u64,
}
impl Tail {
    fn push(&mut self, input: &[u8], limit: usize) {
        let discard = (self.bytes.len() + input.len()).saturating_sub(limit);
        self.dropped = self.dropped.saturating_add(discard as u64);
        self.bytes.drain(..discard.min(self.bytes.len()));
        let skip = input.len().saturating_sub(limit);
        self.bytes.extend(&input[skip..]);
    }
}
struct Task {
    snapshot: TaskSnapshot,
    stdout: Tail,
    stderr: Tail,
    cancel: Option<oneshot::Sender<()>>,
}
impl Task {
    fn snapshot(&self) -> TaskSnapshot {
        let mut value = self.snapshot.clone();
        value.stdout = self.stdout.bytes.iter().copied().collect();
        value.stderr = self.stderr.bytes.iter().copied().collect();
        value.stdout_dropped = self.stdout.dropped;
        value.stderr_dropped = self.stderr.dropped;
        value
    }
}
struct Inner {
    tasks: Mutex<BTreeMap<String, Task>>,
    config: SupervisorConfig,
}
impl Drop for Inner {
    fn drop(&mut self) {
        // Poison does not excuse leaving owned children alive.
        let tasks = self.tasks.get_mut().unwrap_or_else(|e| e.into_inner());
        for task in tasks.values_mut() {
            if let Some(cancel) = task.cancel.take() {
                let _ = cancel.send(());
            }
        }
    }
}

// Captured before spawning the async owner, so even an unpolled future dropped
// during runtime shutdown cleans up the process group, not just its root child.
struct ProcessGroup(Option<u32>);
impl ProcessGroup {
    fn kill(&mut self) {
        super::commands::kill_group(self.0.take());
    }
}
impl Drop for ProcessGroup {
    fn drop(&mut self) {
        self.kill();
    }
}

#[derive(Clone)]
pub struct Supervisor(Arc<Inner>);
impl Supervisor {
    pub fn new(config: SupervisorConfig) -> Result<Self, SupervisorError> {
        if config.max_running == 0
            || config.max_history < config.max_running
            || config.output_bytes == 0
        {
            return Err(SupervisorError::InvalidConfig);
        }
        Ok(Self(Arc::new(Inner {
            tasks: Mutex::new(BTreeMap::new()),
            config,
        })))
    }

    /// Rejects at concurrency capacity (no unbounded waiting queue). Failed execs
    /// produce queryable Failed records; I/O failure details are in `error`.
    pub fn spawn(&self, spec: SpawnSpec) -> Result<TaskSnapshot, SupervisorError> {
        tokio::runtime::Handle::try_current().map_err(|_| SupervisorError::NoRuntime)?;
        if spec.program.is_empty()
            || spec.program.len() > 4096
            || spec.args.len() > 256
            || spec.args.iter().any(|a| a.len() > 32_768)
            || spec.args.iter().map(String::len).sum::<usize>() > 128 * 1024
            || spec.env.len() > 256
            || spec
                .env
                .iter()
                .map(|(k, v)| k.len() + v.len())
                .sum::<usize>()
                > 128 * 1024
            || spec.cwd.as_ref().is_some_and(|s| s.len() > 4096)
            || spec.stdin.as_ref().is_some_and(|s| s.len() > 1024 * 1024)
        {
            return Err(SupervisorError::InvalidSpec);
        }
        let mut tasks = self.0.tasks.lock().map_err(|_| SupervisorError::Poisoned)?;
        if tasks
            .values()
            .filter(|t| t.snapshot.state == TaskState::Running)
            .count()
            >= self.0.config.max_running
        {
            return Err(SupervisorError::AtCapacity);
        }
        if tasks.len() >= self.0.config.max_history {
            let oldest = tasks
                .iter()
                .filter(|(_, t)| t.snapshot.state != TaskState::Running)
                .min_by_key(|(_, t)| t.snapshot.started_at)
                .map(|(id, _)| id.clone());
            if let Some(id) = oldest {
                tasks.remove(&id);
            } else {
                return Err(SupervisorError::AtCapacity);
            }
        }
        let id = uuid::Uuid::new_v4().to_string();
        let mut snapshot = TaskSnapshot {
            id: id.clone(),
            program: spec.program.clone(),
            args: spec.args.clone(),
            pid: None,
            started_at: SystemTime::now(),
            finished_at: None,
            state: TaskState::Running,
            exit_code: None,
            stdout: Vec::new(),
            stderr: Vec::new(),
            stdout_dropped: 0,
            stderr_dropped: 0,
            error: None,
        };
        // Admission, exec and insertion share one lock: concurrent callers cannot
        // overbook the limit, nor can a fast exit race record insertion.
        let child = spawn_piped(&spec, true);
        let (tx, rx) = oneshot::channel();
        match &child {
            Ok(child) => snapshot.pid = child.id(),
            Err(e) => {
                snapshot.state = TaskState::Failed;
                snapshot.finished_at = Some(SystemTime::now());
                snapshot.error = Some(e.to_string());
            }
        }
        tasks.insert(
            id.clone(),
            Task {
                snapshot: snapshot.clone(),
                stdout: Tail::default(),
                stderr: Tail::default(),
                cancel: child.as_ref().ok().map(|_| tx),
            },
        );
        drop(tasks);
        if let Ok(mut child) = child {
            let owner = Arc::downgrade(&self.0);
            let limit = self.0.config.output_bytes;
            let out = child
                .stdout
                .take()
                .map(|r| tokio::spawn(read_output(r, owner.clone(), id.clone(), false, limit)));
            let err = child
                .stderr
                .take()
                .map(|r| tokio::spawn(read_output(r, owner.clone(), id.clone(), true, limit)));
            let mut group = ProcessGroup(child.id());
            tokio::spawn(async move {
                let (state, result) = tokio::select! {
                    biased;
                    result = child.wait() => (None, result),
                    _ = rx => {
                        group.kill();
                        let _ = child.start_kill();
                        (Some(TaskState::Killed), child.wait().await)
                    }
                };
                // Descendants retaining stdout must not outlive their owning job.
                group.kill();
                for handle in [out, err].into_iter().flatten() {
                    let abort = handle.abort_handle();
                    if tokio::time::timeout(Duration::from_secs(2), handle)
                        .await
                        .is_err()
                    {
                        abort.abort();
                    }
                }
                if let Some(owner) = owner.upgrade()
                    && let Ok(mut tasks) = owner.tasks.lock()
                    && let Some(task) = tasks.get_mut(&id)
                {
                    task.snapshot.state = state.unwrap_or_else(|| match &result {
                        Ok(s) if s.success() => TaskState::Exited,
                        _ => TaskState::Failed,
                    });
                    task.snapshot.exit_code = result.as_ref().ok().and_then(|s| s.code());
                    task.snapshot.error = result.err().map(|e| e.to_string());
                    task.snapshot.finished_at = Some(SystemTime::now());
                    task.cancel = None;
                }
            });
        }
        Ok(snapshot)
    }

    pub fn list(&self) -> Result<Vec<TaskSnapshot>, SupervisorError> {
        let tasks = self.0.tasks.lock().map_err(|_| SupervisorError::Poisoned)?;
        let mut values: Vec<_> = tasks.values().map(Task::snapshot).collect();
        values.sort_by_key(|s| s.started_at);
        Ok(values)
    }
    pub fn get(&self, id: &str) -> Result<TaskSnapshot, SupervisorError> {
        self.0
            .tasks
            .lock()
            .map_err(|_| SupervisorError::Poisoned)?
            .get(id)
            .map(Task::snapshot)
            .ok_or(SupervisorError::NotFound)
    }
    /// Requests termination; completion is observable through get/list. Repeated
    /// calls for any retained record are idempotent (unknown IDs remain errors).
    pub fn kill(&self, id: &str) -> Result<(), SupervisorError> {
        let mut tasks = self.0.tasks.lock().map_err(|_| SupervisorError::Poisoned)?;
        let task = tasks.get_mut(id).ok_or(SupervisorError::NotFound)?;
        if let Some(tx) = task.cancel.take() {
            let _ = tx.send(());
        }
        Ok(())
    }
    /// Stop all currently owned children and wait for reaping/output draining.
    /// Callers must stop admitting new jobs before invoking shutdown.
    pub async fn shutdown(&self) -> Result<(), SupervisorError> {
        for task in self.list()? {
            self.kill(&task.id)?;
        }
        while self.list()?.iter().any(|t| t.state == TaskState::Running) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        Ok(())
    }
}

async fn read_output(
    mut reader: impl tokio::io::AsyncRead + Unpin,
    owner: Weak<Inner>,
    id: String,
    stderr: bool,
    limit: usize,
) {
    let mut chunk = [0; 8192];
    loop {
        match reader.read(&mut chunk).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let Some(owner) = owner.upgrade() else { break };
                if let Ok(mut tasks) = owner.tasks.lock()
                    && let Some(task) = tasks.get_mut(&id)
                {
                    let tail = if stderr {
                        &mut task.stderr
                    } else {
                        &mut task.stdout
                    };
                    tail.push(&chunk[..n], limit);
                }
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    fn supervisor() -> Supervisor {
        Supervisor::new(SupervisorConfig {
            max_running: 1,
            max_history: 2,
            output_bytes: 8,
        })
        .unwrap()
    }
    fn spec(script: &str) -> SpawnSpec {
        SpawnSpec {
            program: "sh".into(),
            args: vec!["-c".into(), script.into()],
            cwd: None,
            env: vec![],
            stdin: None,
        }
    }
    async fn finished(s: &Supervisor, id: &str) -> TaskSnapshot {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let task = s.get(id).unwrap();
                if task.state != TaskState::Running {
                    return task;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap()
    }
    #[tokio::test]
    async fn rejects_concurrent_admissions_then_reuses_slot() {
        let s = supervisor();
        let first = s.spawn(spec("sleep 30")).unwrap();
        assert!(matches!(
            s.spawn(spec("true")),
            Err(SupervisorError::AtCapacity)
        ));
        s.kill(&first.id).unwrap();
        finished(&s, &first.id).await;
        let second = s.spawn(spec("true")).unwrap();
        assert_eq!(finished(&s, &second.id).await.state, TaskState::Exited);
    }
    #[tokio::test]
    async fn tails_both_streams_without_needing_newlines() {
        let s = supervisor();
        let task = s
            .spawn(spec("printf 0123456789abcdef; printf fedcba9876543210 >&2"))
            .unwrap();
        let task = finished(&s, &task.id).await;
        assert_eq!(task.stdout, b"89abcdef");
        assert_eq!(task.stderr, b"76543210");
        assert_eq!(task.stdout_dropped, 8);
        assert_eq!(task.stderr_dropped, 8);
    }
    #[tokio::test]
    async fn records_nonzero_exit_code_and_completed_kill_is_idempotent() {
        let s = supervisor();
        let task = s.spawn(spec("exit 7")).unwrap();
        let task = finished(&s, &task.id).await;
        assert_eq!(task.state, TaskState::Failed);
        assert_eq!(task.exit_code, Some(7));
        s.kill(&task.id).unwrap();
        s.kill(&task.id).unwrap();
        assert_eq!(s.get(&task.id).unwrap().exit_code, Some(7));
    }
    #[tokio::test]
    async fn repeated_kill_reaps_process_and_preserves_record() {
        let s = supervisor();
        let task = s.spawn(spec("sleep 30")).unwrap();
        s.kill(&task.id).unwrap();
        s.kill(&task.id).unwrap();
        let task = finished(&s, &task.id).await;
        assert_eq!(task.state, TaskState::Killed);
        assert!(task.finished_at.is_some());
        s.kill(&task.id).unwrap();
        assert_eq!(s.list().unwrap().len(), 1);
    }
    #[tokio::test]
    async fn failed_exec_is_queryable_and_history_evicts_only_terminal_records() {
        let s = supervisor();
        let mut missing = spec("");
        missing.program = "/no/such/agker-test-program".into();
        let first = s.spawn(missing).unwrap();
        assert_eq!(first.state, TaskState::Failed);
        let second = s.spawn(spec("true")).unwrap();
        finished(&s, &second.id).await;
        let third = s.spawn(spec("sleep 30")).unwrap();
        assert!(matches!(s.get(&first.id), Err(SupervisorError::NotFound)));
        assert_eq!(s.list().unwrap().len(), 2);
        s.kill(&third.id).unwrap();
        finished(&s, &third.id).await;
    }
    #[tokio::test]
    async fn stdin_is_closed_after_prompt_and_shutdown_reaps() {
        let s = supervisor();
        let mut input = spec("cat");
        input.stdin = Some("prompt".into());
        let task = s.spawn(input).unwrap();
        assert_eq!(finished(&s, &task.id).await.stdout, b"prompt");
        let task = s.spawn(spec("sleep 30")).unwrap();
        s.shutdown().await.unwrap();
        assert_eq!(s.get(&task.id).unwrap().state, TaskState::Killed);
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn simultaneous_admissions_never_overbook() {
        let s = supervisor();
        let barrier = Arc::new(tokio::sync::Barrier::new(8));
        let mut attempts = Vec::new();
        for _ in 0..8 {
            let s = s.clone();
            let barrier = barrier.clone();
            attempts.push(tokio::spawn(async move {
                barrier.wait().await;
                s.spawn(spec("sleep 30"))
            }));
        }
        let mut admitted = 0;
        for attempt in attempts {
            match attempt.await.unwrap() {
                Ok(_) => admitted += 1,
                Err(SupervisorError::AtCapacity) => {}
                Err(e) => panic!("unexpected admission error: {e}"),
            }
        }
        assert_eq!(admitted, 1);
        s.shutdown().await.unwrap();
    }
    #[tokio::test]
    async fn drains_large_output_and_keeps_only_tail() {
        let s = supervisor();
        let task = s
            .spawn(spec("head -c 1000000 /dev/zero; printf end"))
            .unwrap();
        let task = finished(&s, &task.id).await;
        assert_eq!(task.state, TaskState::Exited);
        assert_eq!(task.stdout, b"\0\0\0\0\0end");
        assert_eq!(task.stdout_dropped, 999995);
    }
    #[cfg(target_os = "linux")]
    fn alive(pid: u32) -> bool {
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|s| s.rsplit_once(") ").map(|(_, rest)| !rest.starts_with('Z')))
            .unwrap_or(false)
    }
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn kills_descendants_but_not_unrelated_processes() {
        let s = supervisor();
        let mut unrelated = tokio::process::Command::new("sleep")
            .arg("30")
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let task = s
            .spawn(spec("sleep 30 & printf '%s\\n' \"$!\"; wait"))
            .unwrap();
        let descendant: u32 = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let out = s.get(&task.id).unwrap().stdout;
                if out.ends_with(b"\n") {
                    break String::from_utf8(out).unwrap().trim().parse().unwrap();
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        s.kill(&task.id).unwrap();
        finished(&s, &task.id).await;
        tokio::time::timeout(Duration::from_secs(3), async {
            while alive(descendant) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert!(unrelated.try_wait().unwrap().is_none());
        unrelated.kill().await.unwrap();
    }
    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn dropping_last_owner_terminates_child() {
        let s = supervisor();
        let pid = s.spawn(spec("sleep 30")).unwrap().pid.unwrap();
        drop(s);
        tokio::time::timeout(Duration::from_secs(3), async {
            while alive(pid) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }
    #[test]
    fn tail_handles_chunks_larger_than_capacity() {
        let mut tail = Tail::default();
        tail.push(b"abc", 4);
        tail.push(b"0123456789", 4);
        assert_eq!(tail.bytes.into_iter().collect::<Vec<_>>(), b"6789");
        assert_eq!(tail.dropped, 9);
    }
    #[test]
    fn invalid_limits_are_rejected() {
        assert!(matches!(
            Supervisor::new(SupervisorConfig {
                max_running: 2,
                max_history: 1,
                output_bytes: 8
            }),
            Err(SupervisorError::InvalidConfig)
        ));
    }
}
