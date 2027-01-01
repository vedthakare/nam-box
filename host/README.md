# The box's program

`nam-host` plays the guitar through the rig, live, and serves the phone app that controls it.
It is written for a Raspberry Pi 5 with a USB audio interface.

**It has not run on a real Pi yet.** The tests use simulated sound cards and an emulated ARM
processor, so delay, dropouts and processor load on a Pi are all unmeasured.

## Set it up on a Pi

1. Install Raspberry Pi OS **Lite** (64-bit) with Raspberry Pi Imager. In its settings, choose
   the hostname `nam-box`, turn on SSH, and enter your home Wi-Fi and its country. The desktop
   version has its own sound system, which can hold on to the interface and the Bluetooth
   speaker.
2. Install [Rust](https://rustup.rs), then get this repository.
3. Run `host/install.sh`. It needs the internet, and it is the only thing that does. It ends by
   showing the name, password and code of the box's own Wi-Fi network. Write them on the box.
4. Run `sudo reboot`. On your phone, join the box's network and open the phone app or
   <http://10.42.0.1>.
5. For an iPhone there is an [app](../ios/README.md). In Safari instead, use the Share button and
   **Add to Home Screen**, and set Settings > Display & Brightness > Auto-Lock to **Never** while
   the phone sits in the box, because a web page cannot keep the screen on here.

The program uses the first interface that has an input. It keeps trying if there is none, so
the interface can be plugged in at any time. `nam-host --list` shows what it can see. Put other
options, such as `OPTIONS="--device hw:CARD=USB,DEV=0 --input 2"`, in `/etc/default/nam-box`
and run `sudo systemctl restart nam-box`. `nam-host --help` lists them.

## Phones over Bluetooth

The iPhone app finds the box by itself and controls it over Bluetooth, so the phone stays on its
usual Wi-Fi or mobile data. The iPhone asks to pair the first time. The box agrees while no phone
is paired. After that, open **Live** and tap **Pair another phone**, which lets one pair for two
minutes. Do the same if you removed the box from the phone's Bluetooth settings.

Nothing is typed, so the first phone to pair is trusted. Pair yours when you set the box up.

Bluetooth is slower than Wi-Fi. The picture of the sound may move less smoothly, and your own amp
files take longer to load. Ready-made amps are already on the box. The guitar's sound never
goes through the phone.

**This has not been tried on a Pi's radio or with a real phone.** That includes using a Bluetooth
speaker at the same time. The tests stand in for Linux's Bluetooth service.
[docs/bluetooth.md](../docs/bluetooth.md) describes what is sent.

## An iPhone on a cable

Use a USB cable that carries data, from one of the Pi's **USB-A** ports to the iPhone's USB-C port,
and open the app. It needs no pairing, Wi-Fi, hotspot or signal. The first time, unlock the iPhone
and agree if it asks about the accessory or about trusting this computer. The Pi's own USB-C port is
only for its power here, so a cable from there to the phone does not work.

The phone charges while it is connected. A Pi 5 gives all its USB ports together 1.6 A from a 5 V,
5 A supply, such as Raspberry Pi's 27 W one, but only 0.6 A from most others and most power banks.
That may be too little for a phone and an audio interface at once, and then the sound can stop.
With a small supply, connect the phone only to move files.

Linux can also use an iPhone as a network card. `install.sh` turns that off, because it can keep the
app from being reached, so the Pi cannot use the phone's hotspot over the cable.

**This has not been tried with a real iPhone or Pi.**

## Amp files

Under **Amps > Yours**, load `.nam` files from the phone, or tap **Copy** to save one from the box to
the phone. Both work over the cable, Bluetooth and Wi-Fi. The cable and Wi-Fi are the quickest.

## Its own Wi-Fi

This is the other way in, for phones without the app and for loading many files.
The box needs no internet and no other Wi-Fi. Every time it is switched on it starts a network
of its own, named `nam-box-` and four characters, and starts playing. The network has a random
password, made on the Pi. Anyone who joins can control the box; there is no other password.
Ready-made amps are kept on the box.

- `nam-box-wifi` shows the name, password and code again.
- `nam-box-wifi home` joins the home Wi-Fi the Pi knows, to update the box.
  `nam-box-wifi home NAME` joins another. The box then has the address `http://nam-box.local`.
- `nam-box-wifi own` goes back. The box also goes back when home Wi-Fi is lost, and the next
  time it is switched on.

The Pi's Wi-Fi does one or the other, not both. A network cable works alongside either.

The network is at 5 GHz, because Bluetooth uses 2.4 GHz and shares the Pi's radio chip. If 5 GHz
cannot start, the box uses 2.4 GHz, where Bluetooth sound is more likely to break up.

An iPhone keeps using mobile data for the internet while it is joined, because the box says it
has no way there. Some Android phones may refuse such a network. If yours does, delete
`/etc/NetworkManager/dnsmasq-shared.d/nam-box.conf` and restart the box.

**None of this has been tried on a Pi's radio.** The settings load in NetworkManager, and a
simulated device on a simulated cable was given an address, with no gateway, as intended.

## Measure it

Do this before trusting the box, with headphones and amplifiers disconnected:

1. `sudo systemctl stop nam-box`
2. Connect a cable from an output of the interface to its input.
3. `/opt/nam-box/nam-host --measure-delay` prints the round trip. The goal is under 10 ms. If it
   is higher, try `--block 32`. If there are dropouts, try `--block 128` or `--buffers 4`.

Then play for 30 minutes and tap **Live** in the app. It shows the processor load and how often
the sound has dropped out.

## Outputs

**Output** in the app moves the sound to a Bluetooth speaker or another sound card, pairing if
needed. The box remembers a volume for each output, and one used for the first time starts at
-18 dB or lower. If a speaker disconnects, the sound returns to the interface. Bluetooth adds a
delay you will feel, so it suits listening more than playing.

HDMI sockets are not offered.

## Knobs and footswitches

Any MIDI controller works, on any channel:

| Message | Does |
|---|---|
| Controller 102, 103, 104, 105 | Endless encoders: amp gain, bass, middle, treble, 0.5 dB a click |
| Controller 106 | Endless encoder: main volume, 1 dB a click |
| Controller 20, 21, 22, 23 | Ordinary knobs: amp gain, bass, middle, treble |
| Controller 7 | Ordinary knob: main volume |
| Program 0, 1, 2 | Clean, Rhythm, Lead scene |
| Program 10 and up | Saved rigs, newest first |

Program numbers count from 0. An ordinary knob takes over from
wherever it is as soon as it moves.

The audio board has endless encoders. For each it sends the clicks turned since its last
message: 1 to 63 clockwise, or 127 down to 65 for 1 to 63 the other way. It never needs to know
the value. To make fast turns go further, the board can send more clicks than were turned.

## How it works

- `player.rs` handles each block of sound. It never allocates, locks or waits. Everything
  reaches it through queues, and changes that would click wait for a 5 ms fade.
- `sound.rs` runs the interface through ALSA. `outputs.rs` feeds other outputs, which have
  their own clocks, by stretching the sound by up to 0.3%.
- `control.rs` holds the settings. Phones and knobs change them there, and every phone is told.
- `server.rs` serves the page and one WebSocket for each phone. `ui/web/box.js` is the other end.
- `wifi.sh` makes the box's network. `install.sh` puts it on the Pi as `nam-box-wifi`.
- `phones.rs` carries phones over Bluetooth to that same server, and `cable.rs` iPhones on a cable.
  `streams.rs` is what they share.
- `bluetooth.rs` pairs speakers through BlueZ. BlueALSA then makes the speaker a sound card.

## Try it without a Pi

    cargo run -p ui -- --build
    cargo run --release -p host -- --pretend engine/tests/fixtures/audio/example.wav

This plays a recording instead of a guitar and has no sound of its own, but the app works.
On Linux it needs `libasound2-dev`.
