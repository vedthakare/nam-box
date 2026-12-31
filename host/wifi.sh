#!/bin/sh
# The box's own Wi-Fi network, so that it works anywhere. install.sh puts this on the Pi as
# nam-box-wifi. NetworkManager starts the network at every power-up.
set -eu

SAVED=/etc/NetworkManager/system-connections
HELP="\
nam-box-wifi              show the name, password and code of the box's network
nam-box-wifi home         join a home Wi-Fi network the Pi already knows
nam-box-wifi home NAME    join this home Wi-Fi network, asking for its password
nam-box-wifi own          go back to the box's own network

The box uses one network at a time. After home Wi-Fi it goes back to its own network when
home Wi-Fi is lost or the box is next switched on."

random() { LC_ALL=C tr -dc a-hjkmnp-z2-9 </dev/urandom | head -c "$1"; }
detail() { sed -n "s/^$1=//p" "$SAVED/nam-box.nmconnection"; }

# The same network twice: at 5 GHz, clear of Bluetooth, and at 2.4 GHz in case that fails.
describe() { # id, priority, band, channel, name, password
    cat <<END
[connection]
id=$1
uuid=$(cat /proc/sys/kernel/random/uuid)
type=wifi
interface-name=wlan0
autoconnect-priority=$2
autoconnect-retries=1

[wifi]
mode=ap
ssid=$5
band=$3
channel=$4
powersave=2

# Plain WPA2. Phones fail to join a Pi that also offers the newer protections (pmf).
[wifi-security]
key-mgmt=wpa-psk
proto=rsn
pairwise=ccmp
group=ccmp
pmf=1
psk=$6

[ipv4]
method=shared
address1=10.42.0.1/24

[ipv6]
method=disabled
END
}

setup() {
    # Tell phones there is no way to the internet here, so that they keep using mobile data.
    mkdir -p /etc/NetworkManager/dnsmasq-shared.d
    printf '# No gateway and no name server.\ndhcp-option=3\ndhcp-option=6\n' \
        >/etc/NetworkManager/dnsmasq-shared.d/nam-box.conf
    [ ! -e "$SAVED/nam-box.nmconnection" ] || return 0
    name=nam-box-$(random 4)
    password=$(random 12)
    umask 077
    describe nam-box-2g 90 bg 6 "$name" "$password" >"$SAVED/nam-box-2g.nmconnection"
    describe nam-box 100 a 36 "$name" "$password" >"$SAVED/nam-box.nmconnection"
    nmcli connection load "$SAVED/nam-box-2g.nmconnection" "$SAVED/nam-box.nmconnection"
}

show() {
    [ -e "$SAVED/nam-box.nmconnection" ] || { echo "Run host/install.sh first." >&2; exit 1; }
    name=$(detail ssid)
    password=$(detail psk)
    qrencode -t ANSIUTF8 "WIFI:T:WPA;S:$name;P:$password;;"
    echo "Network:  $name"
    echo "Password: $password"
    echo "Address:  http://10.42.0.1"
    echo "Anyone who joins can control the box."
}

own() { nmcli connection up nam-box || nmcli connection up nam-box-2g; }

homes() {
    nmcli -t -f UUID,TYPE,NAME connection show |
        sed -n '/:nam-box$/d; /:nam-box-2g$/d; s/:802-11-wireless:.*//p'
}

home() {
    if [ $# -gt 0 ]; then
        printf 'Password for %s (nothing if it has none): ' "$1"
        stty -echo 2>/dev/null || true
        IFS= read -r password
        stty echo 2>/dev/null || true
        echo
        nmcli connection delete nam-box-home >/dev/null 2>&1 || true
        set -- type wifi con-name nam-box-home ifname wlan0 ssid "$1"
        [ -z "$password" ] || set -- "$@" wifi-sec.key-mgmt wpa-psk wifi-sec.psk "$password"
        nmcli connection add "$@" >/dev/null
        list=$(nmcli -g connection.uuid connection show nam-box-home)
    else
        list=$(homes)
    fi
    [ -n "$list" ] || { echo "Say which network: nam-box-wifi home NAME" >&2; exit 1; }
    echo "Joining home Wi-Fi. This ends connections over the box's own network."
    echo "If it does not work, the box's own network comes back within two minutes."
    # On its own, because the connection this was typed over is about to end.
    # shellcheck disable=SC2086
    systemd-run --quiet --collect "$0" join $list
}

join() {
    sleep 1
    for uuid; do
        nmcli --wait 30 connection up "$uuid" && return
    done
    own
}

case "${1-}" in
help | -h | --help) echo "$HELP"; exit ;;
"" | home | own | setup | join) ;;
*) echo "$HELP" >&2; exit 1 ;;
esac
[ "$(id -u)" = 0 ] || exec sudo "$0" "$@"
command=${1-show}
[ $# = 0 ] || shift
"$command" "$@"
