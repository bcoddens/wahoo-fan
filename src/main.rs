use anyhow::{Context, Result, anyhow, bail};
use clap::{Parser, Subcommand, ValueEnum};
use dotenvy::dotenv;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use wahoo_fan::daemon::{default_socket_path, run_daemon};
use wahoo_fan::fan::Fan;

#[derive(Parser)]
#[command(version)]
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
        #[arg(value_name = "COMMAND", value_enum, required = true)]
        commands: Vec<CommandAction>,
    },
    /// Start a long-lived daemon that keeps the BLE connection open.
    /// Clients connect to its UNIX socket and send one command per line.
    Daemon {
        /// Socket path [default: $XDG_RUNTIME_DIR/wahoo-fan.sock]
        #[arg(long)]
        socket: Option<PathBuf>,
    },
    /// Send commands to a running daemon via the UNIX socket.
    Send {
        #[arg(value_name = "COMMAND", value_enum, required = true)]
        commands: Vec<CommandAction>,
        /// Socket path [default: $XDG_RUNTIME_DIR/wahoo-fan.sock]
        #[arg(long)]
        socket: Option<PathBuf>,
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
        let outcome = match cmd {
            CommandAction::On => fan.power_on().await,
            CommandAction::Off => fan.power_off().await,
            CommandAction::SpeedUp => fan.speed_up().await,
            CommandAction::SpeedDown => fan.speed_down().await,
        };
        match outcome {
            Ok(()) => eprintln!("run: {} -> ok", cmd.as_str()),
            Err(err) => {
                eprintln!("run: {} -> error: {err:#}", cmd.as_str());
                if result.is_ok() {
                    result = Err(err.context(format!("command {} failed", cmd.as_str())));
                }
            }
        }
    }
    let disconnected = fan.disconnect().await;
    result?;
    disconnected
}

fn fan_address(flag: Option<String>) -> Result<String> {
    flag.or_else(|| std::env::var("WAHOO_FAN_ADDRESS").ok())
        .ok_or_else(|| {
            anyhow!(
                "no Bluetooth address provided: pass --address or set WAHOO_FAN_ADDRESS (see .env.example)"
            )
        })
}

async fn send_commands(socket: &Path, commands: &[CommandAction]) -> Result<()> {
    let mut stream = UnixStream::connect(socket)
        .await
        .with_context(|| format!("connect to daemon socket {socket:?}"))?;
    let (reader, mut writer) = stream.split();
    let mut reader = BufReader::new(reader);

    for cmd in commands {
        let line = format!("{}\n", cmd.as_str());
        writer.write_all(line.as_bytes()).await?;
        writer.flush().await?;

        let mut response = String::new();
        let read = reader
            .read_line(&mut response)
            .await
            .context("read daemon response")?;
        if read == 0 {
            bail!(
                "daemon closed the connection before replying to {}",
                cmd.as_str()
            );
        }
        let response = response.trim();
        if let Some(reason) = response.strip_prefix("error: ") {
            bail!("{} failed: {reason}", cmd.as_str());
        }
        println!("{response}");
        if response == "disconnected" {
            break;
        }
    }
    Ok(())
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenv().ok();
    let cli = Cli::parse();

    match cli.command {
        Command::Run { commands } => run_commands(&fan_address(cli.address)?, &commands).await,
        Command::Daemon { socket } => {
            let socket = socket.map_or_else(default_socket_path, Ok)?;
            run_daemon(fan_address(cli.address)?, &socket).await
        }
        Command::Send { commands, socket } => {
            let socket = socket.map_or_else(default_socket_path, Ok)?;
            send_commands(&socket, &commands).await
        }
    }
}
