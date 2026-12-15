use crate::error::{AppResult, CloudLabError};
use crate::models::{TerminalOutputEvent, TerminalStatusEvent};
use async_trait::async_trait;
use russh::client::{self, Config, Handle, Handler};
use russh::ChannelMsg;
use russh_keys::key::{KeyPair, PublicKey};
use russh_keys::PublicKeyBase64;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex as StdMutex, OnceLock};
use std::time::Duration;
use tauri::{AppHandle, Emitter};
use tokio::io::AsyncReadExt;
use tokio::sync::{mpsc, Mutex};
use tokio::time::timeout;

/// Process-wide SSH Host Key TOFU (Trust-On-First-Use) registry hydrated from SQLite.
/// Enforces host key pinning across ALL SSH operations (exec, streaming, upload, PTY terminal).
fn tofu_registry() -> &'static StdMutex<HashMap<(String, u16), String>> {
    static REG: OnceLock<StdMutex<HashMap<(String, u16), String>>> = OnceLock::new();
    REG.get_or_init(|| StdMutex::new(HashMap::new()))
}

pub fn hydrate_pinned_host_keys(entries: &[(String, u16, String)]) {
    if let Ok(mut reg) = tofu_registry().lock() {
        for (h, p, fp) in entries {
            if !fp.is_empty() {
                reg.insert((h.clone(), *p), fp.clone());
            }
        }
    }
}

pub fn pin_host_fingerprint(host: &str, port: u16, fingerprint: &str) {
    if !fingerprint.is_empty() {
        if let Ok(mut reg) = tofu_registry().lock() {
            reg.insert((host.to_string(), port), fingerprint.to_string());
        }
    }
}

pub fn clear_host_fingerprint(host: &str, port: u16) {
    if let Ok(mut reg) = tofu_registry().lock() {
        reg.remove(&(host.to_string(), port));
    }
}

fn lookup_pinned_fingerprint(host: &str, port: u16) -> Option<String> {
    tofu_registry()
        .lock()
        .ok()
        .and_then(|reg| reg.get(&(host.to_string(), port)).cloned())
}

struct CloudLabSshHandler {
    expected_fingerprint: Option<String>,
    observed_fingerprint: Arc<StdMutex<Option<String>>>,
}

impl CloudLabSshHandler {
    fn new(expected_fingerprint: Option<String>) -> (Self, Arc<StdMutex<Option<String>>>) {
        let obs = Arc::new(StdMutex::new(None));
        (
            Self {
                expected_fingerprint,
                observed_fingerprint: obs.clone(),
            },
            obs,
        )
    }
}

fn compute_host_fingerprint(key: &PublicKey) -> String {
    let mut hasher = Sha256::new();
    hasher.update(key.public_key_base64().as_bytes());
    format!("SHA256:{}", hex::encode(hasher.finalize()))
}

#[async_trait]
impl Handler for CloudLabSshHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKey,
    ) -> Result<bool, Self::Error> {
        let fp = compute_host_fingerprint(server_public_key);
        if let Ok(mut guard) = self.observed_fingerprint.lock() {
            *guard = Some(fp.clone());
        }
        // TOFU (Trust-On-First-Use): accept on first boot when no fingerprint is pinned yet,
        // otherwise verify the VM's host key matches the pinned fingerprint.
        if let Some(ref expected) = self.expected_fingerprint {
            if !expected.is_empty() && expected != &fp {
                tracing::error!(
                    expected = %expected,
                    observed = %fp,
                    "SSH host key fingerprint mismatch!"
                );
                return Ok(false);
            }
        }
        Ok(true)
    }
}

pub struct ExecOutput {
    pub exit_code: u32,
    pub stdout: String,
    pub stderr: String,
}

