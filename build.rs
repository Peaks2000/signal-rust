// SPDX-License-Identifier: AGPL-3.0-only

fn main() {
    println!("cargo:rerun-if-changed=UPSTREAM.toml");
    let upstream: toml::Table =
        toml::from_str(include_str!("UPSTREAM.toml")).expect("UPSTREAM.toml is valid");
    let desktop = upstream["desktop"]["tag"].as_str().expect("Desktop tag");
    let libsignal = upstream["libsignal"]["tag"]
        .as_str()
        .expect("libsignal tag");
    let version = std::env::var("CARGO_PKG_VERSION").expect("Cargo package version");
    let version = version.split('+').next().expect("package version");
    assert_eq!(
        desktop.strip_prefix('v'),
        Some(version),
        "Cargo version must track the Desktop tag"
    );
    println!("cargo:rustc-env=SIGNAL_DESKTOP_TAG={desktop}");
    println!("cargo:rustc-env=LIBSIGNAL_TAG={libsignal}");
}
