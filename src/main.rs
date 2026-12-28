use anyhow::Result;
use clap::{Parser, Subcommand};
use dotenvy::dotenv;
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
    /// Power the fan on
    On,
    /// Power the fan off
    Off,
    /// Increase fan speed
    SpeedUp,
    /// Decrease fan speed
    SpeedDown,
}

#[tokio::main]
async fn main() -> Result<()> {
    dotenv().ok();
    let cli = Cli::parse();
    let address = cli
        .address
        .or_else(|| std::env::var("WAHOO_FAN_ADDRESS").ok())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "no Bluetooth address provided: pass --address or set WAHOO_FAN_ADDRESS (see .env.example)"
            )
        })?;
    let mut fan = Fan::connect(&address).await?;
    let result = match cli.command {
        Command::On => fan.power_on().await,
        Command::Off => fan.power_off().await,
        Command::SpeedUp => fan.speed_up().await,
        Command::SpeedDown => fan.speed_down().await,
    };
    // Always release the link, even if the command failed; report the
    // command's error first since it's the more useful one.
    let disconnected = fan.disconnect().await;
    result?;
    disconnected
}
