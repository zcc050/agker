//! Private Node runtime bootstrap.
//!
//! Why this exists: the fpk must stay small, and the appcenter file check
//! rejects a package that carries a Node tree. Node is therefore downloaded on
//! first agent install into `$AGKER_HOME/node`, verified against the mirror's
//! SHASUMS256.txt, and reused by every later install and agent turn.

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

/// Preferred Node build; the mirror can lag a release behind.
pub const NODE_VERSION: &str = "v22.22.0";
/// Fallback when [`NODE_VERSION`] is not on the mirror yet.
pub const NODE_FALLBACK_VERSION: &str = "v22.21.0";
/// Binary mirror; the registry endpoint redirects to its CDN.
pub const NODE_MIRROR: &str = "https://registry.npmmirror.com/-/binary/node";

const DOWNLOAD_NAME: &str = "node-download.tar.gz";
const TMP_NAME: &str = "node.tmp";
const NODE_DIR: &str = "node";

/// Two agents installed at the same time must not write the same archive and
/// staging directory. The lock is runtime-agnostic, so it also covers callers
/// that arrive through `ensure_node_blocking`.
static BOOTSTRAP_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Where the private runtime lives. `lib_dir` is what the dynamic loader needs
/// for `libatomic.so.1`, which the bundled Node links against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeRuntime {
    pub node: PathBuf,
    pub npm: PathBuf,
    pub bin_dir: PathBuf,
    pub lib_dir: PathBuf,
}

impl NodeRuntime {
    fn is_ready(&self) -> bool {
        self.node.is_file() && self.npm.is_file()
    }
}

/// Resolves a usable Node/npm pair, downloading one into `home` when needed.
///
/// The progress callback receives stable stage tags (`node:downloading`, ...)
/// so the UI can render a coarse status without parsing messages.
pub async fn ensure_node(
    home: &Path,
    on_progress: impl FnMut(&str),
) -> Result<NodeRuntime, String> {
    ensure_node_from(NODE_MIRROR, home, on_progress).await
}

/// `mirror` is a parameter so tests can point at a local HTTP server.
pub(crate) async fn ensure_node_from(
    mirror: &str,
    home: &Path,
    mut on_progress: impl FnMut(&str),
) -> Result<NodeRuntime, String> {
    if let Some(runtime) = runtime_from_env() {
        return Ok(runtime);
    }
    let managed = managed_runtime(home);
    if managed.is_ready() {
        return Ok(managed);
    }
    if !downloads_allowed() {
        return Err("Node is not available and downloads are disabled (AGKER_NODE_DOWNLOAD=0); set AGKER_NODE/AGKER_NPM".into());
    }

    let _guard = BOOTSTRAP_LOCK.lock().await;
    // Another task may have finished the download while this one waited.
    let managed = managed_runtime(home);
    if managed.is_ready() {
        return Ok(managed);
    }

    let result = bootstrap(mirror, home, &mut on_progress).await;
    if result.is_err() {
        // Never leave a half-extracted tree behind: the next attempt must start
        // from a clean slate instead of trusting a broken directory.
        let _ = std::fs::remove_file(home.join(DOWNLOAD_NAME));
        let _ = std::fs::remove_dir_all(home.join(TMP_NAME));
        let _ = std::fs::remove_dir_all(home.join(NODE_DIR));
    }
    result
}

/// True when a runtime can be used without downloading (env override or the
/// managed copy). Used by `agents.list` to decide what the UI shows.
pub fn node_ready(home: &Path) -> bool {
    runtime_from_env()
        .map(|runtime| runtime.is_ready())
        .unwrap_or_else(|| managed_runtime(home).is_ready())
}

/// Downloads are opt-out (`AGKER_NODE_DOWNLOAD=0`) for offline deployments.
pub fn downloads_allowed() -> bool {
    std::env::var("AGKER_NODE_DOWNLOAD")
        .map(|value| value != "0")
        .unwrap_or(true)
}

