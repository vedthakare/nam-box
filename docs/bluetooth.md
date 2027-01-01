# How the phone app talks to the box over Bluetooth

Bluetooth carries the same HTTP and WebSocket traffic as Wi-Fi, so the box has one server and the
page needs few changes. The app has the page built in, and listens on a port of its own on
`127.0.0.1`. Each connection the page makes to it is one stream, and all streams share one
Bluetooth characteristic. The box joins each stream to its own server.

## Finding the box

- Service `6e616d00-b0c5-4d1a-9f3e-5a0c1e7b2d10`, always advertised, with the name `Nam box`
- Characteristic `6e616d01-b0c5-4d1a-9f3e-5a0c1e7b2d10`: write, write without response, notify

Both writing and subscribing need an encrypted link, so the iPhone asks to pair by itself the first
time. The box says yes only while no phone is paired, or for two minutes after somebody taps
**Pair another phone** under **Live**, which another phone or the box's Wi-Fi can reach.

If the person removed the box from the iPhone's Bluetooth settings, the box still counts that phone
as paired, so pairing again also needs **Pair another phone**. If the box has forgotten the phone,
iOS reports `CBError.peerRemovedPairingInformation`, and the person must first remove the box in
Settings > Bluetooth.

## Packets

The app subscribes, then writes. Each write or notification is one packet, no longer than the
link allows in one piece (its MTU less 3) and never over 512 bytes. Numbers are little-endian.

| Bytes | Meaning |
|---|---|
| 4 | Stream: any number but 0, picked at random by the app for each connection |
| 1 | 0 open, 1 data, 2 end, 3 received |
| the rest | The data, for kinds 1 and 3 |

- **Open** starts a stream. Data may follow at once.
- **End** closes it both ways, after everything sent before it. Either side may send it, once.
- **Received** uses stream 0. Its data is a 4-byte count of all the bytes the app has had in
  notifications since it subscribed, headers included, wrapping at 2^32. The app sends it at least
  every 2,048 bytes. The box never has more than 8,192 bytes on the way, so a knob turned on
  one phone is not stuck behind something big on its way to another.
- Ignore packets for a stream you do not know. With two phones connected, each gets both phones'
  notifications, and "received" counts them all.

Send writes one at a time with a response, or without one only while the system says it is ready.
Subscribing again starts afresh: every earlier stream is gone and the count is 0. Only the app opens
streams.

Examples, for stream `0x01020304`:

| Packet | Bytes |
|---|---|
| Open | `04 03 02 01 00` |
| Data `GET` | `04 03 02 01 01 47 45 54` |
| End | `04 03 02 01 02` |
| Received 2,048 bytes | `00 00 00 00 03 00 08 00 00` |

## The same over a cable

With an iPhone on a USB cable, the box calls the app, on port 31417 of `127.0.0.1` inside the phone,
through Linux's `usbmuxd`. It tries every second, so the app only has to listen while it is on the
screen. Each packet comes after its length, as 2 bytes, and is at most 2,048 bytes long. All else
is the same, and a new connection starts afresh like a new subscription. Nobody has to pair: a cable
in the box is permission enough. The page is quick enough here for plain `data-box`.

## The page

Load the built-in page as if it came from the app's own port, for example with
`loadHTMLString(page, baseURL: "http://127.0.0.1:PORT/")`, after changing `<html lang="en">` to
`<html lang="en" data-box="slow">`. The box refuses requests from any other origin than the
`Host` they are sent to, and this keeps them equal.

`slow` makes the page ask for small pictures of the sound, about 1 kB instead of up to 50 kB.

The app's page and the box can be of different ages. `GET /hello` says `"version": 1`. Whoever
changes what the page and the box say to each other, so that the old ones no longer understand,
raises it on the box and in the app.
