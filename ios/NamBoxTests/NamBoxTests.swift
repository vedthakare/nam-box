import XCTest

/// Drives the real app in the simulator. `ios/test/box.js` must be on 10.42.0.1 port 80, the
/// address the box gives itself. .github/workflows/ios.yml shows how.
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

    func testFindsTheBoxAndControlsIt() {
        app.launch()
        let live = onPage("Live")
        expect(live, within: 30, "the box's own screen shows")
        XCTAssertFalse(onPage("Riff").exists, "and the box makes the sound")
        sleep(2)
        photo("1 box")

        // Pull the amp wider. The stand-in prints what reaches it, and the workflow checks that.
        let gain = onPage("Amp Gain")
        expect(gain, within: 5, "it shows")
        let from = gain.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        from.press(forDuration: 0.1, thenDragTo: from.withOffset(CGVector(dx: 90, dy: 0)))
        photo("2 more gain")

        onPage("Amps").tap()
        let clean = onPage("Clean")
        expect(clean, within: 5, "it shows")
        photo("3 amps")
        onPage("Done").tap()

        XCUIDevice.shared.orientation = .landscapeLeft
        sleep(2)
        photo("4 on its side")
        XCUIDevice.shared.orientation = .portrait
        sleep(1)

        // Muting makes the stand-in vanish for 20 seconds.
        onPage("Mute").tap()
        expect(app.staticTexts["Looking for your box"], within: 18, "it notices the box is gone")
        XCTAssert(app.staticTexts["Looking for your box"].waitForNonExistence(timeout: 40), "and that it is back")
        expect(live, within: 10, "with its screen as it was")
        photo("5 back again")
    }

    func testPlaysWithoutABox() {
        app.launchArguments = ["-box", "127.0.0.1:9"]
        app.launch()
        expect(app.staticTexts["Looking for your box"], within: 10, "it shows")
        sleep(4)
        photo("6 looking")
        app.buttons["Play without the box"].tap()
        let riff = onPage("Riff")
        expect(riff, within: 20, "it shows")
        riff.tap()
        sleep(3)
        XCTAssertEqual(app.webViews.staticTexts.matching(NSPredicate(format: "label CONTAINS 'could not start'")).count, 0)
        photo("7 without a box")
        app.buttons["Look for the box"].tap()
        expect(app.staticTexts["Looking for your box"], within: 5, "it shows")
    }
}
