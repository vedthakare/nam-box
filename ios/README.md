# The iPhone app

It connects to the box over Bluetooth and shows the amp. You tap **Pair** once, and after that it
connects by itself. It needs no internet and no Wi-Fi, so it works in the middle of nowhere. Without a box, **Play without the box** runs the whole amp on the phone.

**It has only run on simulated iPhones, against a stand-in box.** They have no Bluetooth, so the
tests carry the same packets another way, and pairing itself has never been tried. Neither has a real cable. No real phone
or Pi has been tried yet.

## Put it on your iPhone

You need a Mac, a cable and an Apple Account. A free account is enough. The first time takes
internet and most of it is waiting for Xcode to download.

1. Install **Xcode** from the Mac App Store and open it once. If it asks which platforms to
   install, pick iOS.
2. In Terminal: `git clone https://github.com/vedthakare/nam-box && open nam-box/ios/NamBox.xcodeproj`
3. In Xcode's settings, open the accounts section and sign in with your Apple Account.
4. Click the blue **NamBox** at the top left, then the **NamBox** target, then **Signing &
   Capabilities**. Under **Team**, pick your name. If Xcode says the bundle identifier is taken,
   add a few letters to the end of it.
5. Connect the iPhone and tap **Trust**. On the iPhone, turn on Settings > Privacy & Security >
   **Developer Mode**, which restarts it.
6. At the top of Xcode's window pick your iPhone, then press the **Run** triangle.
7. If the iPhone says the developer is not trusted, open Settings > General > VPN & Device
   Management, tap your account and trust it. Then open **Nam box**.

### It stops opening after 7 days

Apple limits apps installed with a free account to 7 days. After that, connect the phone and press
**Run** again; nothing is lost, because your rigs are kept on the box. **Press Run just before a
trip.** Apps installed with a paid Apple Developer Program membership last much longer.

As a backup that never runs out, join the box's Wi-Fi, open `http://10.42.0.1` in Safari and use
Share > **Add to Home Screen**. That gives you the same amp without the app's touches.

## Use it

1. Turn the box on and give it about a minute.
2. Open the app near the box, tap **Pair**, and say yes when the iPhone asks about Bluetooth and
   about pairing.

From then on, open the app and it connects by itself. The box pairs with one phone. To add another,
tap **Live** on the first, then **Pair another phone**, and pair the second within two minutes.

### With a cable

Plug the iPhone into one of the Pi's USB-A ports with a USB-A to USB-C cable and open the app.
There is nothing to pair. The app changes to the cable by itself, and back to Bluetooth when you
pull it out. It works only while the app is on the screen.

The cable is the quickest way to move `.nam` files, but each of these works over Bluetooth too:

- **To the box:** in the app, **Amps > Load .nam files**. Or tap a `.nam` file in Files, or share
  one from another app, and pick **Nam box**. If the box is off, the file waits until it connects,
  for as long as the app stays open.
- **From the box:** in **Amps > Yours**, tap **Copy** beside one, then pick Files, AirDrop or
  another app.

### Over Wi-Fi instead

Wi-Fi shows the moving signal in finer detail and sends your own `.nam` files faster. Tap **Use
Wi-Fi instead** in the app and allow the local network. In Settings > Wi-Fi, pick the network that
starts with `nam-box-` and type its password. The box prints both when you set it up, and
`nam-box-wifi` on the Pi shows them again. The app does not join the Wi-Fi for you.

The app then uses whichever it finds first. The iPhone may prefer a network that has internet, so
if the app stays on Bluetooth, check which Wi-Fi you are on.

## How it works

- `BoxFinder.swift` decides which way to reach the box, asks `/hello` to be sure it is one, and
  notices when it goes away.
- `Radio.swift` finds the box over Bluetooth, pairs and connects again whenever it can.
- `Plug.swift` waits for the box to call through the USB cable.
- `Inbox.swift` sends files that were opened with the app to the box.
- `Tunnel.swift` lets the page reach the box over either link as if it were a website on the phone.
  [docs/bluetooth.md](../docs/bluetooth.md) describes what is sent.
- `AmpScreen.swift` shows the amp and adds taps you can feel. On Wi-Fi the page comes from the
  box. Otherwise it is the copy in the app. The screen stays on while the box is connected.
- `Search.swift` is what you see until then.
- `NamBox/nam-box.html` is that copy, also used for playing without the box. After changing `ui/`,
  renew it: `cargo run -p ui -- --build && cp target/nam-box.html ios/NamBox/`

## Test it

`.github/workflows/ios.yml` builds the app and drives it on GitHub's Macs, and keeps screenshots.
To try it in the simulator on your own Mac, run `node ios/test/box.js` and launch the app with
the arguments `-link 127.0.0.1:8081`, then tap **Pair**. The `-link` argument only works in debug
builds.
