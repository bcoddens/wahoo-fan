# wahoo-fan

Control a Wahoo KICKR Headwind fan from the Linux command line over Bluetooth
Low Energy: switch it on and off and change its speed.

This is an unofficial project, not affiliated with or endorsed by Wahoo Fitness.

This project is vibe coded: most of the code was written by an AI coding agent,
with me directing it and testing the result against my own fan. Review it
yourself before relying on it.

## Requirements

- Linux with BlueZ, with `bluetoothd` running
- A Bluetooth adapter
- Rust 1.85 or newer
- A C compiler, `pkg-config` and the D-Bus development files to build

## Install

### 1. System packages

Ubuntu and Debian:

```sh
sudo apt-get update
sudo apt-get install bluez build-essential pkg-config libdbus-1-dev git curl
sudo systemctl enable --now bluetooth
```

Gentoo:

```sh
sudo emerge net-wireless/bluez sys-apps/dbus virtual/pkgconfig dev-vcs/git
sudo rc-update add bluetooth default && sudo rc-service bluetooth start  # OpenRC
sudo systemctl enable --now bluetooth                                    # systemd
```

On other distributions, install the equivalent packages.

### 2. Rust

The Rust packaged by your distribution may be older than 1.99. Check with
`cargo --version`. If it is missing or too old, install Rust with
[rustup](https://rustup.rs):

```sh
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
. "$HOME/.cargo/env"
```

### 3. Build and install

```sh
git clone https://github.com/bcoddens/wahoo-fan.git
cd wahoo-fan
cargo install --locked --path .
```

This puts `wahoo-fan` in `~/.cargo/bin`. If your shell can't find it, add that
directory to your `PATH`, for example in your shell profile:

```sh
export PATH="$HOME/.cargo/bin:$PATH"
```

Check the installation with `wahoo-fan --version`.

## Set up your fan

1. Power the fan and disconnect other apps from it (phone, Zwift, bike
   computer). It accepts one connection at a time.
2. Find its address. It shows up with a name like `HEADWIND 1234`:

   ```sh
   bluetoothctl --timeout 15 scan on
   ```

3. Tell `wahoo-fan` the address, for example in your shell profile:

   ```sh
   export WAHOO_FAN_ADDRESS=AA:BB:CC:DD:EE:FF
   ```

   Alternatively, copy `.env.example` to `.env` and fill in the address. A
   `.env` file is only found when you run the command from its directory or
   below. You can also pass `--address` before the subcommand:

   ```sh
   wahoo-fan --address AA:BB:CC:DD:EE:FF run on
   ```

## Commands

| Command      | Effect                                                    |
| ------------ | --------------------------------------------------------- |
| `on`         | Switch on. A stopped fan starts at 25%.                   |
| `off`        | Switch off.                                               |
| `speed-up`   | Go up 25%, to at most 100%.                               |
| `speed-down` | Go down 25%. From 25% this stops the fan.                 |

There are two ways to send them.

## One-off: `run`

`run` connects, executes the commands in order, and disconnects:

```sh
wahoo-fan run on
wahoo-fan run speed-up speed-up
wahoo-fan run off
```

Connecting takes several seconds, so put several commands in one `run` rather
than calling it repeatedly. If a command fails, the rest still run and the exit
code is non-zero.

## Repeated use: `daemon` and `send`

The daemon keeps the connection open, so each command takes about a second.

In one terminal:

```sh
wahoo-fan daemon
```

Wait for `daemon: connected to fan`, then in another terminal:

```sh
wahoo-fan send on
wahoo-fan send speed-up
wahoo-fan send off
```

- `send off` switches the fan off and stops the daemon.
- While the daemon runs, no other device can connect to the fan.
- `send` stops at the first failed command and exits non-zero.
- `send` does not need the fan's address.

### The daemon socket

`daemon` and `send` talk through a UNIX socket. By default it is
`$XDG_RUNTIME_DIR/wahoo-fan.sock`, and you don't need to configure anything.
Desktop and login sessions usually set `XDG_RUNTIME_DIR`; some SSH sessions,
cron jobs and minimal systems do not. Check with:

```sh
echo "$XDG_RUNTIME_DIR"
```

If it prints nothing, you get `XDG_RUNTIME_DIR is not set: pass --socket`.
In that case, choose a socket path yourself. The daemon only accepts a directory
that nobody else can access (mode `700`). Don't put the socket directly in your
home directory: many distributions let other users or your group read it, and
the daemon then refuses to start. Create a private directory instead and start
the daemon with a socket in it:

```sh
install -d -m 700 "$HOME/.local/run/wahoo-fan"
wahoo-fan daemon --socket "$HOME/.local/run/wahoo-fan/fan.sock"
```

Then use the same path in another terminal:

```sh
wahoo-fan send --socket "$HOME/.local/run/wahoo-fan/fan.sock" on
```

The daemon serves one client at a time. It disconnects a client that sends no
command for 30 seconds, stays connected for more than 2 minutes, does not read
its replies, or sends a line longer than 64 bytes.

## Troubleshooting

| Message                                   | What to check                                                  |
| ----------------------------------------- | -------------------------------------------------------------- |
| `org.bluez was not provided`              | `bluetoothd` is not running. Start your Bluetooth service.     |
| `no Bluetooth address provided`           | Set `WAHOO_FAN_ADDRESS` or pass `--address`.                   |
| Cannot find or connect to the fan         | The fan is powered, in range, and no other device is connected.|
| `connect to daemon socket`                | The daemon is not running, or uses a different `--socket`.     |
| `a daemon is already listening`           | Use `send`, or stop the running daemon with `send off`.        |
| `... is accessible to other users`        | Use a private directory, see [The daemon socket](#the-daemon-socket). Do not change the permissions of `/tmp`. |

## Credits

The command bytes come from
[octopusx/bluewind](https://github.com/octopusx/bluewind), an earlier
open-source reverse engineering of the Headwind.

## License

MIT, see [LICENSE](LICENSE).
