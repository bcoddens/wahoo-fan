use anyhow::{Context, Result, anyhow, bail};
use std::io::ErrorKind;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::time::{Instant, timeout};
use tokio_stream::{StreamExt, wrappers::UnixListenerStream};

use crate::fan::Fan;

/// `$XDG_RUNTIME_DIR/wahoo-fan.sock`. That directory is private to the user,
/// unlike `/tmp`, where another user could claim the path first.
pub fn default_socket_path() -> Result<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("wahoo-fan.sock"))
        .ok_or_else(|| anyhow!("XDG_RUNTIME_DIR is not set: pass --socket"))
}

/// How long a client may take to send its next command.
const CLIENT_COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
/// How long one client may hold the daemon, since clients are served in turn.
const CLIENT_SESSION_LIMIT: Duration = Duration::from_secs(120);
const CLIENT_REPLY_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_COMMAND_BYTES: usize = 64;

/// Binds the daemon socket in a directory inaccessible to other users,
/// replacing a stale socket left by a killed daemon.
async fn bind_socket(path: &Path) -> Result<UnixListener> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let parent_meta = std::fs::metadata(parent).context("inspect socket directory")?;
    if !parent_meta.is_dir() {
        bail!("{} is not a directory", parent.display());
    }
    if parent_meta.permissions().mode() & 0o077 != 0 {
        bail!(
            "socket directory {} is accessible to other users: choose a private directory (mode 700) with --socket",
            parent.display()
        );
    }

    match std::fs::symlink_metadata(path) {
        Ok(meta) if !meta.file_type().is_socket() => {
            bail!("{} exists and is not a socket", path.display())
        }
        Ok(_) => match UnixStream::connect(path).await {
            Ok(_) => bail!("a daemon is already listening on {}", path.display()),
            Err(err) if err.kind() == ErrorKind::ConnectionRefused => {
                std::fs::remove_file(path).context("remove stale socket")?;
            }
            Err(err) => return Err(err).context("check existing socket"),
        },
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => return Err(err).context("inspect socket path"),
    }
    let listener = UnixListener::bind(path).context("bind unix socket")?;
    if let Err(err) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)) {
        drop(listener);
        let _ = std::fs::remove_file(path);
        return Err(err).context("restrict daemon socket permissions");
    }
    Ok(listener)
}

/// Runs a long-lived daemon that keeps one BLE connection open to the fan.
/// Clients connect to the UNIX socket and send one command per line:
/// `on`, `off`, `speed-up`, `speed-down`, `disconnect`.
/// Replies are `ok` or `error: ...` per line.
pub async fn run_daemon(address: String, socket: &Path) -> Result<()> {
    // Bind first so a second daemon fails before it touches Bluetooth.
    let listener = bind_socket(socket).await?;
    let result = serve(&address, listener).await;
    let _ = std::fs::remove_file(socket);
    result
}

async fn serve(address: &str, listener: UnixListener) -> Result<()> {
    let mut fan = Fan::connect(address).await?;
    eprintln!("daemon: connected to fan at {address}");

    let mut incoming = UnixListenerStream::new(listener);

    while let Some(stream) = incoming.next().await {
        let stream = stream.context("accept client")?;
        match handle_client(stream, &mut fan).await {
            Ok(true) => break,
            Ok(false) => {}
            // One misbehaving client must not take the daemon down.
            Err(err) => eprintln!("daemon: client error: {err:#}"),
        }
    }

    fan.disconnect().await?;
    eprintln!("daemon: disconnected");
    Ok(())
}

/// Next non-blank command, or `None` if the client disconnected. Blank lines do
/// not extend the wait, and no command is accepted after `session_end`.
async fn next_command<R>(
    reader: &mut R,
    limit: Duration,
    session_end: Instant,
) -> Result<Option<String>>
where
    R: AsyncBufRead + Unpin,
{
    // Checked explicitly: `timeout` still accepts input that is already buffered.
    let remaining = session_end.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        bail!("client session time limit reached");
    }
    timeout(limit.min(remaining), async {
        while let Some(line) = read_line_bounded(reader).await? {
            let command = line.trim();
            if !command.is_empty() {
                return Ok(Some(command.to_string()));
            }
        }
        Ok(None)
    })
    .await
    .map_err(|_| anyhow!("timed out waiting for a client command"))?
}

/// Fails only if the client stalls. A client that closed without reading its
/// replies still gets the commands it already sent executed.
async fn send_reply<W>(writer: &mut W, reply: &str, limit: Duration) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    let _ = timeout(limit, writer.write_all(reply.as_bytes()))
        .await
        .map_err(|_| anyhow!("timed out sending a reply to the client"))?;
    Ok(())
}

/// Reads one line of at most `MAX_COMMAND_BYTES`, or `None` at end of input.
async fn read_line_bounded<R>(reader: &mut R) -> Result<Option<String>>
where
    R: AsyncBufRead + Unpin,
{
    let mut bytes = Vec::new();
    loop {
        let (chunk, consumed, complete) = {
            let available = reader.fill_buf().await?;
            if available.is_empty() {
                if bytes.is_empty() {
                    return Ok(None);
                }
                break;
            }
            let consumed = available
                .iter()
                .position(|byte| *byte == b'\n')
                .map_or(available.len(), |index| index + 1);
            if bytes.len() + consumed > MAX_COMMAND_BYTES {
                bail!("daemon command exceeds {MAX_COMMAND_BYTES} bytes");
            }
            (
                available[..consumed].to_vec(),
                consumed,
                available[..consumed].last() == Some(&b'\n'),
            )
        };
        reader.consume(consumed);
        bytes.extend_from_slice(&chunk);
        if complete {
            break;
        }
    }
    String::from_utf8(bytes)
        .map(Some)
        .context("daemon command is not valid UTF-8")
}

