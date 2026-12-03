//! User-triggered updates from GitHub Releases.
//!
//! Nothing here runs on its own: the frontend's Updates page calls
//! [`check`] and, only when the user presses the button, [`apply`].
//!
//! Applying an update:
//! 1. Pick the newest release on the device's channel again (never trust a
//!    URL from the client).
//! 2. Download `ambi-pi-backend-<target>` and its `.minisig`.
//! 3. Verify the minisign signature against the public key compiled into
//!    this binary, and check the signed trusted comment names exactly the
//!    expected version and target (stops an older signed build, or one for
//!    another target, being passed off as the update).
//! 4. Run the new binary with `--version` to make sure it starts here.
//! 5. Keep the current binary as `<exe>.old`, move the new one into place and
//!    restart (re-exec, same PID).
//!
//! Rollback: the new version is "pending" until it has run for a minute
//! ([`mark_healthy`]). If it keeps dying before that, [`on_startup`] puts the
//! old binary back after [`MAX_START_ATTEMPTS`] tries. The Updates page can
//! also swap back to the previous version by hand ([`rollback`]).
//!
//! Channels: on `stable` (the default) only full releases are offered. On
//! `beta` the newest of any release, including prereleases (`v0.2.0-beta.1`
//! tags), is offered. The choice is stored in `update-state.json` and set from
//! the Updates page ([`set_channel`]).
//!
//! Builds without `AMBI_PI_UPDATE_REPO` (set by the release workflow) or
//! without `keys/update.pub` report updates as not configured.

use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const TARGET: &str = env!("AMBI_PI_TARGET");
const BIN_NAME: &str = "ambi-pi-backend";
const REPO: Option<&str> = option_env!("AMBI_PI_UPDATE_REPO");
const PUBLIC_KEY: Option<&str> = option_env!("AMBI_PI_UPDATE_PUBKEY");

/// Starts of a new version that may end before [`mark_healthy`] before it is
/// rolled back.
const MAX_START_ATTEMPTS: u32 = 3;
const MAX_BINARY_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SIGNATURE_BYTES: u64 = 16 * 1024;
const PREFLIGHT_TIMEOUT: Duration = Duration::from_secs(15);
/// Releases looked at when picking the newest one; GitHub lists newest first.
const RELEASES_PER_PAGE: u32 = 30;

static INSTALL_PATH: OnceLock<PathBuf> = OnceLock::new();
/// Unix ms this process started; lets the Updates page tell a restart
/// happened even when the version didn't change (e.g. some rollbacks).
static STARTED_AT_MS: OnceLock<u64> = OnceLock::new();
static BUSY: AtomicBool = AtomicBool::new(false);

/// `ambi-pi-backend <version> <target>`, printed by `--version`. Also the
/// trusted comment the release workflow signs.
pub fn version_line() -> String {
    signed_comment(VERSION, TARGET)
}

fn signed_comment(version: &str, target: &str) -> String {
    format!("{BIN_NAME} {version} {target}")
}

#[derive(Debug)]
pub enum UpdateError {
    NotConfigured,
    Busy,
    UpToDate,
    NoRelease(String),
    Network(String),
    Verification(String),
    Install(String),
}

impl std::fmt::Display for UpdateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotConfigured => write!(f, "updates aren't configured in this build"),
            Self::Busy => write!(f, "an update is already in progress"),
            Self::UpToDate => write!(f, "already on the latest version"),
            Self::NoRelease(msg) => write!(f, "{msg}"),
            Self::Network(msg) => write!(f, "couldn't reach GitHub: {msg}"),
            Self::Verification(msg) => write!(f, "update rejected: {msg}"),
            Self::Install(msg) => write!(f, "couldn't install update: {msg}"),
        }
    }
}

impl std::error::Error for UpdateError {}

type UpdateResult<T> = Result<T, UpdateError>;

// --- paths and persisted state --------------------------------------------

/// The binary's path as it was at startup. `current_exe()` can't be used
/// later: once the running file is renamed to `.old`, it points there.
fn install_path() -> &'static Path {
    INSTALL_PATH.get_or_init(|| std::env::current_exe().unwrap_or_else(|_| PathBuf::from(BIN_NAME)))
}

