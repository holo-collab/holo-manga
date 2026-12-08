import XCTest

final class HoloTouchUITests: XCTestCase {
    // Where pictures go: the folder in HOLO_SHOTS (pass TEST_RUNNER_HOLO_SHOTS to xcodebuild).
    let out = ProcessInfo.processInfo.environment["HOLO_SHOTS"] ?? NSTemporaryDirectory()

    func shot(_ name: String) {
        let png = XCUIScreen.main.screenshot().pngRepresentation
        try? png.write(to: URL(fileURLWithPath: out).appendingPathComponent(name + ".png"))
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
        app.launchArguments = args + ["--log-file=" + URL(fileURLWithPath: out).appendingPathComponent("app.log").path]
        app.launch()
        sleep(7)
        return app
    }

    func tap(_ app: XCUIApplication, _ x: Double, _ y: Double) {
        app.coordinate(withNormalizedOffset: CGVector(dx: x, dy: y)).tap()
    }

    // Browse > Extensions > the address box: type a repo list address with the iOS keyboard, Return,
    // and the list is read from the web.
    // Browse > Extensions > the lists page > the address box (positions are fractions of the screen).
    func openAddressBox(_ app: XCUIApplication) {
        tap(app, 0.68, 0.919)  // Browse
        sleep(2)
        tap(app, 0.73, 0.16)  // Extensions
        sleep(2)
        tap(app, 0.9, 0.1)  // the lists
        sleep(2)
        tap(app, 0.5, 0.168)  // the address box
        sleep(2)
    }

