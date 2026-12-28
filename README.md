# wahoo-fan

CLI tool to control a Wahoo (Headwind) smart fan over Bluetooth Low Energy.

Turn the fan on/off and step the speed up/down in 25% increments. `on` starts
a stopped fan at 25%. Each invocation connects to the fan, runs one or more
commands on that single connection, then disconnects so the fan stays free for
other devices. Pass multiple commands to run them faster — only the first pays
the ~10s GATT discovery cost.

The GATT command layout was reverse-engineered from the Wahoo Headwind fan;
credit goes to [octopusx/bluewind](https://github.com/octopusx/bluewind) for
the original protocol documentation.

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

Then run one or more commands:

```sh
cargo run --release -- on
cargo run --release -- off
cargo run --release -- speed-up
cargo run --release -- speed-down
```

Pass several commands to run them on a single connection — only the first one
pays the ~10s Bluetooth GATT discovery cost:

```sh
cargo run --release -- on speed-up speed-up speed-down off
```

You can also override the address on the command line:

```sh
cargo run --release -- --address AA:BB:CC:DD:EE:FF on speed-up
```

## License

MIT