async fn connect_authenticated_tofu(
    host: &str,
    port: u16,
    username: &str,
    keypair: KeyPair,
    timeout_secs: u64,
    expected_fp: Option<String>,
) -> AppResult<(Handle<CloudLabSshHandler>, Option<String>)> {
    let config = Arc::new(Config {
        inactivity_timeout: Some(Duration::from_secs(600)),
        keepalive_interval: Some(Duration::from_secs(15)),
        ..Default::default()
    });

    let (handler, obs_fp) = CloudLabSshHandler::new(expected_fp);

    let mut session = timeout(
        Duration::from_secs(timeout_secs),
        client::connect(config, (host, port), handler),
    )
    .await
    .map_err(|_| {
        CloudLabError::Ssh(format!(
            "Timed out connecting to SSH at {}:{}",
            host, port
        ))
    })?
    .map_err(|e| CloudLabError::Ssh(format!("SSH connection failed (verify host key or VM status): {}", e)))?;

    let authed = session
        .authenticate_publickey(username, Arc::new(keypair))
        .await
        .map_err(|e| CloudLabError::Ssh(format!("SSH public key auth error: {}", e)))?;

    if !authed {
        return Err(CloudLabError::Ssh(
            "SSH public key authentication rejected by Ubuntu VM.".into(),
        ));
    }

    let observed = obs_fp.lock().ok().and_then(|g| g.clone());
    Ok((session, observed))
}

async fn connect_authenticated(
    host: &str,
    port: u16,
    username: &str,
    keypair: KeyPair,
    timeout_secs: u64,
) -> AppResult<Handle<CloudLabSshHandler>> {
    let expected = lookup_pinned_fingerprint(host, port);
    let (session, observed) =
        connect_authenticated_tofu(host, port, username, keypair, timeout_secs, expected.clone()).await?;
    if expected.is_none() {
        if let Some(fp) = observed {
            pin_host_fingerprint(host, port, &fp);
        }
    }
    Ok(session)
}

/// Probe SSH and return the observed SHA-256 host key fingerprint for TOFU pinning.
pub async fn probe_and_pin_host_key(
    host: &str,
    port: u16,
    username: &str,
    keypair: KeyPair,
    expected_fp: Option<String>,
    command: &str,
    timeout_secs: u64,
) -> AppResult<(ExecOutput, Option<String>)> {
    let (session, observed_fp) =
        connect_authenticated_tofu(host, port, username, keypair, 15, expected_fp).await?;
    let mut channel = session
        .channel_open_session()
        .await
        .map_err(|e| CloudLabError::Ssh(format!("Failed to open SSH channel: {}", e)))?;

    channel
        .exec(true, command)
        .await
        .map_err(|e| CloudLabError::Ssh(format!("Failed to start remote command: {}", e)))?;

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut exit_code: u32 = 0;

    let read_fut = async {
        while let Some(msg) = channel.wait().await {
            match msg {
                ChannelMsg::Data { data } => stdout.extend_from_slice(&data),
                ChannelMsg::ExtendedData { data, ext } => {
                    if ext == 1 {
                        stderr.extend_from_slice(&data);
                    }
                }
                ChannelMsg::ExitStatus { exit_status } => exit_code = exit_status,
                ChannelMsg::Eof | ChannelMsg::Close => break,
                _ => {}
            }
        }
    };

    timeout(Duration::from_secs(timeout_secs), read_fut)
        .await
        .map_err(|_| {
            CloudLabError::Ssh(format!(
                "Remote command timed out after {}s",
                timeout_secs
            ))
        })?;

    let _ = session
        .disconnect(russh::Disconnect::ByApplication, "", "en")
        .await;

    Ok((
        ExecOutput {
            exit_code,
            stdout: String::from_utf8_lossy(&stdout).to_string(),
            stderr: String::from_utf8_lossy(&stderr).to_string(),
        },
        observed_fp,
    ))
}