fn sibling(suffix: &str) -> PathBuf {
    let path = install_path();
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

fn state_path() -> PathBuf {
    install_path().with_file_name("update-state.json")
}

/// Which releases a device is offered.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    /// Full releases only.
    #[default]
    Stable,
    /// Prereleases too (`v0.2.0-beta.1`), whichever is newest.
    Beta,
}

impl std::fmt::Display for Channel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Stable => "stable",
            Self::Beta => "beta",
        })
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateState {
    #[serde(default)]
    channel: Channel,
    /// Unix seconds when the running binary was installed by an update or
    /// rollback. Missing for a binary copied over by hand.
    installed_at: Option<u64>,
    /// Version of `<exe>.old`, if it's from an update.
    previous_version: Option<String>,
    pending: Option<Pending>,
    last_rollback: Option<RollbackNote>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pending {
    version: String,
    attempts: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RollbackNote {
    pub from: String,
    pub to: Option<String>,
    pub at: u64,
    pub reason: String,
}

fn load_state() -> UpdateState {
    fs::read(state_path())
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_state(state: &UpdateState) -> io::Result<()> {
    let path = state_path();
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_vec_pretty(state)?)?;
    fs::rename(&tmp, &path)
}

fn started_at_ms() -> u64 {
    *STARTED_AT_MS.get_or_init(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    })
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// --- startup / health -----------------------------------------------------

#[derive(Debug, PartialEq, Eq)]
pub enum Startup {
    Continue,
    /// A failed update was rolled back; re-exec to start the restored binary.
    Reexec,
}

/// Call first thing in `main`. Records the install path and, if this is a
/// freshly installed update that keeps failing to start, rolls it back.
pub fn on_startup() -> Startup {
    let _ = install_path();
    let _ = started_at_ms();
    let mut state = load_state();
    let Some(pending) = state.pending.as_mut() else {
        return Startup::Continue;
    };
    if pending.version != VERSION {
        // Replaced by hand since the update; nothing to watch.
        state.pending = None;
        let _ = save_state(&state);
        return Startup::Continue;
    }

    pending.attempts += 1;
    let attempts = pending.attempts;
    if attempts <= MAX_START_ATTEMPTS {
        println!(
            "update {VERSION}: start {attempts}/{MAX_START_ATTEMPTS} before it counts as good"
        );
        if let Err(err) = save_state(&state) {
            eprintln!("couldn't save update state: {err}");
        }
        return Startup::Continue;
    }

    eprintln!("update {VERSION} failed to start {MAX_START_ATTEMPTS} times; rolling back");
    let old = sibling(".old");
    if !old.exists() {
        eprintln!("no previous version to roll back to; keeping {VERSION}");
        state.pending = None;
        let _ = save_state(&state);
        return Startup::Continue;
    }
    let restored = state.previous_version.take();
    let swapped = fs::rename(install_path(), sibling(".failed"))
        .and_then(|_| fs::rename(&old, install_path()));
    if let Err(err) = swapped {
        eprintln!("rollback failed: {err}");
        return Startup::Continue;
    }
    state.pending = None;
    state.installed_at = Some(now_secs());
    state.last_rollback = Some(RollbackNote {
        from: VERSION.into(),
        to: restored,
        at: now_secs(),
        reason: format!("version {VERSION} failed to start {MAX_START_ATTEMPTS} times"),
    });
    let _ = save_state(&state);
    Startup::Reexec
}

/// Call once the server has run for a while: a pending update is now good.
pub fn mark_healthy() {
    let mut state = load_state();
    if state.pending.as_ref().is_some_and(|p| p.version == VERSION) {
        state.pending = None;
        match save_state(&state) {
            Ok(()) => println!("update {VERSION} is running fine"),
            Err(err) => eprintln!("couldn't save update state: {err}"),
        }
    }
}

/// Replace this process with the binary at the install path (same args).
pub fn reexec() -> io::Error {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    println!("restarting {}", install_path().display());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        Command::new(install_path()).args(args).exec()
    }
    #[cfg(not(unix))]
    {
        match Command::new(install_path()).args(args).spawn() {
            Ok(_) => std::process::exit(0),
            Err(err) => err,
        }
    }
}

// --- status / check -------------------------------------------------------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub version: String,
    pub target: String,
    /// Unix seconds; falls back to the binary's modification time.
    pub installed_at: Option<u64>,
    pub configured: bool,
    pub repo: Option<String>,
    pub previous_version: Option<String>,
    pub can_roll_back: bool,
    pub last_rollback: Option<RollbackNote>,
    pub busy: bool,
    pub started_at_ms: u64,
    pub channel: Channel,
}

