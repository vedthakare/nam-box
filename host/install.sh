#!/bin/sh
# Builds the box's program on a Raspberry Pi and starts it now and at every boot. Safe to run
# again after an update. Needs Raspberry Pi OS Lite (64-bit) and Rust from https://rustup.rs.
set -eu
cd "$(dirname "$0")/.."

[ "$(uname -m)" = aarch64 ] || { echo "This needs a 64-bit Raspberry Pi OS." >&2; exit 1; }
[ "$(id -u)" != 0 ] || { echo "Run this as yourself, not with sudo. It asks when it needs to." >&2; exit 1; }
command -v cargo >/dev/null || { echo "Install Rust first: https://rustup.rs" >&2; exit 1; }

raspi-config nonint get_wifi_country >/dev/null || {
    echo "The Pi needs to know which country's Wi-Fi rules to follow. For the US, run:" >&2
    echo "    sudo raspi-config nonint do_wifi_country US" >&2
    echo "then run this again." >&2
    exit 1
}

sudo apt-get update
sudo apt-get install -y build-essential pkg-config libasound2-dev \
    bluez bluez-alsa-utils libasound2-plugin-bluez \
    network-manager dnsmasq-base nftables qrencode curl jq usbmuxd
rustup target add wasm32-unknown-unknown
cargo run -p ui -- --build
cargo build --release -p host

# Keep the ready-made amps here, so that nobody needs the internet to play.
mkdir -p target/amps
jq -r '.files as $files | .amps[] | .key + " " + $files + (.file | @uri)' ui/web/amps.json |
    while read -r key url; do
        echo "Fetching amp: $key"
        curl -fsS --retry 3 -o target/amps/new "$url"
        jq -e .weights target/amps/new >/dev/null
        mv target/amps/new "target/amps/$key.json"
    done

id nam-box >/dev/null 2>&1 || sudo useradd --system --no-create-home --shell /usr/sbin/nologin nam-box
sudo systemctl stop nam-box 2>/dev/null || true
sudo install -D -t /opt/nam-box target/release/nam-host
sudo install -m 644 -t /opt/nam-box target/nam-box.html
sudo install -m 644 -D -t /opt/nam-box/amps target/amps/*.json
sudo install host/wifi.sh /usr/local/bin/nam-box-wifi
sudo install -m 644 -t /etc/systemd/system host/nam-box.service
# Ask the box, rather than refuse, when a phone that was removed wants to pair again.
sudo sed -i 's/^#* *JustWorksRepairing *=.*/JustWorksRepairing = confirm/' /etc/bluetooth/main.conf
# Talk to the app on an iPhone on a cable, instead of using the phone as a network card.
echo "blacklist ipheth" | sudo tee /etc/modprobe.d/nam-box.conf >/dev/null
sudo modprobe -r ipheth || true
sudo rfkill unblock bluetooth || true
sudo systemctl restart bluetooth
sudo systemctl daemon-reload
sudo systemctl enable --now nam-box
sudo nam-box-wifi setup

echo
nam-box-wifi
echo
echo "Done. The box starts this network and the amp every time it is switched on."
echo "Write the name and password on the box. To see them again, run nam-box-wifi."
case "$(nmcli -g GENERAL.CONNECTION device show wlan0)" in
nam-box | nam-box-2g) ;;
*)
    echo "Until you restart it, the box is at http://$(hostname -I | cut -d' ' -f1)"
    echo "To start its own network now, run: sudo reboot"
    ;;
esac