/// Upload a small UTF-8 file securely to a remote path inside Ubuntu via stdin (never shell heredoc!),
/// with explicit chmod permissions and optional sudo installation.
pub async fn write_remote_file_secure(
    host: &str,
    port: u16,
    username: &str,
    keypair: KeyPair,
    remote_path: &str,
    content: &[u8],
    mode: &str,
    use_sudo: bool,
) -> AppResult<()> {
    let session = connect_authenticated(host, port, username, keypair, 20).await?;
    let mut channel = session
        .channel_open_session()
        .await
        .map_err(|e| CloudLabError::Ssh(format!("Failed to open file-write channel: {}", e)))?;

    let esc_path = format!("'{}'", remote_path.replace('\'', "'\\''"));
    let esc_mode = format!("'{}'", mode.replace('\'', ""));
    let cmd = if use_sudo {
        format!(
            "TMP=$(mktemp) && chmod 600 \"$TMP\" && cat > \"$TMP\" && sudo install -m {m} \"$TMP\" {p}; RC=$?; rm -f \"$TMP\"; exit $RC",
            m = esc_mode,
            p = esc_path
        )
    } else {
        format!(
            "TMP=$(mktemp) && chmod 600 \"$TMP\" && cat > \"$TMP\" && chmod {m} \"$TMP\" && mv -f \"$TMP\" {p}; RC=$?; rm -f \"$TMP\"; exit $RC",
            m = esc_mode,
            p = esc_path
        )
    };

    channel
        .exec(true, cmd)
        .await
        .map_err(|e| CloudLabError::Ssh(format!("Failed to start secure file writer: {}", e)))?;

    for chunk in content.chunks(32 * 1024) {
        channel
            .data(chunk)
            .await
            .map_err(|e| CloudLabError::Ssh(format!("Secure write stream error: {}", e)))?;
    }
    channel
        .eof()
        .await
        .map_err(|e| CloudLabError::Ssh(format!("Secure write EOF error: {}", e)))?;

    let mut exit_code: u32 = 0;
    let mut stderr = Vec::new();
    while let Some(msg) = channel.wait().await {
        match msg {
            ChannelMsg::ExtendedData { data, ext } if ext == 1 => stderr.extend_from_slice(&data),
            ChannelMsg::ExitStatus { exit_status } => exit_code = exit_status,
            ChannelMsg::Eof | ChannelMsg::Close => break,
            _ => {}
        }
    }

    let _ = session
        .disconnect(russh::Disconnect::ByApplication, "", "en")
        .await;

    if exit_code != 0 {
        return Err(CloudLabError::Deployment(format!(
            "Secure remote file write to '{}' failed (exit {}): {}",
            remote_path,
            exit_code,
            String::from_utf8_lossy(&stderr)
        )));
    }
    Ok(())
}

/// Execute a command strictly INSIDE the Ubuntu VM over SSH (never on the Windows host).
pub async fn exec_remote(
    host: &str,
    port: u16,
    username: &str,
    keypair: KeyPair,
    command: &str,
    timeout_secs: u64,
) -> AppResult<ExecOutput> {
    let session = connect_authenticated(host, port, username, keypair, 15).await?;
    let mut channel = session
        .channel_open_session()
        .await
        .map_err(|e| CloudLabError::Ssh(format!("Failed to open SSH channel: {}", e)))?;

    channel
        .exec(true, command)
        .await
        .map_err(|e| CloudLabError::Ssh(format!("Failed to start remote command: {}", e)))?;

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut exit_code: u32 = 0;

    let read_fut = async {
        while let Some(msg) = channel.wait().await {
            match msg {
                ChannelMsg::Data { data } => stdout.extend_from_slice(&data),
                ChannelMsg::ExtendedData { data, ext } => {
                    if ext == 1 {
                        stderr.extend_from_slice(&data);
                    }
                }
                ChannelMsg::ExitStatus { exit_status } => exit_code = exit_status,
                ChannelMsg::Eof | ChannelMsg::Close => break,
                _ => {}
            }
        }
    };

    timeout(Duration::from_secs(timeout_secs), read_fut)
        .await
        .map_err(|_| {
            CloudLabError::Ssh(format!(
                "Remote command timed out after {}s",
                timeout_secs
            ))
        })?;

    let _ = session
        .disconnect(russh::Disconnect::ByApplication, "", "en")
        .await;

    Ok(ExecOutput {
        exit_code,
        stdout: String::from_utf8_lossy(&stdout).to_string(),
        stderr: String::from_utf8_lossy(&stderr).to_string(),
    })
}