pub fn status() -> Status {
    let state = load_state();
    let installed_at = state.installed_at.or_else(|| {
        fs::metadata(install_path())
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
    });
    Status {
        version: VERSION.into(),
        target: TARGET.into(),
        installed_at,
        configured: config().is_ok(),
        repo: REPO.map(Into::into),
        previous_version: state.previous_version,
        can_roll_back: sibling(".old").exists(),
        last_rollback: state.last_rollback,
        busy: BUSY.load(Ordering::SeqCst),
        started_at_ms: started_at_ms(),
        channel: state.channel,
    }
}

/// Switch between stable and beta releases. Installs nothing; the next check
/// uses the new channel.
pub fn set_channel(channel: Channel) -> UpdateResult<Status> {
    let mut state = load_state();
    if state.channel != channel {
        state.channel = channel;
        save_state(&state)
            .map_err(|err| UpdateError::Install(format!("saving update channel: {err}")))?;
        println!("update channel: {channel}");
    }
    Ok(status())
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub published_at: Option<String>,
    pub notes: Option<String>,
    pub url: String,
    pub channel: Channel,
    /// The newest release is a beta.
    pub prerelease: bool,
}

pub fn check() -> UpdateResult<CheckResult> {
    let (repo, _) = config()?;
    let channel = load_state().channel;
    let (release, latest) = newest_release(repo, channel)?;
    Ok(CheckResult {
        current_version: VERSION.into(),
        latest_version: latest.to_string(),
        update_available: latest > current_version(),
        channel,
        prerelease: is_prerelease(&release, &latest),
        published_at: release.published_at,
        notes: release.body,
        url: release.html_url,
    })
}

// --- apply / rollback -----------------------------------------------------

/// Clears [`BUSY`] when an update or rollback attempt ends, however it ends.
struct BusyGuard;

impl BusyGuard {
    fn acquire() -> UpdateResult<Self> {
        BUSY.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .map(|_| Self)
            .map_err(|_| UpdateError::Busy)
    }
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        BUSY.store(false, Ordering::SeqCst);
    }
}

/// Download, verify and install the newest release on the device's channel. The caller restarts the
/// process afterwards (see `shutdown::request_restart`). Returns the
/// installed version.
pub fn apply() -> UpdateResult<String> {
    let _busy = BusyGuard::acquire()?;
    let (repo, public_key) = config()?;
    let (release, latest) = newest_release(repo, load_state().channel)?;
    if latest <= current_version() {
        return Err(UpdateError::UpToDate);
    }

    let binary_asset = find_asset(&release, &asset_name())
        .ok_or_else(|| UpdateError::NoRelease(format!("release has no {}", asset_name())))?;
    let signature_asset = find_asset(&release, &signature_name())
        .ok_or_else(|| UpdateError::NoRelease(format!("release has no {}", signature_name())))?;

    println!("update: downloading {} {latest}", asset_name());
    let signature = download(&signature_asset.browser_download_url, MAX_SIGNATURE_BYTES)?;
    let signature = String::from_utf8(signature)
        .map_err(|_| UpdateError::Verification("signature file isn't text".into()))?;
    let binary = download(&binary_asset.browser_download_url, MAX_BINARY_BYTES)?;

    verify(
        &public_key,
        &binary,
        &signature,
        &latest.to_string(),
        TARGET,
    )?;
    println!("update: signature ok");

    let new_path = sibling(".new");
    write_executable(&new_path, &binary)
        .map_err(|err| UpdateError::Install(format!("writing {}: {err}", new_path.display())))?;
    if let Err(err) = preflight(&new_path, &latest.to_string()) {
        let _ = fs::remove_file(&new_path);
        return Err(err);
    }

    let old_path = sibling(".old");
    fs::rename(install_path(), &old_path)
        .map_err(|err| UpdateError::Install(format!("moving current binary aside: {err}")))?;
    if let Err(err) = fs::rename(&new_path, install_path()) {
        // Put the running version back where it was.
        let _ = fs::rename(&old_path, install_path());
        return Err(UpdateError::Install(format!(
            "moving new binary into place: {err}"
        )));
    }

    let mut state = load_state();
    state.previous_version = Some(VERSION.into());
    state.installed_at = Some(now_secs());
    state.pending = Some(Pending {
        version: latest.to_string(),
        attempts: 0,
    });
    if let Err(err) = save_state(&state) {
        // Installed fine; only automatic rollback is lost.
        eprintln!("couldn't save update state: {err}");
    }
    println!("update: installed {latest}; restarting");
    Ok(latest.to_string())
}