/// Data directory for the app; mirrors the `AGKER_HOME` convention used by the
/// gateway.
pub fn data_home() -> PathBuf {
    std::env::var_os("AGKER_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

/// An npm that already exists (env override or managed runtime), without ever
/// downloading one. Uninstall reuses it so a bootstrapped install can be undone.
pub fn existing_npm(home: &Path) -> Option<PathBuf> {
    runtime_from_env()
        .map(|runtime| runtime.npm)
        .filter(|npm| npm.is_file())
        .or_else(|| {
            let npm = managed_runtime(home).npm;
            npm.is_file().then_some(npm)
        })
}

/// Blocking wrapper for synchronous callers (`install_agent`). The async work
/// runs on its own thread so a caller that is already inside a runtime cannot
/// panic on a nested `block_on`.
pub fn ensure_node_blocking(
    home: &Path,
    on_progress: impl FnMut(&str) + Send,
) -> Result<NodeRuntime, String> {
    std::thread::scope(|scope| {
        let handle = scope.spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|err| format!("cannot start async runtime for Node setup: {err}"))?;
            runtime.block_on(ensure_node(home, on_progress))
        });
        handle
            .join()
            .map_err(|_| "Node setup thread panicked".to_string())?
    })
}

/// The private runtime layout for `home`, whether or not it exists yet.
///
/// Public so callers that only have an npm path (the installer) can derive the
/// matching `node` / `bin` / `lib` instead of guessing a layout.
pub fn managed_runtime(home: &Path) -> NodeRuntime {
    let bin_dir = home.join(NODE_DIR).join("bin");
    NodeRuntime {
        node: bin_dir.join("node"),
        npm: bin_dir.join("npm"),
        lib_dir: home.join(NODE_DIR).join("lib"),
        bin_dir,
    }
}

/// `AGKER_NODE` / `AGKER_NPM` win over everything: a host that already ships
/// Node must not pay for a download.
///
/// The launcher exports these unconditionally, so an override that points at a
/// missing file means "the package does not carry Node" — fall through to the
/// managed runtime instead of failing the install.
fn runtime_from_env() -> Option<NodeRuntime> {
    let node = env_path("AGKER_NODE").filter(|path| path.is_file());
    let npm = env_path("AGKER_NPM").filter(|path| path.is_file());
    let (node, npm) = match (node, npm) {
        (Some(node), Some(npm)) => (node, npm),
        (Some(node), None) => {
            let npm = sibling(&node, "npm")?;
            (node, npm)
        }
        (None, Some(npm)) => {
            let node = sibling(&npm, "node")?;
            (node, npm)
        }
        (None, None) => return None,
    };

    let bin_dir = node
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let lib_dir = bin_dir
        .parent()
        .map(|parent| parent.join("lib"))
        .unwrap_or_else(|| PathBuf::from("lib"));
    Some(NodeRuntime {
        node,
        npm,
        bin_dir,
        lib_dir,
    })
}

fn env_path(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn sibling(file: &Path, name: &str) -> Option<PathBuf> {
    let candidate = file.parent()?.join(name);
    candidate.is_file().then_some(candidate)
}

fn which_node() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(if cfg!(windows) { "node.exe" } else { "node" }))
        .find(|candidate| candidate.is_file())
}

/// The Node to run node-backed children with, resolved without ever
/// downloading: `AGKER_NODE`, then the managed runtime, then `node` on PATH.
///
/// npm on Linux is a symlink to `npm-cli.js` with a `#!/usr/bin/env node`
/// shebang, and every installed agent binary is a shim of the same shape. A
/// private runtime is not on PATH, so anything that execs one of those shims
/// has to put this runtime's `bin` in front of PATH first.
pub fn launch_runtime(home: &Path) -> Option<NodeRuntime> {
    let node = env_path("AGKER_NODE")
        .filter(|path| path.is_file())
        .or_else(|| {
            let managed = managed_runtime(home);
            managed.node.is_file().then_some(managed.node)
        })
        .or_else(which_node)?;
    let bin_dir = node.parent().map(Path::to_path_buf)?;
    let lib_dir = bin_dir
        .parent()
        .map(|parent| parent.join("lib"))
        .unwrap_or_else(|| PathBuf::from("lib"));
    let npm = env_path("AGKER_NPM")
        .filter(|path| path.is_file())
        .unwrap_or_else(|| bin_dir.join(if cfg!(windows) { "npm.cmd" } else { "npm" }));
    Some(NodeRuntime {
        node,
        npm,
        bin_dir,
        lib_dir,
    })
}

