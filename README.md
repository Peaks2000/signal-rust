# Signal Rust

Signal Rust is an unofficial Linux desktop client for Signal. The application, interface, and service client compile from Rust and use GTK4 for native widgets and SQLCipher for the local profile.

## Run

Run `signal-rust` on Linux with GTK 4.10 or newer. Create or unlock the encrypted profile, then generate a QR code for a new profile. On your phone, go to **Signal → Settings → Linked devices → Link New Device** and scan the code.

Signal Rust keeps the existing profile at `$XDG_DATA_HOME/signal-native`, which defaults to `~/.local/share/signal-native`. This lets existing installations use the same passphrase and device identity after the rename. Quit the previous client before opening this profile in Signal Rust. To revoke access, remove the device from **Linked devices** on your phone.

Signal Rust refreshes contacts from your linked Signal account when it opens. Use **Sync contacts** in the chat window header to refresh again. This uses Signal’s encrypted Storage Service and imports contacts that your Signal account makes available to linked devices.

Press Enter to send and Shift+Enter for a line break. Use Ctrl+N to start a chat and Ctrl+F to search. Files up to 25 MiB can be sent or saved manually. Saved attachments are ordinary files in the chosen destination.

## Build and install

You need Rust 1.100 or newer, Git, GTK 4.10 or newer with development headers, a C/C++ toolchain, Clang/libclang, CMake, pkg-config, OpenSSL development headers, and Protocol Buffers’ `protoc`.

```sh
cargo test --release --locked
cargo build --release --locked
./target/release/signal-rust --version
```

For a user-local GNOME launcher, install the binary, desktop entry, and icon. The executable directory must be on the desktop session’s `PATH`.

```sh
install -Dm755 target/release/signal-rust "$HOME/.local/bin/signal-rust"
install -Dm644 packaging/io.github.Peaks2000.SignalRust.desktop \
  "${XDG_DATA_HOME:-$HOME/.local/share}/applications/io.github.Peaks2000.SignalRust.desktop"
install -Dm644 assets/signal.png \
  "${XDG_DATA_HOME:-$HOME/.local/share}/icons/hicolor/256x256/apps/io.github.Peaks2000.SignalRust.png"
```

## Upstream updates

[UPSTREAM.toml](UPSTREAM.toml) records the stable Desktop source and the exact libsignal code compiled into this client. The app version follows the official Desktop reference with a `+rust.N` suffix for native revisions. Use `$update-signal-rust` in Codex to check current releases and apply relevant fixes with build and regression checks. The [workflow](.agents/skills/update-signal-rust/SKILL.md) is included in the repo.

The Desktop reference and bundled Signal logo come from [Signal Desktop v8.37.0](https://github.com/signalapp/Signal-Desktop/tree/v8.37.0). Protocol, provisioning, and network components come from [libsignal v0.109.3](https://github.com/signalapp/libsignal/tree/v0.109.3). This newer libsignal release removes identity-key material from specific untrusted-identity log messages. The [vendored Presage](https://github.com/whisperfish/presage/tree/529da9b18d96e3b7880bf66db45fa460d546dde3) and [service adapter](https://github.com/whisperfish/libsignal-service-rs/tree/bd40cb49a66c770c27f9f41fd3df029d068de025) provide linked-device operation and encrypted storage.

The project is licensed under [AGPL-3.0-only](LICENSE). Signal’s logo identifies the service. Signal Rust is independently maintained.

## Current coverage

The client has direct and group messaging, Note to Self, local conversation filtering, contact lookup, and a recent-message timeline. Calls, phone-history transfer, official Desktop data import, safety-number management, and full handling of disappearing messages, reactions, stickers, and stories remain outside this release. Timed and view-once message contents are excluded from local storage. Contacts sync preserves existing recipient identity pins when a record supplies a different key. For background on the initial security review, see [Security review](SECURITY-REVIEW.md).