/// Swap back to `<exe>.old`. Doing it again swaps forward. The caller
/// restarts the process afterwards. Returns the restored version, if known.
pub fn rollback() -> UpdateResult<Option<String>> {
    let _busy = BusyGuard::acquire()?;
    let old_path = sibling(".old");
    if !old_path.exists() {
        return Err(UpdateError::Install(
            "no previous version to roll back to".into(),
        ));
    }
    let swap = sibling(".swap");
    fs::rename(install_path(), &swap)
        .and_then(|_| fs::rename(&old_path, install_path()))
        .and_then(|_| fs::rename(&swap, &old_path))
        .map_err(|err| UpdateError::Install(format!("swapping binaries: {err}")))?;

    let mut state = load_state();
    let restored = state.previous_version.replace(VERSION.into());
    state.installed_at = Some(now_secs());
    state.pending = None;
    state.last_rollback = Some(RollbackNote {
        from: VERSION.into(),
        to: restored.clone(),
        at: now_secs(),
        reason: "rolled back from the Updates page".into(),
    });
    if let Err(err) = save_state(&state) {
        eprintln!("couldn't save update state: {err}");
    }
    println!(
        "rollback: restored {}; restarting",
        restored.as_deref().unwrap_or("previous version")
    );
    Ok(restored)
}

// --- helpers --------------------------------------------------------------

fn config() -> UpdateResult<(&'static str, PublicKey)> {
    let (Some(repo), Some(key)) = (REPO, PUBLIC_KEY) else {
        return Err(UpdateError::NotConfigured);
    };
    let key = PublicKey::from_base64(key).map_err(|_| UpdateError::NotConfigured)?;
    Ok((repo, key))
}

fn current_version() -> Version {
    Version::parse(VERSION).expect("CARGO_PKG_VERSION is semver")
}

fn asset_name() -> String {
    format!("{BIN_NAME}-{TARGET}")
}

fn signature_name() -> String {
    format!("{}.minisig", asset_name())
}

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    html_url: String,
    published_at: Option<String>,
    body: Option<String>,
    assets: Vec<Asset>,
}

#[derive(Debug, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

fn find_asset<'a>(release: &'a Release, name: &str) -> Option<&'a Asset> {
    release.assets.iter().find(|asset| asset.name == name)
}

fn release_version(release: &Release) -> Option<Version> {
    Version::parse(release.tag_name.trim_start_matches('v')).ok()
}

/// Marked as a prerelease on GitHub, or has a `-beta.N`-style version.
fn is_prerelease(release: &Release, version: &Version) -> bool {
    release.prerelease || !version.pre.is_empty()
}

/// The newest release `channel` allows that has this device's binary and
/// signature in it.
fn pick_release(releases: Vec<Release>, channel: Channel) -> Option<(Release, Version)> {
    releases
        .into_iter()
        .filter(|release| !release.draft)
        .filter_map(|release| release_version(&release).map(|version| (release, version)))
        .filter(|(release, version)| channel == Channel::Beta || !is_prerelease(release, version))
        .filter(|(release, _)| {
            find_asset(release, &asset_name()).is_some()
                && find_asset(release, &signature_name()).is_some()
        })
        .max_by(|(_, a), (_, b)| a.cmp(b))
}

fn newest_release(repo: &str, channel: Channel) -> UpdateResult<(Release, Version)> {
    pick_release(releases(repo)?, channel)
        .ok_or_else(|| UpdateError::NoRelease(format!("no {channel} release for this device yet")))
}

fn agent() -> ureq::Agent {
    let config = ureq::Agent::config_builder()
        .user_agent(format!("{BIN_NAME}/{VERSION}"))
        .timeout_global(Some(Duration::from_secs(300)))
        .build();
    ureq::Agent::new_with_config(config)
}