/// Execute a command inside the Ubuntu VM streaming stdout/stderr line-by-line in real time,
/// with support for cancellation via `cancel_rx`.
pub async fn exec_remote_streaming<F>(
    host: &str,
    port: u16,
    username: &str,
    keypair: KeyPair,
    command: &str,
    timeout_secs: u64,
    mut cancel_rx: tokio::sync::watch::Receiver<bool>,
    mut on_line: F,
) -> AppResult<ExecOutput>
where
    F: FnMut(&str, bool),
{
    let session = connect_authenticated(host, port, username, keypair, 20).await?;
    let mut channel = session
        .channel_open_session()
        .await
        .map_err(|e| CloudLabError::Ssh(format!("Failed to open SSH channel: {}", e)))?;

    channel
        .exec(true, command)
        .await
        .map_err(|e| CloudLabError::Ssh(format!("Failed to start remote command: {}", e)))?;

    let mut stdout_all = String::new();
    let mut stderr_all = String::new();
    let mut out_buf = String::new();
    let mut err_buf = String::new();
    let mut exit_code: u32 = 0;
    let mut cancelled = false;

    let stream_fut = async {
        loop {
            tokio::select! {
                _ = cancel_rx.changed() => {
                    if *cancel_rx.borrow() {
                        cancelled = true;
                        let _ = channel.close().await;
                        break;
                    }
                }
                msg = channel.wait() => {
                    match msg {
                        Some(ChannelMsg::Data { data }) => {
                            let chunk = String::from_utf8_lossy(&data);
                            stdout_all.push_str(&chunk);
                            out_buf.push_str(&chunk);
                            while let Some(pos) = out_buf.find('\n') {
                                let line = out_buf[..pos].trim_end_matches('\r').to_string();
                                out_buf.drain(..=pos);
                                if !line.trim().is_empty() {
                                    on_line(&line, false);
                                }
                            }
                        }
                        Some(ChannelMsg::ExtendedData { data, ext }) => {
                            if ext == 1 {
                                let chunk = String::from_utf8_lossy(&data);
                                stderr_all.push_str(&chunk);
                                err_buf.push_str(&chunk);
                                while let Some(pos) = err_buf.find('\n') {
                                    let line = err_buf[..pos].trim_end_matches('\r').to_string();
                                    err_buf.drain(..=pos);
                                    if !line.trim().is_empty() {
                                        on_line(&line, true);
                                    }
                                }
                            }
                        }
                        Some(ChannelMsg::ExitStatus { exit_status }) => exit_code = exit_status,
                        Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => break,
                        _ => {}
                    }
                }
            }
        }
        if !out_buf.trim().is_empty() {
            on_line(out_buf.trim(), false);
        }
        if !err_buf.trim().is_empty() {
            on_line(err_buf.trim(), true);
        }
    };

    timeout(Duration::from_secs(timeout_secs), stream_fut)
        .await
        .map_err(|_| {
            CloudLabError::Ssh(format!(
                "Remote command timed out after {}s",
                timeout_secs
            ))
        })?;

    let _ = session
        .disconnect(russh::Disconnect::ByApplication, "", "en")
        .await;

    if cancelled {
        return Err(CloudLabError::Cancelled);
    }

    Ok(ExecOutput {
        exit_code,
        stdout: stdout_all,
        stderr: stderr_all,
    })
}

