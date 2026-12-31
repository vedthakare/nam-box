#!/bin/sh
# Boots Linux in a virtual machine and tries the board's USB side against its real drivers.
# Usage: test.sh <kernel image> <its /lib/modules/version folder>
# Needs qemu-system-x86_64, busybox-static, alsa-utils, cpio and zstd. The kernel needs the
# vhci-hcd and snd-usb-audio modules. Takes about a minute.
set -eu
cd "$(dirname "$0")"
kernel=$1 modules=$2
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
root=$work/root

cargo build --release --quiet
mkdir -p "$root/bin" "$root/modules" "$root/tmp" "$root/proc" "$root/sys" "$root/dev"
cp "$(command -v busybox)" ../target/release/virtual-board "$root/bin/"
for program in aplay arecord; do cp "$(command -v $program)" "$root/bin/"; done
for file in $(ldd "$root/bin/aplay" "$root/bin/virtual-board" | grep -o '/[^ :]*\.so[^ ]*' | sort -u); do
    mkdir -p "$root$(dirname "$file")"
    cp -L "$file" "$root$file"
done
mkdir -p "$root/usr/share"
cp -r /usr/share/alsa "$root/usr/share/"

# The modules in the order that they depend on each other.
load() {
    for need in $(sed -n "s|^[^:]*/$1\.ko[^:]*: *||p" "$modules/modules.dep"); do
        load "$(basename "$need" | sed 's/\.ko.*//')"
    done
    grep -qx "$1" "$work/order" 2>/dev/null && return
    file=$(find "$modules" -name "$1.ko*" | head -1)
    case $file in
        *.zst) zstd -dqf "$file" -o "$root/modules/$1.ko" ;;
        *) cp "$file" "$root/modules/$1.ko" ;;
    esac
    echo "$1" >>"$work/order"
}
load vhci-hcd
load snd-usb-audio
cp "$work/order" "$root/modules/order"

cp guest.sh "$root/init"
chmod +x "$root/init"
(cd "$root" && find . | cpio -o -H newc --quiet) | gzip -1 >"$work/initramfs"
timeout 300 qemu-system-x86_64 -m 1024 -smp 2 -nographic -no-reboot \
    -kernel "$kernel" -initrd "$work/initramfs" -append "console=ttyS0 quiet panic=-1" | tee "$work/log"
[ "$(grep -c 'check: GOOD' "$work/log")" = 3 ] && grep -q 'midi: GOOD' "$work/log"
