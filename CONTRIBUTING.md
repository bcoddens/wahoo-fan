# Contributing

Bug reports and pull requests are welcome. This is a hobby project, so replies
may take a while.

## Reporting a bug

Please include:

- your Linux distribution and BlueZ version (`bluetoothctl --version`)
- `wahoo-fan --version`, or the commit you built
- the command you ran and its full output
- your fan model, and its firmware version if you know it

Redact your fan's Bluetooth address.

## Building

Install the packages listed in the [README](README.md#install).
`rust-toolchain.toml` selects the Rust version.

## Before opening a pull request

CI runs these, so run them first:

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
```

The tests don't need a fan, so they don't prove that Bluetooth control works.
If you change the BLE or daemon code, try it on a real fan if you can:

```sh
wahoo-fan run on speed-up speed-down off
```

Say in the pull request whether you tested on hardware.

## Guidelines

- Keep each pull request to one change.
- Open an issue before starting a large feature.
- Update the README if behaviour changes, and add user-visible changes to
  `CHANGELOG.md`.
- AI-assisted contributions are fine. You're responsible for reviewing and
  testing what you submit.

## License

Contributions are licensed under the [MIT License](LICENSE).
