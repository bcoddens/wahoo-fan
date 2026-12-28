# wahoo-fan

CLI tool to control a Wahoo (Headwind) smart fan over Bluetooth Low Energy.

Turn the fan on/off and step the speed up/down in 25% increments. `on` starts
a stopped fan at 25%. Each invocation connects to the fan, runs one or more
commands on that single connection, then disconnects so the fan stays free for
other devices. Pass multiple commands to run them faster — only the first pays
the ~10s GATT discovery cost.

For rapid successive commands (e.g. ramping through speeds), use **daemon
mode**: it keeps the BLE connection open, so each command takes ~1s instead of
~10-16s. The fan is tied to this box while the daemon runs — your phone app or
Zwift won't be able to connect until the daemon exits.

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
cargo run --release -- run on
cargo run --release -- run off
cargo run --release -- run speed-up
cargo run --release -- run speed-down
```

Pass several commands to run them on a single connection — only the first one
pays the ~10s Bluetooth GATT discovery cost:

```sh
cargo run --release -- run on speed-up speed-up speed-down off
```

You can also override the address on the command line:

```sh
cargo run --release -- --address AA:BB:CC:DD:EE:FF run on speed-up
```

### Daemon mode (fast repeated commands)

Start the daemon once — it connects to the fan and keeps the BLE link open:

```sh
cargo run --release -- daemon
```

Then send commands to it from another terminal — each one takes ~1s:

```sh
cargo run --release -- send speed-up
cargo run --release -- send speed-up
cargo run --release -- send off
```

The daemon exits after `off` or `disconnect`, releasing the fan for other devices.

## License

MIT