/// The repo's most recent releases, newest first (prereleases included).
fn releases(repo: &str) -> UpdateResult<Vec<Release>> {
    let url = format!("https://api.github.com/repos/{repo}/releases?per_page={RELEASES_PER_PAGE}");
    match agent()
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .call()
    {
        Ok(mut response) => response
            .body_mut()
            .read_json::<Vec<Release>>()
            .map_err(|err| UpdateError::Network(err.to_string())),
        Err(ureq::Error::StatusCode(404)) => Err(UpdateError::NoRelease(format!(
            "can't find the {repo} repo"
        ))),
        Err(err) => Err(UpdateError::Network(err.to_string())),
    }
}

fn download(url: &str, limit: u64) -> UpdateResult<Vec<u8>> {
    let mut response = agent()
        .get(url)
        .call()
        .map_err(|err| UpdateError::Network(err.to_string()))?;
    response
        .body_mut()
        .with_config()
        .limit(limit)
        .read_to_vec()
        .map_err(|err| UpdateError::Network(err.to_string()))
}

/// Signature must be valid for `public_key` and its signed trusted comment
/// must name exactly this version and target.
fn verify(
    public_key: &PublicKey,
    binary: &[u8],
    signature: &str,
    version: &str,
    target: &str,
) -> UpdateResult<()> {
    let signature = Signature::decode(signature)
        .map_err(|err| UpdateError::Verification(format!("bad signature file: {err}")))?;
    public_key
        .verify(binary, &signature, false)
        .map_err(|err| UpdateError::Verification(format!("signature check failed: {err}")))?;
    let expected = signed_comment(version, target);
    if signature.trusted_comment() != expected {
        return Err(UpdateError::Verification(format!(
            "signed for \"{}\", expected \"{expected}\"",
            signature.trusted_comment()
        )));
    }
    Ok(())
}

fn write_executable(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let _ = fs::remove_file(path);
    let file = fs::File::create(path)?;
    {
        use io::Write;
        let mut writer = io::BufWriter::new(&file);
        writer.write_all(bytes)?;
        writer.flush()?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o755))?;
    }
    file.sync_all()
}

