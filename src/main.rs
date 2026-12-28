use anyhow::{Context, Result};
use clap::{Parser, Subcommand, ValueEnum};
use dotenvy::dotenv;
use std::path::PathBuf;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use wahoo_fan::daemon::{SOCKET_PATH, run_daemon};
use wahoo_fan::fan::Fan;

#[derive(Parser)]
struct Cli {
    /// Bluetooth address of the fan (e.g. AA:BB:CC:DD:EE:FF).
    /// Defaults to the WAHOO_FAN_ADDRESS environment variable, which you can
    /// set in a local .env file (see .env.example).
    #[arg(long)]
    address: Option<String>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run one or more commands on a single connection, then disconnect.
    /// All commands run on the same BLE connection, so only the first pays
    /// the ~10s GATT discovery cost.
    #[command(name = "run")]
    Run {
        #[arg(value_name = "COMMAND", value_enum)]
        commands: Vec<CommandAction>,
    },
    /// Start a long-lived daemon that keeps the BLE connection open.
    /// Clients connect to /tmp/wahoo-fan.sock and send one command per line.
    Daemon,
    /// Send commands to a running daemon via the UNIX socket.
    Send {
        #[arg(value_name = "COMMAND", value_enum)]
        commands: Vec<CommandAction>,
        /// Path to the daemon's UNIX socket.
        #[arg(long, default_value = SOCKET_PATH)]
        socket: PathBuf,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
#[value(rename_all = "kebab-case")]
enum CommandAction {
    /// Power the fan on
    On,
    /// Power the fan off
    Off,
    /// Increase fan speed
    SpeedUp,
    /// Decrease fan speed
    SpeedDown,
}

impl CommandAction {
    fn as_str(self) -> &'static str {
        match self {
            CommandAction::On => "on",
            CommandAction::Off => "off",
            CommandAction::SpeedUp => "speed-up",
            CommandAction::SpeedDown => "speed-down",
        }
    }
}

async fn run_commands(address: &str, commands: &[CommandAction]) -> Result<()> {
    let mut fan = Fan::connect(address).await?;
    let mut result = Ok(());
    for cmd in commands {
        let ok = match cmd {
            CommandAction::On => fan.power_on().await.is_ok(),
            CommandAction::Off => fan.power_off().await.is_ok(),
            CommandAction::SpeedUp => fan.speed_up().await.is_ok(),
            CommandAction::SpeedDown => fan.speed_down().await.is_ok(),
        };
        if !ok && result.is_ok() {
            result = Err(anyhow::anyhow!("command {cmd:?} failed"));
        }
        eprintln!("run: {} -> {ok}", cmd.as_str());
    }
    let disconnected = fan.disconnect().await;
    result?;
    disconnected
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenv().ok();
    let cli = Cli::parse();

    match cli.command {
        Command::Run { commands } => {
            let address = cli
                .address
                .or_else(|| std::env::var("WAHOO_FAN_ADDRESS").ok())
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "no Bluetooth address provided: pass --address or set WAHOO_FAN_ADDRESS (see .env.example)"
                    )
                })?;
            run_commands(&address, &commands).await
        }
        Command::Daemon => {
            let address = cli
                .address
                .or_else(|| std::env::var("WAHOO_FAN_ADDRESS").ok())
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "no Bluetooth address provided: pass --address or set WAHOO_FAN_ADDRESS (see .env.example)"
                    )
                })?;
            run_daemon(address).await
        }
        Command::Send { commands, socket } => {
            let mut stream = UnixStream::connect(&socket)
                .await
                .with_context(|| format!("connect to daemon socket {socket:?}"))?;
            let (reader, mut writer) = stream.split();
            let mut reader = BufReader::new(reader);

            for cmd in &commands {
                let line = format!("{}\n", cmd.as_str());
                writer.write_all(line.as_bytes()).await?;
                writer.flush().await?;

                let mut response = String::new();
                reader
                    .read_line(&mut response)
                    .await
                    .context("read daemon response")?;
                print!("{response}");
                if response.trim() == "disconnected" || response.trim().starts_with("error") {
                    break;
                }
            }
            Ok(())
        }
    }
}
