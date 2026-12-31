#!/bin/sh
# Builds the box's program on a Raspberry Pi and starts it now and at every boot. Safe to run
# again after an update. Needs Raspberry Pi OS Lite (64-bit) and Rust from https://rustup.rs.
set -eu
cd "$(dirname "$0")/.."

[ "$(uname -m)" = aarch64 ] || { echo "This needs a 64-bit Raspberry Pi OS." >&2; exit 1; }
[ "$(id -u)" != 0 ] || { echo "Run this as yourself, not with sudo. It asks when it needs to." >&2; exit 1; }
command -v cargo >/dev/null || { echo "Install Rust first: https://rustup.rs" >&2; exit 1; }

sudo apt-get update
sudo apt-get install -y build-essential pkg-config libasound2-dev \
    bluez bluez-alsa-utils libasound2-plugin-bluez
rustup target add wasm32-unknown-unknown
cargo run -p ui -- --build
cargo build --release -p host

id nam-box >/dev/null 2>&1 || sudo useradd --system --no-create-home --shell /usr/sbin/nologin nam-box
sudo systemctl stop nam-box 2>/dev/null || true
sudo install -D -t /opt/nam-box target/release/nam-host
sudo install -m 644 -t /opt/nam-box target/nam-box.html
sudo install -m 644 -t /etc/systemd/system host/nam-box.service
sudo rfkill unblock bluetooth || true
sudo systemctl daemon-reload
sudo systemctl enable --now nam-box
echo "Done. On your phone, open http://$(hostname).local or http://$(hostname -I | cut -d' ' -f1)"