/// Stream raw binary bytes over a SINGLE persistent SSH stdin channel (`cat > <remote_path>`).
/// Avoids opening hundreds of SSH connections for large archives.
pub async fn upload_bytes_over_ssh<F>(
    host: &str,
    port: u16,
    username: &str,
    keypair: KeyPair,
    remote_path: &str,
    data: &[u8],
    mut on_progress: F,
) -> AppResult<()>
where
    F: FnMut(u64, u64),
{
    let session = connect_authenticated(host, port, username, keypair, 20).await?;
    let mut channel = session
        .channel_open_session()
        .await
        .map_err(|e| CloudLabError::Ssh(format!("Failed to open upload channel: {}", e)))?;

    let cmd = format!("cat > '{}'", remote_path.replace('\'', "'\\''"));
    channel
        .exec(true, cmd)
        .await
        .map_err(|e| CloudLabError::Ssh(format!("Failed to start remote receiver: {}", e)))?;

    let total = data.len() as u64;
    let chunk_size = 64 * 1024;
    let mut sent: u64 = 0;

    for chunk in data.chunks(chunk_size) {
        channel
            .data(chunk)
            .await
            .map_err(|e| CloudLabError::Ssh(format!("Upload stream error: {}", e)))?;
        sent += chunk.len() as u64;
        on_progress(sent, total);
    }

    channel
        .eof()
        .await
        .map_err(|e| CloudLabError::Ssh(format!("Upload EOF error: {}", e)))?;

    let mut exit_code: u32 = 0;
    let mut stderr = Vec::new();
    while let Some(msg) = channel.wait().await {
        match msg {
            ChannelMsg::ExtendedData { data, ext } if ext == 1 => stderr.extend_from_slice(&data),
            ChannelMsg::ExitStatus { exit_status } => exit_code = exit_status,
            ChannelMsg::Eof | ChannelMsg::Close => break,
            _ => {}
        }
    }

    let _ = session
        .disconnect(russh::Disconnect::ByApplication, "", "en")
        .await;

    if exit_code != 0 {
        return Err(CloudLabError::Deployment(format!(
            "Remote file receiver exited with {}: {}",
            exit_code,
            String::from_utf8_lossy(&stderr)
        )));
    }
    Ok(())
}

/// Stream a local file directly over ONE persistent SSH stdin channel in constant 64 KB RAM chunks
/// (never reads large archives fully into host memory).
pub async fn upload_file_over_ssh<F>(
    host: &str,
    port: u16,
    username: &str,
    keypair: KeyPair,
    remote_path: &str,
    local_path: &Path,
    mut on_progress: F,
) -> AppResult<()>
where
    F: FnMut(u64, u64),
{
    let total = tokio::fs::metadata(local_path).await?.len();
    let mut file = tokio::fs::File::open(local_path).await?;

    let session = connect_authenticated(host, port, username, keypair, 20).await?;
    let mut channel = session
        .channel_open_session()
        .await
        .map_err(|e| CloudLabError::Ssh(format!("Failed to open upload channel: {}", e)))?;

    let cmd = format!("cat > '{}'", remote_path.replace('\'', "'\\''"));
    channel
        .exec(true, cmd)
        .await
        .map_err(|e| CloudLabError::Ssh(format!("Failed to start remote receiver: {}", e)))?;

    let mut buf = vec![0u8; 64 * 1024];
    let mut sent: u64 = 0;
    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        channel
            .data(&buf[..n])
            .await
            .map_err(|e| CloudLabError::Ssh(format!("Upload stream error: {}", e)))?;
        sent += n as u64;
        on_progress(sent, total);
    }

    channel
        .eof()
        .await
        .map_err(|e| CloudLabError::Ssh(format!("Upload EOF error: {}", e)))?;

    let mut exit_code: u32 = 0;
    let mut stderr = Vec::new();
    while let Some(msg) = channel.wait().await {
        match msg {
            ChannelMsg::ExtendedData { data, ext } if ext == 1 => stderr.extend_from_slice(&data),
            ChannelMsg::ExitStatus { exit_status } => exit_code = exit_status,
            ChannelMsg::Eof | ChannelMsg::Close => break,
            _ => {}
        }
    }

    let _ = session
        .disconnect(russh::Disconnect::ByApplication, "", "en")
        .await;

    if exit_code != 0 {
        return Err(CloudLabError::Deployment(format!(
            "Remote file receiver exited with {}: {}",
            exit_code,
            String::from_utf8_lossy(&stderr)
        )));
    }
    Ok(())
}

pub enum TerminalControl {
    Input(Vec<u8>),
    Resize { cols: u32, rows: u32 },
    Close,
}

#[derive(Clone, Default)]
pub struct TerminalManager {
    sessions: Arc<Mutex<HashMap<String, mpsc::UnboundedSender<TerminalControl>>>>,
}