/// Run `<new binary> --version`; it must start on this device (right
/// architecture, new enough glibc, ...) and report the expected version.
fn preflight(path: &Path, version: &str) -> UpdateResult<()> {
    let fail = |msg: String| UpdateError::Verification(format!("new binary didn't start: {msg}"));
    let mut child = Command::new(path)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| fail(err.to_string()))?;
    let deadline = Instant::now() + PREFLIGHT_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(fail("timed out".into()));
            }
            Err(err) => return Err(fail(err.to_string())),
        }
    };
    let mut stdout = String::new();
    let mut stderr = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_string(&mut stdout);
    }
    if let Some(mut err) = child.stderr.take() {
        let _ = err.read_to_string(&mut stderr);
    }
    if !status.success() {
        return Err(fail(format!("{status}: {}", stderr.trim())));
    }
    let expected = signed_comment(version, TARGET);
    if stdout.trim() != expected {
        return Err(fail(format!(
            "reported \"{}\", expected \"{expected}\"",
            stdout.trim()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// Sign like the release workflow (`minisign -S -t <comment>`).
    fn signed(data: &[u8], comment: &str) -> (PublicKey, String) {
        let keys = minisign::KeyPair::generate_unencrypted_keypair().unwrap();
        let sig = minisign::sign(
            Some(&keys.pk),
            &keys.sk,
            Cursor::new(data),
            Some(comment),
            None,
        )
        .unwrap();
        let pk = PublicKey::from_base64(&keys.pk.to_base64()).unwrap();
        (pk, sig.into_string())
    }

    #[test]
    fn accepts_matching_signature_and_comment() {
        let data = b"binary";
        let (pk, sig) = signed(data, "ambi-pi-backend 1.2.3 aarch64-unknown-linux-gnu");
        verify(&pk, data, &sig, "1.2.3", "aarch64-unknown-linux-gnu").unwrap();
    }

    #[test]
    fn rejects_tampered_binary() {
        let (pk, sig) = signed(b"binary", "ambi-pi-backend 1.2.3 aarch64-unknown-linux-gnu");
        let err = verify(&pk, b"binarY", &sig, "1.2.3", "aarch64-unknown-linux-gnu").unwrap_err();
        assert!(matches!(err, UpdateError::Verification(_)), "{err}");
    }

    #[test]
    fn rejects_other_key() {
        let data = b"binary";
        let (_, sig) = signed(data, "ambi-pi-backend 1.2.3 aarch64-unknown-linux-gnu");
        let (other_pk, _) = signed(data, "ambi-pi-backend 1.2.3 aarch64-unknown-linux-gnu");
        assert!(verify(&other_pk, data, &sig, "1.2.3", "aarch64-unknown-linux-gnu").is_err());
    }

    #[test]
    fn rejects_replayed_older_or_other_target_build() {
        let data = b"binary";
        let (pk, sig) = signed(data, "ambi-pi-backend 1.0.0 aarch64-unknown-linux-gnu");
        // Validly signed, but not for the version the release claims...
        assert!(verify(&pk, data, &sig, "1.2.3", "aarch64-unknown-linux-gnu").is_err());
        // ...or not for this device.
        assert!(verify(&pk, data, &sig, "1.0.0", "armv7-unknown-linux-gnueabihf").is_err());
    }

    fn release(tag: &str) -> Release {
        Release {
            tag_name: tag.into(),
            draft: false,
            prerelease: tag.contains('-'),
            html_url: String::new(),
            published_at: None,
            body: None,
            assets: [asset_name(), signature_name()]
                .into_iter()
                .map(|name| Asset {
                    browser_download_url: format!("https://example.com/{name}"),
                    name,
                })
                .collect(),
        }
    }

    fn picked(releases: Vec<Release>, channel: Channel) -> Option<String> {
        pick_release(releases, channel).map(|(_, version)| version.to_string())
    }

    #[test]
    fn stable_skips_betas() {
        let releases = vec![
            release("v0.2.0-beta.1"),
            release("v0.1.3"),
            release("v0.1.2"),
        ];
        assert_eq!(picked(releases, Channel::Stable).as_deref(), Some("0.1.3"));
    }

    #[test]
    fn stable_skips_beta_versions_not_marked_prerelease() {
        let mut beta = release("v0.2.0-beta.1");
        beta.prerelease = false;
        assert_eq!(
            picked(vec![beta, release("v0.1.3")], Channel::Stable).as_deref(),
            Some("0.1.3")
        );
    }

    #[test]
    fn beta_takes_the_newest_of_either() {
        let releases = vec![
            release("v0.2.0-beta.2"),
            release("v0.2.0-beta.1"),
            release("v0.1.3"),
        ];
        assert_eq!(
            picked(releases, Channel::Beta).as_deref(),
            Some("0.2.0-beta.2")
        );
        // Once 0.2.0 ships it beats its betas.
        let releases = vec![
            release("v0.2.0"),
            release("v0.2.0-beta.2"),
            release("v0.1.3"),
        ];
        assert_eq!(picked(releases, Channel::Beta).as_deref(), Some("0.2.0"));
    }

    #[test]
    fn picks_by_version_not_list_order() {
        let releases = vec![release("v0.1.2"), release("v0.1.10"), release("v0.1.3")];
        assert_eq!(picked(releases, Channel::Stable).as_deref(), Some("0.1.10"));
    }

    #[test]
    fn skips_drafts_bad_tags_and_releases_without_this_binary() {
        let mut draft = release("v0.3.0");
        draft.draft = true;
        let mut unsigned = release("v0.2.1");
        unsigned
            .assets
            .retain(|asset| !asset.name.ends_with(".minisig"));
        let mut other_target = release("v0.2.0");
        other_target.assets.clear();
        let releases = vec![
            draft,
            unsigned,
            other_target,
            release("nightly"),
            release("v0.1.3"),
        ];
        assert_eq!(picked(releases, Channel::Beta).as_deref(), Some("0.1.3"));
        assert_eq!(picked(vec![release("nightly")], Channel::Beta), None);
    }

    #[test]
    fn channel_defaults_to_stable_for_old_state_files() {
        let state: UpdateState = serde_json::from_str(r#"{"installedAt": 1}"#).unwrap();
        assert_eq!(state.channel, Channel::Stable);
    }

    #[test]
    fn release_tags_parse_with_or_without_v() {
        assert_eq!(
            release_version(&release("v0.2.0")).unwrap(),
            Version::new(0, 2, 0)
        );
        assert_eq!(
            release_version(&release("0.2.0")).unwrap(),
            Version::new(0, 2, 0)
        );
        assert!(release_version(&release("latest")).is_none());
    }
}
