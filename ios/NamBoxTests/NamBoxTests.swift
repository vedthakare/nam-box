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

    func testFindsTheBoxAndControlsIt() {
        app.launch()
        let live = app.webViews.buttons["Live"]
        XCTAssert(live.waitForExistence(timeout: 30), "the box's own screen shows")
        XCTAssertFalse(app.webViews.buttons["Riff"].exists, "and the box makes the sound")
        sleep(2)
        photo("1 box")

        // Pull the amp wider. The stand-in prints what reaches it, and the workflow checks that.
        let gain = app.webViews.sliders["Amp Gain"].firstMatch
        XCTAssert(gain.waitForExistence(timeout: 5))
        let from = gain.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.5))
        from.press(forDuration: 0.1, thenDragTo: from.withOffset(CGVector(dx: 90, dy: 0)))
        photo("2 more gain")

        app.webViews.buttons["Amps"].tap()
        let clean = app.webViews.buttons["Clean"].firstMatch
        XCTAssert(clean.waitForExistence(timeout: 5))
        photo("3 amps")
        app.webViews.buttons["Done"].firstMatch.tap()

        XCUIDevice.shared.orientation = .landscapeLeft
        sleep(2)
        photo("4 on its side")
        XCUIDevice.shared.orientation = .portrait
        sleep(1)

        // Muting makes the stand-in vanish for 20 seconds.
        app.webViews.buttons["Mute"].tap()
        XCTAssert(app.staticTexts["Looking for your box"].waitForExistence(timeout: 18), "it notices the box is gone")
        XCTAssert(live.waitForExistence(timeout: 30), "and comes back by itself")
        photo("5 back again")
    }

    func testPlaysWithoutABox() {
        app.launchArguments = ["-box", "127.0.0.1:9"]
        app.launch()
        XCTAssert(app.staticTexts["Looking for your box"].waitForExistence(timeout: 10))
        sleep(4)
        photo("6 looking")
        app.buttons["Play without the box"].tap()
        let riff = app.webViews.buttons["Riff"]
        XCTAssert(riff.waitForExistence(timeout: 20))
        riff.tap()
        sleep(3)
        XCTAssertEqual(app.webViews.staticTexts.matching(NSPredicate(format: "label CONTAINS 'could not start'")).count, 0)
        photo("7 without a box")
        app.buttons["Look for the box"].tap()
        XCTAssert(app.staticTexts["Looking for your box"].waitForExistence(timeout: 5))
    }
}