impl TerminalManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub async fn open_session(
        &self,
        app: AppHandle,
        session_id: String,
        host: String,
        port: u16,
        username: String,
        keypair: KeyPair,
        cols: u32,
        rows: u32,
    ) -> AppResult<()> {
        let _ = app.emit(
            "terminal-status",
            TerminalStatusEvent {
                session_id: session_id.clone(),
                status: "connecting".into(),
                message: Some(format!("Connecting to {}@{}:{}...", username, host, port)),
            },
        );

        let session = match connect_authenticated(&host, port, &username, keypair, 15).await {
            Ok(s) => s,
            Err(e) => {
                let _ = app.emit(
                    "terminal-status",
                    TerminalStatusEvent {
                        session_id: session_id.clone(),
                        status: "error".into(),
                        message: Some(e.to_string()),
                    },
                );
                return Err(e);
            }
        };

        let mut channel = session
            .channel_open_session()
            .await
            .map_err(|e| CloudLabError::Ssh(format!("Failed to open PTY channel: {}", e)))?;

        channel
            .request_pty(false, "xterm-256color", cols.max(40), rows.max(12), 0, 0, &[])
            .await
            .map_err(|e| CloudLabError::Ssh(format!("PTY request failed: {}", e)))?;

        channel
            .request_shell(false)
            .await
            .map_err(|e| CloudLabError::Ssh(format!("Interactive shell request failed: {}", e)))?;

        let (tx, mut rx) = mpsc::unbounded_channel::<TerminalControl>();
        self.sessions.lock().await.insert(session_id.clone(), tx);

        let _ = app.emit(
            "terminal-status",
            TerminalStatusEvent {
                session_id: session_id.clone(),
                status: "connected".into(),
                message: Some(format!("Connected to {}@{}:{}", username, host, port)),
            },
        );

        let sessions_ref = self.sessions.clone();
        let sid = session_id.clone();

        tokio::spawn(async move {
            loop {
                tokio::select! {
                    maybe_ctrl = rx.recv() => {
                        match maybe_ctrl {
                            Some(TerminalControl::Input(bytes)) => {
                                if channel.data(bytes.as_slice()).await.is_err() {
                                    break;
                                }
                            }
                            Some(TerminalControl::Resize { cols, rows }) => {
                                let _ = channel.window_change(cols.max(20), rows.max(5), 0, 0).await;
                            }
                            Some(TerminalControl::Close) | None => {
                                let _ = channel.eof().await;
                                let _ = channel.close().await;
                                break;
                            }
                        }
                    }
                    maybe_msg = channel.wait() => {
                        match maybe_msg {
                            Some(ChannelMsg::Data { data }) => {
                                let text = String::from_utf8_lossy(&data).to_string();
                                let _ = app.emit("terminal-output", TerminalOutputEvent {
                                    session_id: sid.clone(),
                                    data: text,
                                });
                            }
                            Some(ChannelMsg::ExtendedData { data, .. }) => {
                                let text = String::from_utf8_lossy(&data).to_string();
                                let _ = app.emit("terminal-output", TerminalOutputEvent {
                                    session_id: sid.clone(),
                                    data: text,
                                });
                            }
                            Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                                break;
                            }
                            _ => {}
                        }
                    }
                }
            }

            let _ = session
                .disconnect(russh::Disconnect::ByApplication, "", "en")
                .await;
            sessions_ref.lock().await.remove(&sid);
            let _ = app.emit(
                "terminal-status",
                TerminalStatusEvent {
                    session_id: sid,
                    status: "disconnected".into(),
                    message: Some("SSH session closed.".into()),
                },
            );
        });

        Ok(())
    }

    pub async fn write(&self, session_id: &str, data: &str) -> AppResult<()> {
        let map = self.sessions.lock().await;
        let tx = map
            .get(session_id)
            .ok_or_else(|| CloudLabError::Ssh("Terminal session is not connected.".into()))?;
        tx.send(TerminalControl::Input(data.as_bytes().to_vec()))
            .map_err(|_| CloudLabError::Ssh("Terminal session closed.".into()))
    }

    pub async fn resize(&self, session_id: &str, cols: u32, rows: u32) -> AppResult<()> {
        let map = self.sessions.lock().await;
        if let Some(tx) = map.get(session_id) {
            let _ = tx.send(TerminalControl::Resize { cols, rows });
        }
        Ok(())
    }

    pub async fn close(&self, session_id: &str) {
        if let Some(tx) = self.sessions.lock().await.remove(session_id) {
            let _ = tx.send(TerminalControl::Close);
        }
    }
}