async fn bootstrap(
    mirror: &str,
    home: &Path,
    on_progress: &mut impl FnMut(&str),
) -> Result<NodeRuntime, String> {
    std::fs::create_dir_all(home)
        .map_err(|err| format!("cannot create {}: {err}", home.display()))?;
    let client = http_client()?;

    on_progress("node:checking");
    let version = pick_version(&client, mirror).await?;
    let archive = archive_name(&version);
    let archive_path = home.join(DOWNLOAD_NAME);

    on_progress("node:downloading");
    download(
        &client,
        &format!("{mirror}/{version}/{archive}"),
        &archive_path,
    )
    .await?;

    on_progress("node:verifying");
    verify_checksum(&client, mirror, &version, &archive, &archive_path).await?;

    on_progress("node:extracting");
    let tmp = home.join(TMP_NAME);
    let extracted = extract(&archive_path, &tmp, &version)?;
    let target = home.join(NODE_DIR);
    if target.exists() {
        std::fs::remove_dir_all(&target)
            .map_err(|err| format!("cannot replace {}: {err}", target.display()))?;
    }
    std::fs::rename(&extracted, &target)
        .map_err(|err| format!("cannot move Node into {}: {err}", target.display()))?;
    let _ = std::fs::remove_dir_all(&tmp);
    let _ = std::fs::remove_file(&archive_path);

    on_progress("node:libatomic");
    ensure_libatomic(&target)?;

    on_progress("node:ready");
    Ok(managed_runtime(home))
}

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(900))
        .user_agent(concat!("agker/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|err| format!("cannot create HTTP client: {err}"))
}

fn archive_name(version: &str) -> String {
    format!("node-{version}-linux-x64.tar.gz")
}

/// HEAD before GET: it distinguishes "mirror has not mirrored this release yet"
/// from a real network failure without spending a 56 MB download.
async fn pick_version(client: &reqwest::Client, mirror: &str) -> Result<String, String> {
    for version in [NODE_VERSION, NODE_FALLBACK_VERSION] {
        let url = format!("{mirror}/{version}/{}", archive_name(version));
        let response = client
            .head(&url)
            .send()
            .await
            .map_err(|err| format!("cannot reach {url}: {err}"))?;
        let status = response.status();
        if status.is_success() {
            return Ok(version.to_string());
        }
        if status.as_u16() != 404 {
            return Err(format!("mirror returned HTTP {status} for {url}"));
        }
    }
    Err(format!(
        "neither {NODE_VERSION} nor {NODE_FALLBACK_VERSION} is available on {mirror}"
    ))
}

async fn download(client: &reqwest::Client, url: &str, path: &Path) -> Result<(), String> {
    let mut response = client
        .get(url)
        .send()
        .await
        .map_err(|err| format!("cannot download {url}: {err}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "download failed: {url} returned HTTP {}",
            response.status()
        ));
    }
    let mut file = tokio::fs::File::create(path)
        .await
        .map_err(|err| format!("cannot create {}: {err}", path.display()))?;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|err| format!("download interrupted for {url}: {err}"))?
    {
        file.write_all(&chunk)
            .await
            .map_err(|err| format!("cannot write {}: {err}", path.display()))?;
    }
    file.flush()
        .await
        .map_err(|err| format!("cannot flush {}: {err}", path.display()))?;
    Ok(())
}