/// Handles one client connection. Returns `true` if the daemon should stop.
async fn handle_client(mut stream: tokio::net::UnixStream, fan: &mut Fan) -> Result<bool> {
    let (reader, mut writer) = stream.split();
    let mut reader = BufReader::new(reader);
    let session_end = Instant::now() + CLIENT_SESSION_LIMIT;

    while let Some(command) = next_command(&mut reader, CLIENT_COMMAND_TIMEOUT, session_end).await?
    {
        let result = match command.as_str() {
            "on" => fan.power_on().await,
            "off" => fan.power_off().await,
            "speed-up" => fan.speed_up().await,
            "speed-down" => fan.speed_down().await,
            "disconnect" => {
                // A failed disconnect still ends the daemon: the notification
                // task is already gone, so the connection is unusable.
                let reply = match fan.disconnect().await {
                    Ok(()) => "disconnected\n".to_string(),
                    Err(err) => format!("error: {err:#}\n"),
                };
                let _ = send_reply(&mut writer, &reply, CLIENT_REPLY_TIMEOUT).await;
                return Ok(true);
            }
            _ => {
                let reply = format!("error: unknown command '{command}'\n");
                send_reply(&mut writer, &reply, CLIENT_REPLY_TIMEOUT).await?;
                continue;
            }
        };

        match result {
            Ok(()) => {
                let sent = send_reply(&mut writer, "ok\n", CLIENT_REPLY_TIMEOUT).await;
                // The fan is off, so stop even if the client missed the reply.
                if command == "off" {
                    return Ok(true);
                }
                sent?;
            }
            Err(err) => {
                let reply = format!("error: {err:#}\n");
                send_reply(&mut writer, &reply, CLIENT_REPLY_TIMEOUT).await?;
            }
        }
    }

    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("wf-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        path
    }

    fn temp_path(name: &str) -> (PathBuf, PathBuf) {
        let dir = temp_dir(name);
        (dir.join("fan.sock"), dir)
    }

    #[tokio::test]
    async fn bind_replaces_stale_socket_but_not_live_one() {
        let (path, dir) = temp_path("live");
        let listener = bind_socket(&path).await.unwrap();
        assert_eq!(
            std::fs::symlink_metadata(&path)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert!(bind_socket(&path).await.is_err());
        drop(listener);
        assert!(bind_socket(&path).await.is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn bind_leaves_regular_files_alone() {
        let (path, dir) = temp_path("file");
        std::fs::write(&path, "keep").unwrap();
        assert!(bind_socket(&path).await.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "keep");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn bind_rejects_shared_socket_directory() {
        let (path, dir) = temp_path("shared");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(bind_socket(&path).await.is_err());
        assert!(!path.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn commands_are_bounded_and_skip_blank_lines() {
        let (mut client, server) = tokio::io::duplex(128);
        client.write_all(b"\n \nspeed-up\n").await.unwrap();
        let mut reader = BufReader::new(server);
        let limit = Duration::from_secs(1);
        let command = next_command(&mut reader, limit, Instant::now() + limit).await;
        assert_eq!(command.unwrap().as_deref(), Some("speed-up"));

        client
            .write_all(&[b'x'; MAX_COMMAND_BYTES + 1])
            .await
            .unwrap();
        let err = next_command(&mut reader, limit, Instant::now() + limit)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("exceeds"), "{err}");
    }

    #[tokio::test]
    async fn blank_lines_do_not_extend_the_command_timeout() {
        let (mut client, server) = tokio::io::duplex(128);
        let feeder = tokio::spawn(async move {
            while client.write_all(b"\n").await.is_ok() {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        });
        let mut reader = BufReader::new(server);
        let session_end = Instant::now() + Duration::from_secs(60);
        let result = timeout(
            Duration::from_secs(5),
            next_command(&mut reader, Duration::from_millis(50), session_end),
        )
        .await
        .expect("blank lines kept the client alive");
        assert!(result.unwrap_err().to_string().contains("timed out"));
        feeder.abort();
    }

    #[tokio::test]
    async fn session_limit_rejects_even_buffered_commands() {
        let (mut client, server) = tokio::io::duplex(128);
        client.write_all(b"on\n").await.unwrap();
        let mut reader = BufReader::new(server);
        let err = next_command(&mut reader, Duration::from_secs(1), Instant::now())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("session"), "{err}");
    }

    #[tokio::test]
    async fn reply_to_client_that_never_reads_times_out() {
        let (_client, mut server) = tokio::io::duplex(1);
        let err = send_reply(&mut server, "ok\n", Duration::from_millis(10))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("timed out"), "{err}");
    }

    #[tokio::test]
    async fn reply_to_closed_client_is_not_an_error() {
        let (client, mut server) = tokio::io::duplex(1);
        drop(client);
        assert!(
            send_reply(&mut server, "ok\n", Duration::from_secs(1))
                .await
                .is_ok()
        );
    }
}
