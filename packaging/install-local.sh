#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
set -eu

if [ "$#" -gt 1 ]; then
    printf '%s\n' 'Usage: packaging/install-local.sh [path/to/signal-rust]' >&2
    exit 2
fi

project_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
binary=${1:-"$project_dir/target/release/signal-rust"}
if [ ! -f "$binary" ] || [ ! -x "$binary" ]; then
    printf 'Executable not found: %s\n' "$binary" >&2
    exit 1
fi
if ! command -v desktop-file-install >/dev/null 2>&1; then
    printf '%s\n' 'Install desktop-file-utils to register the GNOME launcher.' >&2
    exit 1
fi

app_id=io.github.Peaks2000.SignalRust
data_dir=${XDG_DATA_HOME:-"$HOME/.local/share"}
theme_dir="$data_dir/icons/hicolor"
icon="$theme_dir/256x256/apps/$app_id.png"

install -Dm755 "$binary" "$HOME/.local/bin/signal-rust"
install -Dm644 "$project_dir/assets/signal.png" "$icon"
install -Dm644 "$project_dir/assets/signal-64.png" "$theme_dir/64x64/apps/$app_id.png"
mkdir -p "$data_dir/applications"

# An absolute icon lets GNOME resolve the launcher immediately, even with a stale icon theme cache.
desktop-file-install --dir="$data_dir/applications" --set-icon="$icon" \
    "$project_dir/packaging/$app_id.desktop"