async fn verify_checksum(
    client: &reqwest::Client,
    mirror: &str,
    version: &str,
    archive: &str,
    archive_path: &Path,
) -> Result<(), String> {
    let url = format!("{mirror}/{version}/SHASUMS256.txt");
    let response = client
        .get(&url)
        .send()
        .await
        .map_err(|err| format!("cannot fetch checksums from {url}: {err}"))?;
    if !response.status().is_success() {
        return Err(format!(
            "checksum download failed: {url} returned HTTP {}",
            response.status()
        ));
    }
    let body = response
        .text()
        .await
        .map_err(|err| format!("cannot read checksums from {url}: {err}"))?;
    let expected = body
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let hash = parts.next()?;
            let name = parts.next()?;
            (name.ends_with(archive) && hash.len() == 64).then(|| hash.to_ascii_lowercase())
        })
        .next()
        .ok_or_else(|| format!("checksum file {url} has no entry for {archive}"))?;

    let actual = sha256_file(archive_path)?;
    if actual != expected {
        return Err(format!(
            "checksum mismatch for {archive}: expected {expected}, got {actual}"
        ));
    }
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path)
        .map_err(|err| format!("cannot open {}: {err}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        let read = file
            .read(&mut buffer)
            .map_err(|err| format!("cannot read {}: {err}", path.display()))?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

fn extract(archive: &Path, tmp: &Path, version: &str) -> Result<PathBuf, String> {
    if tmp.exists() {
        std::fs::remove_dir_all(tmp)
            .map_err(|err| format!("cannot clear {}: {err}", tmp.display()))?;
    }
    std::fs::create_dir_all(tmp)
        .map_err(|err| format!("cannot create {}: {err}", tmp.display()))?;
    let status = std::process::Command::new("tar")
        .arg("-xzf")
        .arg(archive)
        .arg("-C")
        .arg(tmp)
        .status()
        .map_err(|err| format!("cannot run tar: {err}"))?;
    if !status.success() {
        return Err(format!(
            "tar failed to extract {} (exit {:?})",
            archive.display(),
            status.code()
        ));
    }
    let extracted = tmp.join(format!("node-{version}-linux-x64"));
    if !extracted.is_dir() {
        return Err(format!("archive did not contain node-{version}-linux-x64"));
    }
    Ok(extracted)
}

/// The bundled Node links against `libatomic.so.1`, which a minimal fnOS image
/// does not ship. Copy it next to the runtime so `LD_LIBRARY_PATH` finds it.
fn ensure_libatomic(node_dir: &Path) -> Result<(), String> {
    let lib_dir = node_dir.join("lib");
    let target = lib_dir.join("libatomic.so.1");
    if target.is_file() {
        return Ok(());
    }
    std::fs::create_dir_all(&lib_dir)
        .map_err(|err| format!("cannot create {}: {err}", lib_dir.display()))?;

    // Only an existing file counts: the launcher may export the variable while
    // the package does not actually ship the library.
    if let Some(source) = env_path("AGKER_LIBATOMIC").filter(|path| path.is_file()) {
        return copy_library(&source, &target);
    }
    if let Some(source) = find_libatomic() {
        return copy_library(&source, &target);
    }
    Err("libatomic.so.1 is missing: install the libatomic1 package or set AGKER_LIBATOMIC to a copy of the library".into())
}

fn copy_library(source: &Path, target: &Path) -> Result<(), String> {
    std::fs::copy(source, target).map(|_| ()).map_err(|err| {
        format!(
            "cannot copy {} to {}: {err}",
            source.display(),
            target.display()
        )
    })
}

fn find_libatomic() -> Option<PathBuf> {
    let output = std::process::Command::new("ldconfig")
        .arg("-p")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_ldconfig(&text)
        .into_iter()
        .find(|path| path.is_file())
}

/// Returns candidates with the x86-64 build first: ldconfig lists every ABI, and
/// copying the x32 or i386 variant would satisfy the filename check but still
/// fail at load time.
fn parse_ldconfig(text: &str) -> Vec<PathBuf> {
    let mut preferred = Vec::new();
    let mut others = Vec::new();
    for line in text.lines() {
        let Some((_, path)) = line.split_once("=>") else {
            continue;
        };
        let path = path.trim();
        if !path.ends_with("/libatomic.so.1") {
            continue;
        }
        if line.contains("x86-64") {
            preferred.push(PathBuf::from(path));
        } else {
            others.push(PathBuf::from(path));
        }
    }
    preferred.extend(others);
    preferred
}

/// Joins `dir` in front of an existing search path, keeping the caller's order.
pub fn prepend_search_path(dir: &Path, existing: Option<OsString>) -> String {
    let mut parts = vec![dir.to_string_lossy().into_owned()];
    if let Some(existing) = existing {
        parts.extend(
            std::env::split_paths(&existing).map(|part| part.to_string_lossy().into_owned()),
        );
    }
    let separator = if cfg!(windows) { ";" } else { ":" };
    parts.join(separator)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    static COUNTER: AtomicU64 = AtomicU64::new(0);
    /// Environment variables are process-global, so every test that reads or
    /// writes them must hold this lock.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    const ENV_KEYS: &[&str] = &[
        "AGKER_NODE",
        "AGKER_NPM",
        "AGKER_LIBATOMIC",
        "AGKER_NODE_DOWNLOAD",
    ];

    struct EnvScope {
        _lock: std::sync::MutexGuard<'static, ()>,
        saved: Vec<(&'static str, Option<OsString>)>,
    }

    impl EnvScope {
        fn new() -> Self {
            let lock = ENV_LOCK
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let saved = ENV_KEYS
                .iter()
                .map(|key| (*key, std::env::var_os(key)))
                .collect();
            for key in ENV_KEYS {
                // SAFETY: the lock serialises every test that touches the environment.
                unsafe { std::env::remove_var(key) };
            }
            Self { _lock: lock, saved }
        }

        fn set(&self, key: &'static str, value: impl AsRef<std::ffi::OsStr>) {
            // SAFETY: see `new`.
            unsafe { std::env::set_var(key, value) };
        }
    }

    impl Drop for EnvScope {
        fn drop(&mut self) {
            for (key, value) in self.saved.drain(..) {
                // SAFETY: see `new`.
                unsafe {
                    match value {
                        Some(value) => std::env::set_var(key, value),
                        None => std::env::remove_var(key),
                    }
                }
            }
        }
    }

    fn scratch_dir(name: &str) -> PathBuf {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let dir = std::env::temp_dir().join(format!(
            "agker-runtime-{name}-{}-{stamp}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        dir
    }

    fn write_executable(path: &Path, body: &str) {
        use std::io::Write;
        let mut file = std::fs::File::create(path).expect("create file");
        file.write_all(body.as_bytes()).expect("write file");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        }
    }

    /// Minimal stand-in for the real archive: same top-level directory and the
    /// two binaries `ensure_node` checks for.
    fn build_archive(dir: &Path, version: &str) -> PathBuf {
        let root = dir.join("build");
        let name = format!("node-{version}-linux-x64");
        let bin = root.join(&name).join("bin");
        std::fs::create_dir_all(&bin).expect("create bin dir");
        write_executable(&bin.join("node"), "#!/bin/sh\necho v22.22.0\n");
        write_executable(&bin.join("npm"), "#!/bin/sh\necho 10.9.4\n");
        std::fs::create_dir_all(root.join(&name).join("lib/node_modules/npm"))
            .expect("create npm dir");

        let archive = dir.join(format!("{name}.tar.gz"));
        let status = std::process::Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(&root)
            .arg(&name)
            .status()
            .expect("run tar");
        assert!(status.success(), "tar should create the fixture archive");
        archive
    }

    struct MockServer {
        base: String,
        handle: tokio::task::JoinHandle<()>,
    }

    impl Drop for MockServer {
        fn drop(&mut self) {
            self.handle.abort();
        }
    }

    #[derive(Clone)]
    struct MockState {
        archive: Arc<Vec<u8>>,
        sums: Arc<String>,
    }

    async fn mock_file(
        axum::extract::State(state): axum::extract::State<MockState>,
        axum::extract::Path((_version, file)): axum::extract::Path<(String, String)>,
    ) -> axum::response::Response {
        use axum::response::IntoResponse;
        if file.ends_with(".tar.gz") {
            (
                [(axum::http::header::CONTENT_TYPE, "application/gzip")],
                (*state.archive).clone(),
            )
                .into_response()
        } else {
            (
                [(axum::http::header::CONTENT_TYPE, "text/plain")],
                (*state.sums).clone(),
            )
                .into_response()
        }
    }

    async fn start_mock(archive: Vec<u8>, sums: String) -> MockServer {
        use axum::routing::get;
        let state = MockState {
            archive: Arc::new(archive),
            sums: Arc::new(sums),
        };
        let app = axum::Router::new()
            .route("/node/{version}/{file}", get(mock_file))
            .with_state(state);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind mock");
        let addr = listener.local_addr().expect("mock addr");
        let handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        MockServer {
            base: format!("http://{addr}/node"),
            handle,
        }
    }

    #[tokio::test]
    async fn downloads_verifies_and_extracts() {
        let env = EnvScope::new();
        let dir = scratch_dir("ok");
        let archive = build_archive(&dir, NODE_VERSION);
        let hash = sha256_file(&archive).expect("hash fixture");
        let sums = format!("{hash}  {}\n", archive_name(NODE_VERSION));
        let server = start_mock(std::fs::read(&archive).expect("read fixture"), sums).await;

        let libatomic = dir.join("libatomic.so.1");
        std::fs::write(&libatomic, b"fake libatomic").expect("write libatomic");
        env.set("AGKER_LIBATOMIC", &libatomic);

        let home = dir.join("home");
        let stages = Arc::new(Mutex::new(Vec::<String>::new()));
        let collector = Arc::clone(&stages);
        let runtime = ensure_node_from(&server.base, &home, move |stage| {
            collector
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(stage.to_string());
        })
        .await
        .expect("bootstrap succeeds");

        assert_eq!(runtime.node, home.join("node/bin/node"));
        assert_eq!(runtime.npm, home.join("node/bin/npm"));
        assert_eq!(runtime.bin_dir, home.join("node/bin"));
        assert_eq!(runtime.lib_dir, home.join("node/lib"));
        assert!(runtime.node.is_file());
        assert!(runtime.npm.is_file());
        assert!(
            home.join("node/lib/libatomic.so.1").is_file(),
            "libatomic is copied next to Node"
        );
        assert!(!home.join("node.tmp").exists(), "staging dir is removed");
        assert!(
            !home.join("node-download.tar.gz").exists(),
            "archive is removed"
        );

        let seen = stages
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone();
        for stage in [
            "node:checking",
            "node:downloading",
            "node:verifying",
            "node:extracting",
            "node:libatomic",
            "node:ready",
        ] {
            assert!(
                seen.iter().any(|value| value == stage),
                "missing stage {stage}: {seen:?}"
            );
        }
    }

    #[tokio::test]
    async fn checksum_mismatch_fails_and_leaves_no_node() {
        let _env = EnvScope::new();
        let dir = scratch_dir("badsum");
        let archive = build_archive(&dir, NODE_VERSION);
        let sums = format!("{}  {}\n", "0".repeat(64), archive_name(NODE_VERSION));
        let server = start_mock(std::fs::read(&archive).expect("read fixture"), sums).await;

        let home = dir.join("home");
        let error = ensure_node_from(&server.base, &home, |_| {})
            .await
            .expect_err("mismatch must fail");
        assert!(
            error.contains("checksum mismatch"),
            "unexpected error: {error}"
        );
        assert!(
            !home.join("node").exists(),
            "no runtime may survive a failed check"
        );
        assert!(!home.join("node.tmp").exists());
        assert!(!home.join("node-download.tar.gz").exists());
    }

    #[tokio::test]
    async fn env_override_skips_download() {
        let env = EnvScope::new();
        let dir = scratch_dir("override");
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).expect("create bin");
        let node = bin.join("node");
        let npm = bin.join("npm");
        write_executable(&node, "#!/bin/sh\necho v22.22.0\n");
        write_executable(&npm, "#!/bin/sh\necho 10.9.4\n");
        env.set("AGKER_NODE", &node);
        env.set("AGKER_NPM", &npm);

        let home = dir.join("home");
        // Port 9 is unreachable: reaching it would fail, so success proves the
        // env branch short-circuits before any network access.
        let runtime = ensure_node_from("http://127.0.0.1:9", &home, |_| {})
            .await
            .expect("override is used");
        assert_eq!(runtime.node, node);
        assert_eq!(runtime.npm, npm);
        assert_eq!(runtime.bin_dir, bin);
        assert_eq!(runtime.lib_dir, dir.join("lib"));
        assert!(
            !home.join("node").exists(),
            "override must not trigger a download"
        );
        assert!(node_ready(&home));
    }

    #[tokio::test]
    async fn unusable_override_falls_through_to_download() {
        let env = EnvScope::new();
        let dir = scratch_dir("stale-override");
        let home = dir.join("home");

        // The launcher exports AGKER_NODE even when the package has no Node.
        env.set("AGKER_NODE", dir.join("missing-node"));
        let error = ensure_node_from("http://127.0.0.1:9", &home, |_| {})
            .await
            .expect_err("mirror is unreachable");
        assert!(error.contains("127.0.0.1:9"), "unexpected error: {error}");
        assert!(!node_ready(&home));

        // A node without an npm sibling is equally unusable.
        let lone_node = dir.join("bin/node");
        std::fs::create_dir_all(lone_node.parent().expect("parent")).expect("create bin");
        write_executable(&lone_node, "#!/bin/sh\necho v22.22.0\n");
        env.set("AGKER_NODE", &lone_node);
        let error = ensure_node_from("http://127.0.0.1:9", &home, |_| {})
            .await
            .expect_err("no npm sibling");
        assert!(error.contains("127.0.0.1:9"), "unexpected error: {error}");
    }

    #[tokio::test]
    async fn downloads_can_be_disabled() {
        let env = EnvScope::new();
        env.set("AGKER_NODE_DOWNLOAD", "0");
        let dir = scratch_dir("no-download");
        let error = ensure_node_from("http://127.0.0.1:9", &dir, |_| {})
            .await
            .expect_err("must refuse to download");
        assert!(
            error.contains("AGKER_NODE_DOWNLOAD"),
            "unexpected error: {error}"
        );
        assert!(!downloads_allowed());
        assert!(!node_ready(&dir));
    }

    #[test]
    fn prepends_to_search_path() {
        let separator = if cfg!(windows) { ";" } else { ":" };
        let value = prepend_search_path(
            Path::new("/opt/node/bin"),
            Some(OsString::from("/usr/bin:/bin")),
        );
        assert_eq!(
            value,
            format!("/opt/node/bin{separator}/usr/bin{separator}/bin")
        );
        assert_eq!(
            prepend_search_path(Path::new("/opt/node/bin"), None),
            "/opt/node/bin"
        );
    }

    #[test]
    fn ldconfig_prefers_the_x86_64_library() {
        let text = "\tlibatomic.so.1 (libc6,x32) => /libx32/libatomic.so.1\n\
                    \tlibatomic.so.1 (libc6,x86-64) => /lib/x86_64-linux-gnu/libatomic.so.1\n\
                    \tlibatomic.so.1 (libc6) => /lib32/libatomic.so.1\n";
        let candidates = parse_ldconfig(text);
        assert_eq!(
            candidates.first().map(PathBuf::as_path),
            Some(Path::new("/lib/x86_64-linux-gnu/libatomic.so.1"))
        );
        assert_eq!(candidates.len(), 3);
        assert!(parse_ldconfig("").is_empty());
        assert!(
            parse_ldconfig("\tlibc.so.6 (libc6,x86-64) => /lib/x86_64-linux-gnu/libc.so.6\n")
                .is_empty()
        );
    }
}
