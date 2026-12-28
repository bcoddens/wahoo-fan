# wahoo-fan

CLI tool to control a Wahoo (Headwind) smart fan over Bluetooth Low Energy.

Turn the fan on/off and step the speed up/down in 25% increments. `on` starts
a stopped fan at 25%. Each command scans for the fan, connects, and
disconnects afterwards so the fan stays free for other devices. The GATT
command layout was reverse-engineered from the Wahoo Headwind fan; credit goes
to [octopusx/bluewind](https://github.com/octopusx/bluewind) for the original
protocol documentation.

## Prerequisites

- **bluez** with `bluetoothd` running (the `bluetoothd` feature of the `bluer`
  crate talks to D-Bus)
- Rust 1.99+ (edition 2024)

## Build

```sh
cargo build --release
```

## Usage

First find your fan's Bluetooth address (e.g. with `bluetoothctl` or
`hcitool lescan`). The fan advertises as something like "HEADWIND XXXX".

Set your address in a local `.env` file (copy `.env.example` to `.env` and
fill in your address — `.env` is gitignored so it never gets committed):

```sh
cp .env.example .env
# edit .env, set WAHOO_FAN_ADDRESS=AA:BB:CC:DD:EE:FF
```

Then run:

```sh
cargo run --release -- on
cargo run --release -- off
cargo run --release -- speed-up
cargo run --release -- speed-down
```

You can also override the address on the command line:

```sh
cargo run --release -- --address AA:BB:CC:DD:EE:FF on
```

## License

MIT
