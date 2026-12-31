import XCTest

/// Drives the real app in the simulator. `ios/test/box.js` must be on 10.42.0.1 port 80, the
/// address the box gives itself, and so its stand-in for Bluetooth on port 81. .github/workflows/ios.yml shows how.
final class NamBoxTests: XCTestCase {
    private var app: XCUIApplication!

    override func setUp() {
        continueAfterFailure = false
        app = XCUIApplication()
    }

    private func photo(_ name: String) {
        let picture = XCTAttachment(screenshot: XCUIScreen.main.screenshot())
        picture.name = name
        picture.lifetime = .keepAlways
        add(picture)
    }

    /// Something on the amp's page, by its name. A button that opens a sheet or stays pressed
    /// does not count as a plain button to the test runner.
    private func onPage(_ name: String) -> XCUIElement {
        app.webViews.descendants(matching: .any).matching(NSPredicate(format: "label == %@", name)).firstMatch
    }
    private func expect(_ thing: XCUIElement, within time: TimeInterval, _ why: String) {
        if thing.waitForExistence(timeout: time) { return }
        photo("failed")
        print(app.debugDescription)
        XCTFail(why)
    }

    /// Pull the amp wider. The stand-in prints what reaches it, and the workflow checks that.
    private func pullTheAmp(_ far: CGFloat) {
        let gain = onPage("Amp Gain")
        expect(gain, within: 5, "the amp is there")
        let from = gain.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        from.press(forDuration: 0.1, thenDragTo: from.withOffset(CGVector(dx: far, dy: 0)))
    }
    /// Muting makes the stand-in vanish for 20 seconds.
    private func pullThePlug() {
        onPage("Mute").tap()
        let looking = app.staticTexts["Looking for your box"]
        expect(looking, within: 18, "it notices the box is gone")
        XCTAssert(looking.waitForNonExistence(timeout: 40), "and that it is back")
        expect(onPage("Live"), within: 10, "with its screen as it was")
    }

    /// Bluetooth, as far as a simulator can: the same packets over a cable.
    func testPairsOnceAndControlsTheBox() {
        app.launchArguments = ["-link", "10.42.0.1:81", "-paired", "NO", "-wifi", "NO"]
        app.launch()
        expect(app.staticTexts["Connect your box"], within: 20, "it offers to pair")
        photo("1 pair")
        app.buttons["Pair"].tap()
        expect(onPage("Live"), within: 40, "the amp shows")
        XCTAssertFalse(onPage("Riff").exists, "and the box makes the sound")
        sleep(3)
        photo("2 paired")
        pullTheAmp(90)

        onPage("Amps").tap()
        onPage("Clean").tap()
        let twin = app.webViews.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH 'Fender Twin Reverb'")).firstMatch
        expect(twin, within: 10, "ready-made amps are listed")
        twin.tap()
        sleep(3)
        photo("3 an amp from the box")
        onPage("Done").tap()
        pullThePlug()
        photo("4 back by itself")

        // Out of sight for a while, and back.
        XCUIDevice.shared.press(.home)
        sleep(5)
        app.activate()
        expect(onPage("Live"), within: 30, "it connects again")
        sleep(2)
        pullTheAmp(-60)
        photo("5 after a break")
    }

    func testFindsTheBoxOnWiFi() {
        app.launchArguments = ["-paired", "NO", "-wifi", "YES"]
        app.launch()
        expect(onPage("Live"), within: 40, "the box's own screen shows")
        XCTAssertFalse(onPage("Riff").exists, "and the box makes the sound")
        sleep(2)
        pullTheAmp(90)
        photo("6 wifi")
        XCUIDevice.shared.orientation = .landscapeLeft
        sleep(2)
        photo("7 on its side")
        XCUIDevice.shared.orientation = .portrait
        sleep(1)
        pullThePlug()
    }

    func testSearches() {
        app.launchArguments = ["-paired", "YES", "-link", "127.0.0.1:9", "-wifi", "YES", "-box", "127.0.0.1:9"]
        app.launch()
        expect(app.staticTexts["Looking for your box"], within: 20, "it looks by itself")
        expect(app.buttons["Pair again"], within: 15, "and offers another way after a while")
        photo("8 looking")
    }

    func testPlaysWithoutABox() {
        app.launchArguments = ["-paired", "NO", "-wifi", "NO"]
        app.launch()
        let alone = app.buttons["Play without the box"]
        expect(alone, within: 20, "it can do without")
        alone.tap()
        let riff = onPage("Riff")
        expect(riff, within: 20, "it shows")
        riff.tap()
        sleep(3)
        XCTAssertEqual(app.webViews.staticTexts.matching(NSPredicate(format: "label CONTAINS 'could not start'")).count, 0)
        photo("9 without a box")
        app.buttons["Look for the box"].tap()
        expect(app.staticTexts["Connect your box"], within: 5, "it shows")
    }
}
