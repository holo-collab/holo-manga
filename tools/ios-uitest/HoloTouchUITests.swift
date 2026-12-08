import XCTest

final class HoloTouchUITests: XCTestCase {
    let out = "/Users/admin/ios3/"

    func shot(_ name: String) {
        let png = XCUIScreen.main.screenshot().pngRepresentation
        try? png.write(to: URL(fileURLWithPath: out + name + ".png"))
    }

    func testRealTouches() {
        let app = XCUIApplication(bundleIdentifier: "dev.holomanga.ios.probe")
        app.terminate()
        app.launchArguments = ["--frame-log"]
        app.launch()
        sleep(9)
        shot("xc-0-start")
        // A real finger drag up the library (UIKit touches, sent by the test runner).
        let a = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.8))
        let b = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.3))
        a.press(forDuration: 0.1, thenDragTo: b)
        sleep(2)
        shot("xc-1-scrolled")
        // A real tap on the third tab (History) of the bottom bar.
        let tab = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.919))
        tab.tap()
        sleep(2)
        shot("xc-2-tab")
    }

    func testRealTabTap() {
        let app = XCUIApplication(bundleIdentifier: "dev.holomanga.ios.probe")
        app.terminate()
        app.launch()
        sleep(9)
        shot("xc-3-before-tab")
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.919)).tap()
        sleep(2)
        shot("xc-4-after-tab")
    }
}
