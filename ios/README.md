# The iPhone app

It finds the box over the box's own Wi-Fi and shows the amp. It needs no internet, so it works in
the middle of nowhere. Without a box, **Play without the box** runs the whole amp on the phone.

**It has only run on a simulated iPhone 18 Pro, against a stand-in box.** No real phone or Pi has
been tried yet.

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
2. The first time, open Settings > Wi-Fi on the iPhone, pick the network that starts with
   `nam-box-` and type its password. The box prints both when you set it up, and
   `nam-box-wifi` on the Pi shows them again.
3. Open the app and allow it to use the local network.

After that the iPhone can join by itself when none of your other networks is near. It may prefer
a network that has internet, so if the app keeps looking, check which Wi-Fi you are on.

The app does not join the Wi-Fi for you. That takes a special permission from Apple that this
project leaves out, so that it installs with any account.

## How it works

- `BoxFinder.swift` asks `10.42.0.1` and `nam-box.local` for `/hello` until one answers as a box,
  then every 3 seconds to notice when it goes away.
- `AmpScreen.swift` shows the page the box serves, so the app never falls behind the box. It adds
  taps you can feel. The screen stays on while the box is connected.
- `Search.swift` is what you see until then.
- `NamBox/nam-box.html` is the copy for playing without the box. After changing `ui/`, renew it:
  `cargo run -p ui -- --build && cp target/nam-box.html ios/NamBox/`

## Test it

`.github/workflows/ios.yml` builds the app and drives it on GitHub's Macs, and keeps screenshots.
To try it in the simulator on your own Mac, run `node ios/test/box.js` and launch the app with
the arguments `-box 127.0.0.1:8080`.
