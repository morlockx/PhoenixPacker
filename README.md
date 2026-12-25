# Phoenix Packer

A portable Discord Phoenix installer for 64-bit Windows 10 and 11, written in Rust. It's a single `.exe` with nothing else to install.

> This is a modified client and is not affiliated with Discord. Modified clients go against Discord's Terms of Service, so use it at your own risk.

## What it does

1. Downloads the latest build from Discord's servers and verifies its SHA-256.
2. Patches the executable, with or without Experiments.
3. Installs it to `%LOCALAPPDATA%\discordphoenix`.
4. Creates Desktop and Start menu shortcuts, and asks Windows to pin it to the taskbar where supported.

The same program updates and uninstalls it.

## Usage

Download `PhoenixPacker.exe` from the [latest release](../../releases/latest), open it, choose your options and click **Inject**.

The `.exe` isn't signed, so Windows SmartScreen may show a warning. If you'd rather not trust the binary, build it yourself.

## Build from source

You need [Rust](https://rustup.rs) 1.95 or newer and the Visual Studio C++ build tools.

```sh
cargo build --release
```

The result is `target\release\PhoenixPacker.exe`. To run the tests:

```sh
cargo test
```

## Code overview

| File | Contents |
| --- | --- |
| `src/main.rs` | Entry point |
| `src/app.rs` | Window (egui) |
| `src/installer.rs` | Install, update and uninstall |
| `src/download.rs` | WinHTTP download, resume and SHA-256 check |
| `src/unpack.rs` | Package extraction (tar + Brotli) |
| `src/shell.rs` | Shortcuts and taskbar |
| `src/patch/pe.rs` | Windows executable parser |
| `src/patch/access.rs` | Phoenix access patch |
| `src/patch/experiments.rs` | Experiments patch |
| `tests/` | Checks the patch against the original patcher's output |

## If it stops working

The patch finds the access gates by name, and the `EXPERIMENTS` list in `src/patch/access.rs` runs until March 2027. If Discord changes them, check what was updated in DiscordPhoenixPatcher and add the new names.

## Credits

The patch is ported from [DiscordPhoenixPatcher](https://github.com/Vendicated/DiscordPhoenixPatcher) by Vendicated.