    func testAddExtensionListByKeyboard() {
        let app = start()
        openAddressBox(app)
        shot("net-0-extensions")
        sleep(2)
        shot("net-1-keyboard")
        let field = app.textFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5), "a text field is laid over the box")
        field.typeText(list)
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

    // ---- Converted extensions (a test list served on this computer at HOLO_LIST) ----

    var list: String { ProcessInfo.processInfo.environment["HOLO_LIST"] ?? "http://127.0.0.1:8765/index.json" }

    func wait(_ s: Double) { usleep(UInt32(s * 1_000_000)) }

    // Browse > Extensions > Add a list: the test list's address typed and confirmed.
    func testExt1AddList() {
        let app = start()
        openAddressBox(app)
        shot("ext-1-extensions-empty")
        let field = app.textFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.typeText(list)
        shot("ext-1-typed")
        field.typeText("\n")
        wait(4)
        shot("ext-1-list")
    }

    // Install MangaDex from the list.
    func testExt2Install() {
        let app = start()
        tap(app, 0.68, 0.919)
        wait(1.5)
        tap(app, 0.5, 0.837)
        wait(2)
        shot("ext-2-list")
        tap(app, 0.833, 0.41)  // MangaDex's Install
        wait(1)
        shot("ext-2-installing")
        wait(6)
        shot("ext-2-installed")
    }

    // Browse > MangaDex (its only source row): the popular list with its covers.
    func openMangaDex() -> XCUIApplication {
        let app = start()
        tap(app, 0.68, 0.919)
        wait(1.5)
        tap(app, 0.4, 0.275)  // the source's row
        return app
    }

    func testExt3Popular() {
        let app = openMangaDex()
        wait(2)
        shot("ext-3-popular-loading")
        wait(8)
        shot("ext-3-popular")
        _ = app
    }

    // A title from the list: its details and chapter list; then a chapter in the reader.
    func testExt4TitleAndReader() {
        let app = openMangaDex()
        wait(6)
        tap(app, 0.17, 0.30)  // the first title
        wait(1)
        shot("ext-4-title-loading")
        wait(5)
        shot("ext-4-title")
        app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.8)).press(forDuration: 0.1, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.35)))
        wait(2)
        shot("ext-4-chapters")
    }

    func openFirstTitle() -> XCUIApplication {
        let app = openMangaDex()
        wait(6)
        tap(app, 0.17, 0.30)
        wait(5)
        return app
    }

    func drag(_ app: XCUIApplication, _ x1: Double, _ y1: Double, _ x2: Double, _ y2: Double) {
        app.coordinate(withNormalizedOffset: CGVector(dx: x1, dy: y1)).press(forDuration: 0.05, thenDragTo: app.coordinate(withNormalizedOffset: CGVector(dx: x2, dy: y2)))
    }

    // Start reading: the pages draw in the reader, a page is turned, the reader is left.
    func testExt5Reader() {
        let app = openFirstTitle()
        tap(app, 0.5, 0.383)  // Start reading
        wait(1.5)
        shot("ext-5-reader-loading")
        wait(6)
        shot("ext-5-reader-hint")
        tap(app, 0.5, 0.5)  // the first-time hint goes; the reader's bars show
        wait(1.5)
        shot("ext-5-reader-page1")
        tap(app, 0.12, 0.5)  // right-to-left: the left side goes forward
        wait(3)
        shot("ext-5-reader-page2")
        tap(app, 0.11, 0.108)  // Back
        wait(2)
        shot("ext-5-reader-left")
    }

    // Remove: the first installed row's more button, then Remove.
    func removeFirst(_ p: String) {
        let app = start()
        tap(app, 0.68, 0.919)
        wait(1.5)
        shot(p + "-browse-sources")
        tap(app, 0.897, 0.102)  // Extensions, in the header once there are sources
        wait(2)
        shot(p + "-extensions")
        tap(app, 0.708, 0.322)  // the more button
        wait(1.5)
        shot(p + "-menu")
        tap(app, 0.69, 0.379)  // Remove
        wait(1.5)
        shot(p + "-confirm")
        tap(app, 0.694, 0.483)  // Remove
        wait(1)
        shot(p + "-removed")
        tap(app, 0.095, 0.101)  // Back
        wait(1.5)
        shot(p + "-browse-after")
    }

    func testExt6Remove() { removeFirst("ext-6") }

    func testChf2Remove() { removeFirst("chf-2") }

    // A long series: MangaDex's own search, the first result's chapters.
    func testExt7LongSeries() {
        let app = openMangaDex()
        wait(4)
        tap(app, 0.68, 0.102)  // the source's search
        let field = app.textFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.typeText("one piece\n")
        wait(8)
        shot("ext-7-search")
        tap(app, 0.17, 0.30)
        wait(12)
        shot("ext-7-title")
    }

    // Classic look: what is typed into the search line has the page's text colour, and so has its hint.
    func testClassicSearchInk() {
        let app = start(["--skip-setup=classic"])
        tap(app, 0.68, 0.919)
        wait(1.5)
        tap(app, 0.5, 0.837)
        wait(2)
        tap(app, 0.77, 0.101)  // the magnifier
        let field = app.textFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        wait(1)
        shot("ink-0-classic-hint")
        field.typeText("manga")
        wait(1)
        shot("ink-1-classic-typed")
        XCTAssertEqual(field.value as? String, "manga")
    }

    // The second extension (ComicHubFree, first in the list while nothing is installed): install,
    // open, a title, a chapter.
    func testChf1InstallAndOpen() {
        let app = start()
        tap(app, 0.68, 0.919)
        wait(1.5)
        tap(app, 0.5, 0.837)
        wait(2)
        tap(app, 0.833, 0.322)  // ComicHubFree's Install
        wait(6)
        shot("chf-1-installed")
        tap(app, 0.833, 0.322)  // Open
        wait(10)
        shot("chf-1-popular")
        tap(app, 0.17, 0.30)
        wait(10)
        shot("chf-1-title")
        drag(app, 0.5, 0.8, 0.5, 0.35)
        wait(2)
        shot("chf-1-chapters")
        tap(app, 0.5, 0.383)
        wait(10)
        shot("chf-1-reader")
        tap(app, 0.5, 0.5)
        wait(1.5)
        shot("chf-1-reader-tap")
    }

    // ---- A small script runner: HOLO_SCRIPT names a file with one command per line ----
    // launch [args...] | relaunch | terminate | tap x y | dtap x y | long x y | drag x1 y1 x2 y2 [seconds]
    // | pinch scale | type text | typef text (into the first text field) | return | wait s | shot name
    // | orient landscape|portrait | expect_background 0|1 | home | activate | taplabel words | expect_label words | dump name | expect_keyboard 0|1 | expect_field text | # comment.
    // Positions are fractions of the screen.
    func testScript() throws {
        let path = ProcessInfo.processInfo.environment["HOLO_SCRIPT"] ?? ""
        let text = try String(contentsOfFile: path, encoding: .utf8)
        var app = XCUIApplication(bundleIdentifier: "dev.holomanga.ios.probe")
        var launchArgs: [String] = []
        let logPath = URL(fileURLWithPath: out).appendingPathComponent("app.log").path
        func point(_ x: Double, _ y: Double) -> XCUICoordinate { app.coordinate(withNormalizedOffset: CGVector(dx: x, dy: y)) }
        for raw in text.split(separator: "\n") {
            let line = raw.trimmingCharacters(in: .whitespaces)
            if line.isEmpty || line.hasPrefix("#") { continue }
            let w = line.split(separator: " ", maxSplits: 1).map(String.init)
            let cmd = w[0]
            let rest = w.count > 1 ? w[1] : ""
            let n = rest.split(separator: " ").map { Double($0) ?? 0 }
            switch cmd {
            case "launch":
                app.terminate()
                launchArgs = rest.split(separator: " ").map(String.init)
                app.launchArguments = launchArgs + ["--log-file=" + logPath]
                app.launch()
                wait(7)
            case "relaunch":
                app.terminate()
                app.launchArguments = launchArgs + ["--log-file=" + logPath]
                app.launch()
                wait(7)
            case "terminate": app.terminate()
            case "tap": point(n[0], n[1]).tap()
            case "dtap": point(n[0], n[1]).doubleTap()
            case "long": point(n[0], n[1]).press(forDuration: 1.2)
            case "drag": point(n[0], n[1]).press(forDuration: n.count > 4 ? n[4] : 0.05, thenDragTo: point(n[2], n[3]))
            case "pinch": app.pinch(withScale: CGFloat(n[0]), velocity: n[0] < 1 ? -1 : 1)
            case "type": app.typeText(rest)
            case "typef":
                let f = app.textFields.firstMatch
                XCTAssertTrue(f.waitForExistence(timeout: 5), "a text field")
                f.typeText(rest)
            case "return": app.textFields.firstMatch.typeText("\n")
            case "wait": wait(n[0])
            case "taplabel":
                // A control or row of the app or of the system sheet laid over it, by its words.
                let q = NSPredicate(format: "label == %@", rest)
                let el = app.descendants(matching: .any).matching(q).firstMatch
                XCTAssertTrue(el.waitForExistence(timeout: 10), "something labelled \(rest)")
                el.tap()
            case "dumpx":
                // The tree of another app (the system's file sheet may be drawn by one): `dumpx <bundle id> <file>`.
                let parts = rest.split(separator: " ").map(String.init)
                let other = XCUIApplication(bundleIdentifier: parts[0])
                try? other.debugDescription.write(toFile: URL(fileURLWithPath: out).appendingPathComponent(parts[1] + ".txt").path, atomically: true, encoding: .utf8)
            case "tapx":
                // `tapx <bundle id> <label>`: a control of another app, by its words (waits up to 10 s).
                let parts = rest.split(separator: " ", maxSplits: 1).map(String.init)
                let other = XCUIApplication(bundleIdentifier: parts[0])
                let q = NSPredicate(format: "label == %@", parts[1])
                let el = other.descendants(matching: .any).matching(q).firstMatch
                XCTAssertTrue(el.waitForExistence(timeout: 10), "something labelled \(parts[1]) in \(parts[0])")
                el.tap()
            case "tapxc":
                // Like `tapx`, but the label only has to contain the words.
                let parts = rest.split(separator: " ", maxSplits: 1).map(String.init)
                let other = XCUIApplication(bundleIdentifier: parts[0])
                let q = NSPredicate(format: "label CONTAINS %@", parts[1])
                let el = other.descendants(matching: .any).matching(q).firstMatch
                XCTAssertTrue(el.waitForExistence(timeout: 10), "something labelled like \(parts[1]) in \(parts[0])")
                el.tap()
            case "dtapx":
                // Like `tapx` with a double tap (a folder in the system's file sheet opens that way when one tap only selects).
                let parts = rest.split(separator: " ", maxSplits: 1).map(String.init)
                let other = XCUIApplication(bundleIdentifier: parts[0])
                let q = NSPredicate(format: "label == %@", parts[1])
                let el = other.descendants(matching: .any).matching(q).firstMatch
                XCTAssertTrue(el.waitForExistence(timeout: 10), "something labelled \(parts[1]) in \(parts[0])")
                el.doubleTap()
            case "typex":
                // `typex <bundle id> <words>`: words typed into the search line of another app (the system's file sheet).
                let parts = rest.split(separator: " ", maxSplits: 1).map(String.init)
                let other = XCUIApplication(bundleIdentifier: parts[0])
                let f = other.searchFields.firstMatch
                XCTAssertTrue(f.waitForExistence(timeout: 10), "a search line in \(parts[0])")
                f.tap()
                f.typeText(parts[1])
            case "tapxat":
                // `tapxat <bundle id> <label starts with>`: a touch on the middle of the thing (for the file sheet's cells, which ignore a plain tap).
                let parts = rest.split(separator: " ", maxSplits: 1).map(String.init)
                let other = XCUIApplication(bundleIdentifier: parts[0])
                let q = NSPredicate(format: "label BEGINSWITH %@", parts[1])
                let el = other.descendants(matching: .any).matching(q).firstMatch
                XCTAssertTrue(el.waitForExistence(timeout: 10), "something labelled like \(parts[1]) in \(parts[0])")
                let fr = el.frame
                other.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: fr.midX, dy: fr.minY + 40)).doubleTap()
            case "openx":
                // Brings another app (for example the Files app) to the front: `openx <bundle id>`.
                XCUIApplication(bundleIdentifier: rest).activate()
                wait(3)
            case "expect_label":
                let q = NSPredicate(format: "label CONTAINS %@", rest)
                XCTAssertTrue(app.descendants(matching: .any).matching(q).firstMatch.waitForExistence(timeout: 10), "something labelled \(rest)")
            case "dump": try? app.debugDescription.write(toFile: URL(fileURLWithPath: out).appendingPathComponent(rest + ".txt").path, atomically: true, encoding: .utf8)
            case "shot": shot(rest)
            case "orient":
                XCUIDevice.shared.orientation = rest == "landscape" ? .landscapeLeft : .portrait
                wait(2)
            case "expect_background":
                XCTAssertEqual(app.state != .runningForeground, n[0] == 1, "app in the background \(rest)")
            case "home": XCUIDevice.shared.press(.home)
            case "activate": app.activate()
            case "allow":
                // The system's "Open in Holo Manga?" question that a link to the app raises.
                let sb = XCUIApplication(bundleIdentifier: "com.apple.springboard")
                let b = sb.buttons["Open"]
                if b.waitForExistence(timeout: 15) { b.tap() }
                wait(2)
            case "expect_keyboard": XCTAssertEqual(app.keyboards.firstMatch.exists, n[0] == 1, "keyboard \(rest)")
            case "expect_field": XCTAssertEqual(app.textFields.firstMatch.value as? String, rest)
            default: XCTFail("unknown command \(line)")
            }
        }
    }
}
