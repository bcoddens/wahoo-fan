use anyhow::{Context, Result, anyhow, bail};
use std::io::ErrorKind;
use std::os::unix::fs::FileTypeExt;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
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

/// Binds the daemon socket, replacing a stale one left by a killed daemon.
/// Refuses to touch a live daemon's socket or a file that is not a socket.
async fn bind_socket(path: &Path) -> Result<UnixListener> {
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
    UnixListener::bind(path).context("bind unix socket")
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

/// Handles one client connection. Returns `true` if the daemon should stop.
async fn handle_client(mut stream: tokio::net::UnixStream, fan: &mut Fan) -> Result<bool> {
    let (reader, mut writer) = stream.split();
    let mut reader = BufReader::new(reader);
    let mut buf = String::new();

    loop {
        buf.clear();
        let n = reader.read_line(&mut buf).await?;
        if n == 0 {
            break; // client disconnected
        }

        let command = buf.trim();
        if command.is_empty() {
            continue;
        }

        let result = match command {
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
                let _ = writer.write_all(reply.as_bytes()).await;
                return Ok(true);
            }
            _ => {
                let _ = writer
                    .write_all(format!("error: unknown command '{command}'\n").as_bytes())
                    .await;
                continue;
            }
        };

        match result {
            Ok(()) => {
                let _ = writer.write_all(b"ok\n").await;
                if command == "off" {
                    return Ok(true);
                }
            }
            Err(err) => {
                let _ = writer
                    .write_all(format!("error: {err:#}\n").as_bytes())
                    .await;
            }
        }
    }

    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("wf-{}-{name}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    #[tokio::test]
    async fn bind_replaces_stale_socket_but_not_live_one() {
        let path = temp_path("live");
        let listener = bind_socket(&path).await.unwrap();
        assert!(bind_socket(&path).await.is_err());
        drop(listener);
        assert!(bind_socket(&path).await.is_ok());
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn bind_leaves_regular_files_alone() {
        let path = temp_path("file");
        std::fs::write(&path, "keep").unwrap();
        assert!(bind_socket(&path).await.is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "keep");
        std::fs::remove_file(path).unwrap();
    }
}
