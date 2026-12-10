---
name: update-signal-rust
description: Update Peaks2000/signal-rust from official Signal Desktop releases and libsignal security fixes. Use for release alignment, relevant upstream patches, and dependency refreshes in this native Rust client.
---

# Update Signal Rust

Work in the authorized checkout of `Peaks2000/signal-rust`. Its root contains `UPSTREAM.toml` and a Cargo package named `signal-rust`. Preserve existing changes. If an update needs isolation, use a branch or temporary checkout and integrate the validated changes into the intended local branch.

Run `python3 <skill-directory>/scripts/check-upstream.py --project <checkout>` to compare the stable Desktop release, the current libsignal release, official public advisories, and the checkout’s pins. Python 3.11+ and Git are needed only for maintenance. If an advisory feed is unavailable, check the official [Desktop advisories](https://github.com/signalapp/Signal-Desktop/security/advisories) or [libsignal advisories](https://github.com/signalapp/libsignal/security/advisories) before drawing a conclusion.

## Apply the update

1. Fetch the exact official tag or upstream fix commit. Inspect release and advisory scope, then compare the new code with the baseline in `UPSTREAM.toml`. Use the stable Desktop release by default. A requested beta or explicit tag takes precedence. Use Desktop’s tagged `package.json` to identify the libraries that shipped with it.
2. Apply each relevant fix through the corresponding native component. For libsignal, update the Signal pins in `vendor/libsignal-service/Cargo.toml` together, resolve `Cargo.lock`, and check their API and certificate compatibility. Keep an already-applied security fix when Desktop ships an older library. Record the newer Rust pin and the reason in `UPSTREAM.toml`. For Desktop TypeScript fixes affecting the native client, carry the behavior into the Rust handler and add a focused regression check. A fix limited to Electron or an absent feature can be marked inapplicable after checking the native path.
3. Keep the local protections when refreshing vendored Presage and the service adapter. They include official provisioning crypto, checks on changed identity pins, bounded attachment reads, exclusion of timed and view-once content from storage, and encrypted contact sync. Preserve the disk format and the existing `signal-native` profile location. Do not open the user's live profile during testing.
4. Confirm the update with `cargo fmt --check`, `cargo test --release --locked`, `cargo build --release --locked`, and `signal-rust --version`. Test the affected flow with an isolated profile when it reaches provisioning, storage, messaging, or sync. For security fixes, validate the defensive behavior without constructing attack payloads. A real Signal account is required to claim successful live messaging or contact sync.
5. Integrate passing changes into the local checkout and update `UPSTREAM.toml` only for revisions actually carried or verified. Match the Cargo version to the tracked Desktop tag and use `+rust.N` for native revisions of that version. If validation fails, leave the last working build available and report the failing check. State which upstream patch and commit were applied, any intentional dependency difference, and any unverified behavior. Publishing a release or pushing/merging on GitHub follows the user's authorization for that run.
