use anyhow::{Context, Result};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixListener;
use tokio_stream::{StreamExt, wrappers::UnixListenerStream};

use crate::fan::Fan;

pub const SOCKET_PATH: &str = "/tmp/wahoo-fan.sock";

/// Runs a long-lived daemon that keeps one BLE connection open to the fan.
/// Clients connect to the UNIX socket and send one command per line:
/// `on`, `off`, `speed-up`, `speed-down`, `disconnect`.
/// Replies are `ok` or `error: ...` per line.
pub async fn run_daemon(address: String) -> Result<()> {
    let _ = std::fs::remove_file(SOCKET_PATH);

    let mut fan = Fan::connect(&address).await?;
    eprintln!("daemon: connected to fan at {address}");

    let listener = UnixListener::bind(SOCKET_PATH).context("bind unix socket")?;
    eprintln!("daemon: listening on {SOCKET_PATH}");

    let mut incoming = UnixListenerStream::new(listener);

    while let Some(Ok(stream)) = incoming.next().await {
        let should_stop = handle_client(stream, &mut fan).await?;
        if should_stop {
            break;
        }
    }

    let _ = fan.disconnect().await;
    let _ = std::fs::remove_file(SOCKET_PATH);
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
                fan.disconnect().await?;
                let _ = writer.write_all(b"disconnected\n").await;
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
                let _ = writer.write_all(format!("error: {err}\n").as_bytes()).await;
            }
        }
    }

    Ok(false)
}
