#!/bin/busybox sh
# Runs inside the virtual machine, as its first program.
/bin/busybox --install -s /bin
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs dev /dev
while read -r module; do insmod "/modules/$module.ko"; done </modules/order

# A clock error of 300 parts per million is more than two real boards should differ by.
virtual-board plug-in 300 &
for _ in $(seq 100); do [ -e /dev/snd/pcmC0D0p ] && [ -e /dev/snd/midiC0D0 ] && break; sleep 0.1; done
cat /proc/asound/cards /proc/asound/card0/stream0

echo "--- MIDI"
cat /dev/snd/midiC0D0 >/tmp/midi & # long after the board connected
listening=$!
sleep 2
printf '\260\164\177' >/dev/snd/midiC0D0 # ask for the pad
sleep 1
kill $listening
heard=$(od -An -v -tu1 /tmp/midi | tr -s ' \n' ' ')
echo "$heard"
# The jacks and the pad, and then the pad once more when it is on.
case $heard in *" 110 0"*" 115 0"*" 116 0"*" 116 127"*) echo "midi: GOOD" ;; *) echo "midi: BAD" ;; esac

# Linux makes the six-channel mode a second device, because it has its own endpoint.
for channels in 2 6 2; do
    [ $channels = 2 ] && device=hw:0,0 || device=hw:0,1
    echo "--- $channels channels"
    virtual-board make $channels 10 >/tmp/out.raw
    arecord -q -D hw:0 -t raw -f S24_3LE -r 48000 -c 2 -d 12 --period-size=480 --buffer-size=9600 /tmp/in.raw &
    recording=$!
    sleep 1
    aplay -q -D $device -t raw -f S24_3LE -r 48000 -c $channels --period-size=480 --buffer-size=9600 /tmp/out.raw
    wait $recording
    virtual-board check /tmp/in.raw $channels 10
done
dmesg | grep -vE "seqnum|urb->status" | grep -iE "usb|snd|vhci" | tail -25
poweroff -f
