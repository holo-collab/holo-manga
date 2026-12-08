import XCTest

final class HoloTouchUITests: XCTestCase {
    let out = "/Users/admin/ios4/"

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

    func start(_ args: [String] = ["--skip-setup=modern"]) -> XCUIApplication {
        let app = XCUIApplication(bundleIdentifier: "dev.holomanga.ios.probe")
        app.terminate()
        app.launchArguments = args
        app.launch()
        sleep(7)
        return app
    }

    func tap(_ app: XCUIApplication, _ x: Double, _ y: Double) {
        app.coordinate(withNormalizedOffset: CGVector(dx: x, dy: y)).tap()
    }

    // Browse > Extensions > the address box: type a repo list address with the iOS keyboard, Return,
    // and the list is read from the web.
    func testAddExtensionListByKeyboard() {
        let app = start()
        tap(app, 0.68, 0.919)
        sleep(2)
        tap(app, 0.5, 0.84)  // Extensions
        sleep(2)
        shot("net-0-extensions")
        tap(app, 0.5, 0.169)  // the address box
        sleep(2)
        shot("net-1-keyboard")
        let field = app.textFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5), "a text field is laid over the box")
        field.typeText("https://raw.githubusercontent.com/keiyoushi/extensions/repo/")
        sleep(1)
        shot("net-2-typed")
        field.typeText("\n")
        sleep(2)
        shot("net-3-after-return")
        XCTAssertFalse(app.keyboards.firstMatch.exists, "Return puts the keyboard away")
        sleep(10)
        shot("net-4-list")
    }

    // The search line in Browse > Extensions: typing reaches it and the list follows.
    func testSearchKeyboard() {
        let app = start()
        tap(app, 0.68, 0.919)
        sleep(2)
        tap(app, 0.5, 0.84)
        sleep(2)
        tap(app, 0.79, 0.101)  // the magnifier
        sleep(2)
        shot("kb-0-open")
        let field = app.textFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5), "the keyboard is up")
        field.typeText("manga")
        sleep(1)
        shot("kb-1-typed")
        XCTAssertEqual(field.value as? String, "manga")
        field.typeText("\n")
        sleep(1)
        shot("kb-2-return")
        XCTAssertFalse(app.keyboards.firstMatch.exists)
    }

    // Leaving the page puts the keyboard away.
    func testKeyboardGoesWhenLeaving() {
        let app = start()
        tap(app, 0.68, 0.919)
        sleep(2)
        tap(app, 0.5, 0.84)
        sleep(2)
        tap(app, 0.79, 0.101)
        XCTAssertTrue(app.keyboards.firstMatch.waitForExistence(timeout: 5))
        shot("kb-3-up")
        tap(app, 0.095, 0.101)  // Back
        sleep(2)
        shot("kb-4-left")
        XCTAssertFalse(app.keyboards.firstMatch.exists, "the keyboard went with the page")
    }

    // Japanese typed into the search line is drawn back by the app's own text engine.
    func testJapaneseText() {
        let app = start()
        tap(app, 0.68, 0.919)
        sleep(2)
        tap(app, 0.5, 0.84)
        sleep(2)
        tap(app, 0.79, 0.101)
        let field = app.textFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.typeText("漫画のタイトル")
        sleep(2)
        shot("font-0-japanese")
    }
}
