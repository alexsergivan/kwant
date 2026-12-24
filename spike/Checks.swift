// The six added checks. Appended to Harness.swift (without its main section) at build time, so it
// uses the same helpers, and a mistake here can't cost the first measurements.
//
//   checks <mode> <outdir> - <fixtures dir> [window sharing]
//   mode: share|saved|mailsetup|mailsender|mailsent|bigtable|finder|ide-vscode|ide-xcode|displays
//         window|table (the child processes the checks point at)
import CoreImage
import CoreMedia

// MARK: - tree helpers

struct Node { let el: AXUIElement; let role: String; let subrole: String; let text: [String: String]; let frame: CGRect; let path: String }

/// Breadth first, bounded, and never into a table.
func tree(_ roots: [AXUIElement], _ limit: Int, _ skipTables: Bool = true) -> [Node] {
    var out: [Node] = []
    var queue: [(AXUIElement, String)] = roots.map { ($0, "") }
    var next = 0
    while next < queue.count && out.count < limit {
        let (el, path) = queue[next]; next += 1
        let role = axString(el, kAXRoleAttribute) ?? ""
        var text: [String: String] = [:]
        for a in ["AXTitle", "AXValue", "AXDescription", "AXIdentifier", "AXPlaceholderValue", "AXHelp"] {
            if let s = axString(el, a), !s.isEmpty { text[a] = String(s.prefix(160)) }
        }
        out.append(Node(el: el, role: role, subrole: axString(el, kAXSubroleAttribute) ?? "", text: text, frame: axFrame(el) ?? .zero, path: path))
        if skipTables && tableRoles.contains(role) { continue }
        for c in axKids(el, 200) { queue.append((c, "\(path)/\(role)")) }
    }
    return out
}
func allText(_ n: Node) -> String { n.text.values.joined(separator: " ") }
func line(_ n: Node) -> String {
    "\(n.role) \(n.subrole) \(n.text.sorted { $0.key < $1.key }.map { "\($0.key)=\($0.value)" }.joined(separator: " | ")) \(rectList(n.frame))"
}
func dumpTree(_ roots: [AXUIElement], _ file: String) {
    try? tree(roots, 700).map(line).joined(separator: "\n").write(toFile: "\(outDir)/\(file)", atomically: true, encoding: .utf8)
}
func screenShot(_ name: String) { run("/usr/sbin/screencapture", ["-x", "\(outDir)/\(name).png"]) }

func appElement(_ bundle: String) -> (AXUIElement, pid_t)? {
    for _ in 0..<60 {
        if let a = runningApp(bundle), mainWindow(a.processIdentifier) != nil {
            let ax = AXUIElementCreateApplication(a.processIdentifier)
            AXUIElementSetMessagingTimeout(ax, 1.0)
            return (ax, a.processIdentifier)
        }
        usleep(500_000)
    }
    return nil
}

func focusWindow(_ app: AXUIElement) -> AXUIElement? { axElement(app, kAXFocusedWindowAttribute) ?? axElement(app, kAXMainWindowAttribute) }

// MARK: - notifications

enum Events {
    static var list: [(UInt64, String)] = []
    static let lock = NSLock()
    static var keep: [AXObserver] = []
    static func add(_ s: String) { lock.lock(); list.append((nowNs(), s)); lock.unlock() }
    static func since(_ t: UInt64) -> [String] {
        lock.lock(); defer { lock.unlock() }
        return list.filter { $0.0 >= t }.prefix(60).map { "+\(Int(Double($0.0 - t) / 1e6))ms \($0.1)" }
    }
}

let axNames = ["AXValueChanged", "AXTitleChanged", "AXWindowCreated", "AXUIElementDestroyed", "AXFocusedUIElementChanged",
               "AXFocusedWindowChanged", "AXMainWindowChanged", "AXSheetCreated", "AXDrawerCreated", "AXLayoutChanged",
               "AXAnnouncementRequested", "AXMenuItemSelected", "AXRowCountChanged", "AXSelectedTextChanged"]

func observe(_ pid: pid_t, _ elements: [AXUIElement]) -> [String: Int] {
    var observer: AXObserver?
    let callback: AXObserverCallback = { _, element, name, _ in
        var role: CFTypeRef?, title: CFTypeRef?
        AXUIElementCopyAttributeValue(element, "AXRole" as CFString, &role)
        AXUIElementCopyAttributeValue(element, "AXTitle" as CFString, &title)
        Events.add("\(name as String) \((role as? String) ?? "") \(((title as? String) ?? "").prefix(60))")
    }
    guard AXObserverCreate(pid, callback, &observer) == .success, let o = observer else { return [:] }
    var refused: [String: Int] = [:]
    for el in elements {
        for n in axNames {
            let e = AXObserverAddNotification(o, el, n as CFString, nil)
            if e != .success && e != .notificationAlreadyRegistered { refused[n] = Int(e.rawValue) }
        }
    }
    CFRunLoopAddSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(o), .defaultMode)
    Events.keep.append(o)
    return refused
}

/// What a "did they save or send?" check could read from the focused window.
func dirtyState(_ app: AXUIElement) -> [String: Any] {
    guard let w = focusWindow(app) else { return ["window": "none"] }
    var o: [String: Any] = ["title": axString(w, kAXTitleAttribute) ?? "", "document": axString(w, "AXDocument") ?? ""]
    if let close = axElement(w, kAXCloseButtonAttribute), let e = axValue(close, "AXEdited") as? NSNumber { o["close_button_edited"] = e.boolValue }
    if let m = axValue(w, "AXModified") as? NSNumber { o["window_modified"] = m.boolValue }
    return o
}

// MARK: - saved (TextEdit)

func checkSaved() {
    let file = "\(fixtureDir)/save-me.txt"
    try? "Order 4101 ships to Lisbon on Monday morning\n".write(toFile: file, atomically: true, encoding: .utf8)
    lsopen(["-a", "TextEdit", file]); sleep(4)
    guard let foundApp = appElement("com.apple.TextEdit") else { report["error"] = "TextEdit didn't start"; return }
    let (app, pid) = foundApp
    front(app); sleep(1)
    var targets = [app]
    if let w = focusWindow(app) { targets.append(w); targets += tree([w], 60).filter { $0.role == "AXTextArea" }.map { $0.el } }
    report["notifications_refused"] = observe(pid, targets)
    func modified() -> Double { ((try? FileManager.default.attributesOfItem(atPath: file))?[.modificationDate] as? Date)?.timeIntervalSince1970 ?? 0 }
    func watch(_ name: String, _ seconds: Int, _ act: () -> Void) {
        let before = dirtyState(app), m = modified()
        let t = nowNs()
        act()
        var states: [String] = []
        var last = ""
        for _ in 0..<(seconds * 10) {
            let s = dirtyState(app)
            let d = "edited=\(s["close_button_edited"] ?? "?") title=\(s["title"] ?? "")"
            if d != last { states.append("+\(Int(msSince(t)))ms \(d)"); last = d }
            usleep(100_000)
        }
        report[name] = ["before": before, "after": dirtyState(app), "states": states, "file_written": modified() != m, "notifications": Events.since(t)] as [String: Any]
        saveReport()
    }
    watch("typed", 4) { typeText("changed ") }
    watch("user_saves", 4) { chord(1, .maskCommand) }
    watch("typed_again_then_autosave_alone", 40) { typeText("again ") }
    watch("user_saves_with_nothing_changed", 3) { chord(1, .maskCommand) }
}

// MARK: - Mail

struct Field { let n: Node; let label: String }
/// Text fields with whatever names them: their own attributes, or the static text to their left.
func fields(_ nodes: [Node]) -> [Field] {
    let texts = nodes.filter { $0.role == "AXStaticText" }
    return nodes.filter { $0.role == "AXTextField" || $0.role == "AXComboBox" }.map { f -> Field in
        var label = [f.text["AXTitle"], f.text["AXDescription"], f.text["AXPlaceholderValue"]].compactMap { $0 }.joined(separator: " ")
        if let t = axElement(f.el, "AXTitleUIElement") { label += " " + (axString(t, kAXValueAttribute) ?? axString(t, kAXTitleAttribute) ?? "") }
        let left = texts.filter { abs($0.frame.midY - f.frame.midY) < 12 && $0.frame.maxX <= f.frame.minX + 6 }.max { $0.frame.maxX < $1.frame.maxX }
        if let l = left { label += " " + allText(l) }
        return Field(n: f, label: label.lowercased())
    }
}
func fill(_ f: Field, _ value: String) {
    AXUIElementSetAttributeValue(f.n.el, kAXFocusedAttribute as CFString, kCFBooleanTrue)
    usleep(300_000)
    chord(0, .maskCommand)
    typeText(value)
    usleep(300_000)
    if f.n.subrole != "AXSecureTextField" && (axString(f.n.el, kAXValueAttribute) ?? "") != value {
        AXUIElementSetAttributeValue(f.n.el, kAXValueAttribute as CFString, value as CFString)
    }
}
func press(_ el: AXUIElement) { AXUIElementPerformAction(el, kAXPressAction as CFString) }
func mailWindows(_ app: AXUIElement) -> [AXUIElement] { axChildren(app, kAXWindowsAttribute) }
func mailShows(_ app: AXUIElement, _ pid: pid_t, _ word: String) -> Bool {
    if tree(mailWindows(app), 500, false).contains(where: { allText($0).contains(word) }) { return true }
    guard let w = mainWindow(pid), let c = shareable(), let d = c.displays.first,
          let img = capture(SCContentFilter(display: d, excludingWindows: []), w.bounds.intersection(CGDisplayBounds(CGMainDisplayID())), 1) else { return false }
    return ocr(img, fast: false).contains(where: { $0.0.contains(word) })
}

/// Adds the local test account through Mail's own setup sheets, pressing what a person would.
func checkMailSetup() {
    lsopen(["-a", "Mail"]); sleep(12)
    guard let foundApp = appElement("com.apple.mail") else { report["error"] = "Mail didn't start"; screenShot("mail-setup-none"); return }
    let (app, pid) = foundApp
    front(app)
    var steps: [String] = []
    for step in 0..<18 {
        sleep(4)
        let nodes = tree(mailWindows(app), 600, false)
        dumpTree(mailWindows(app), "mail-setup-\(step).txt")
        screenShot("mail-setup-\(step)")
        let inputs = fields(nodes)
        let buttons = nodes.filter { $0.role == "AXButton" }
        if inputs.isEmpty && mailShows(app, pid, "Shipping board") {
            report["account"] = "added"
            FileManager.default.createFile(atPath: "\(fixtureDir)/mail-account", contents: nil)
            break
        }
        if let link = nodes.first(where: { $0.role == "AXLink" && allText($0).contains("choose from a list") }) {
            press(link.el); steps.append("\(step): opened the provider list")
            report["steps"] = steps
            continue
        }
        if let other = nodes.first(where: { ($0.role == "AXRadioButton" || $0.role == "AXCheckBox") && allText($0).contains("Other Mail") }) {
            press(other.el); clickAt(CGPoint(x: other.frame.midX, y: other.frame.midY)); steps.append("\(step): chose Other Mail Account"); sleep(1)
        }
        var filled: [String] = []
        for f in inputs {
            let secure = f.n.subrole == "AXSecureTextField" || f.label.contains("password")
            var value: String?
            if secure { value = "spikepw" }
            else if f.label.contains("user name") || f.label.contains("username") { value = "sam" }
            else if f.label.contains("incoming") || f.label.contains("outgoing") || f.label.contains("server") { value = "localhost" }
            else if f.label.contains("email") { value = "sam@mail.test" }
            else if f.label.contains("name") { value = "Sam Spike" }
            if let v = value { fill(f, v); filled.append(f.label) }
        }
        if !filled.isEmpty { steps.append("\(step): filled \(filled)") }
        var pressed = false
        for title in ["Sign In", "Sign in", "Connect", "Continue", "Done", "Next", "OK"] {
            let all = tree(mailWindows(app), 600).filter { $0.role == "AXButton" }
            if let b = all.first(where: { ($0.text["AXTitle"] ?? $0.text["AXDescription"] ?? "") == title && (axValue($0.el, "AXEnabled") as? NSNumber)?.boolValue != false }) {
                press(b.el); steps.append("\(step): pressed \(title)"); pressed = true
                break
            }
        }
        if !pressed { steps.append("\(step): nothing to press; buttons \(buttons.map { $0.text["AXTitle"] ?? "" }.filter { !$0.isEmpty })") }
        report["steps"] = steps
        saveReport()
    }
    report["steps"] = steps
    if report["account"] == nil { report["account"] = "not added" }
}

/// 1. The sender of the open message, from accessibility.
func checkMailSender() {
    let account = FileManager.default.fileExists(atPath: "\(fixtureDir)/mail-account")
    report["account"] = account
    lsopen(account ? ["-a", "Mail"] : ["-a", "Mail", "\(fixtureDir)/mail.eml"]); sleep(12)
    guard let foundApp = appElement("com.apple.mail") else { report["error"] = "Mail has no window"; screenShot("mail-sender"); return }
    let (app, _) = foundApp
    front(app)
    if account { chord(125, []); sleep(5) }
    screenShot("mail-sender")
    dumpTree(mailWindows(app), "mail-sender.txt")
    var t = nowNs()
    let nodes = tree(mailWindows(app), 1500)
    report["walk_ms"] = r1(msSince(t))
    report["nodes"] = nodes.count
    let found = nodes.filter { let s = allText($0).lowercased(); return s.contains("novak") || s.contains("ana@") }
    report["sender_elements"] = found.prefix(30).map { "\($0.path) \(line($0))" }
    report["full_address_present"] = nodes.contains { allText($0).contains("ana@mail.test") }
    report["display_name_present"] = nodes.contains { allText($0).contains("Ana Novak") }
    if let first = found.first(where: { !$0.frame.isEmpty }) {
        t = nowNs()
        let h = hit(app, CGPoint(x: first.frame.midX, y: first.frame.midY))
        report["hit_on_sender_ms"] = r1(msSince(t))
        report["hit_on_sender"] = h.map { el -> String in "\(axString(el, kAXRoleAttribute) ?? "") \(elementText(el).prefix(120))" } ?? "nothing"
    }
}

/// 3. What Mail tells an observer when a message is sent, saved as a draft, or thrown away.
func checkMailSent() {
    guard FileManager.default.fileExists(atPath: "\(fixtureDir)/mail-account") else { report["not_measured"] = "no Mail account on the runner"; return }
    lsopen(["-a", "Mail"]); sleep(8)
    guard let foundApp = appElement("com.apple.mail") else { report["error"] = "Mail has no window"; return }
    let (app, pid) = foundApp
    front(app); sleep(1)
    report["notifications_refused"] = observe(pid, [app])
    DistributedNotificationCenter.default().addObserver(forName: nil, object: nil, queue: nil) { n in
        if n.name.rawValue.lowercased().contains("mail") { Events.add("distributed \(n.name.rawValue)") }
    }
    for scenario in ["send", "save_draft", "discard"] {
        var o: [String: Any] = [:]
        front(app)
        let before = mailWindows(app).count
        chord(kN, .maskCommand); sleep(3)
        let inputs = fields(tree(mailWindows(app), 600))
        o["compose_fields"] = inputs.map { $0.label }
        typeText("ana@mail.test"); usleep(500_000); key(48, true); key(48, false); usleep(300_000)
        if let s = inputs.first(where: { $0.label.contains("subject") }) { fill(s, "Spike \(scenario)"); key(48, true); key(48, false); usleep(300_000) }
        typeText("Order 4101 ships to Lisbon."); sleep(1)
        if let w = focusWindow(app) { _ = observe(pid, [w]) }
        o["draft_state"] = dirtyState(app)
        o["windows"] = ["before": before, "composing": mailWindows(app).count]
        screenShot("mail-\(scenario)-composing")
        let t = nowNs()
        switch scenario {
        case "send": chord(2, [.maskCommand, .maskShift])
        case "save_draft":
            chord(1, .maskCommand); sleep(3)
            o["after_cmd_s"] = ["state": dirtyState(app), "notifications": Events.since(t)] as [String: Any]
            chord(13, .maskCommand)
        default:
            chord(13, .maskCommand); sleep(2)
            if let b = tree(mailWindows(app), 600).first(where: { $0.role == "AXButton" && ["Don’t Save", "Don't Save", "Delete"].contains($0.text["AXTitle"] ?? "") }) {
                press(b.el); o["discard_button"] = b.text["AXTitle"] ?? ""
            }
        }
        sleep(8)
        o["notifications"] = Events.since(t)
        o["windows_after"] = mailWindows(app).count
        screenShot("mail-\(scenario)-after")
        report[scenario] = o
        saveReport()
    }
}

// MARK: - windows of our own

let childSecret = "PEEKSECRET 9931"

final class BigNode: NSObject {
    let name: String
    let kids: [BigNode]
    init(_ name: String, _ kids: [BigNode]) { self.name = name; self.kids = kids }
}
final class BigData: NSObject, NSTableViewDataSource, NSOutlineViewDataSource {
    let roots: [BigNode] = (0..<200).map { i in BigNode("package \(i)", (0..<100).map { j in BigNode("Order \(i)-\(j)", []) }) }
    func numberOfRows(in tableView: NSTableView) -> Int { 20000 }
    func tableView(_ tableView: NSTableView, objectValueFor tableColumn: NSTableColumn?, row: Int) -> Any? { "Order \(row) c\(tableColumn?.identifier.rawValue ?? "")" }
    func outlineView(_ outlineView: NSOutlineView, numberOfChildrenOfItem item: Any?) -> Int { (item as? BigNode)?.kids.count ?? roots.count }
    func outlineView(_ outlineView: NSOutlineView, child index: Int, ofItem item: Any?) -> Any { (item as? BigNode)?.kids[index] ?? roots[index] }
    func outlineView(_ outlineView: NSOutlineView, isItemExpandable item: Any) -> Bool { !((item as? BigNode)?.kids.isEmpty ?? true) }
    func outlineView(_ outlineView: NSOutlineView, objectValueFor tableColumn: NSTableColumn?, byItem item: Any?) -> Any? { (item as? BigNode)?.name }
}
var childKeep: [AnyObject] = []

/// A floating window like the answer card, with the given sharing type.
@MainActor func childWindow(_ sharing: String) {
    let w = NSPanel(contentRect: NSRect(x: 200, y: 200, width: 360, height: 200), styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
    w.level = .floating
    w.backgroundColor = NSColor(srgbRed: 1, green: 0, blue: 1, alpha: 1)
    let label = NSTextField(labelWithString: childSecret)
    label.font = .boldSystemFont(ofSize: 28)
    label.frame = NSRect(x: 30, y: 80, width: 320, height: 40)
    w.contentView?.addSubview(label)
    if sharing == "none" { w.sharingType = .none }
    w.orderFrontRegardless()
    childKeep = [w]
}

/// A table of 20,000 rows and an outline of 20,200, the case that must not be walked cell by cell.
@MainActor func childTable() {
    let data = BigData()
    let w = NSWindow(contentRect: NSRect(x: 60, y: 120, width: 900, height: 500), styleMask: [.titled, .closable], backing: .buffered, defer: false)
    w.title = "Big table"
    func scroll(_ view: NSTableView, _ x: CGFloat, _ columns: Int) -> NSScrollView {
        for i in 0..<columns {
            let c = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("\(i)"))
            c.width = columns == 1 ? 280 : 98
            view.addTableColumn(c)
            if i == 0, let outline = view as? NSOutlineView { outline.outlineTableColumn = c }
        }
        let s = NSScrollView(frame: NSRect(x: x, y: 0, width: columns == 1 ? 300 : 600, height: 500))
        s.documentView = view
        s.hasVerticalScroller = true
        return s
    }
    let table = NSTableView()
    table.dataSource = data
    let outline = NSOutlineView()
    outline.dataSource = data
    w.contentView?.addSubview(scroll(table, 0, 6))
    w.contentView?.addSubview(scroll(outline, 600, 1))
    outline.expandItem(nil, expandChildren: true)
    w.makeKeyAndOrderFront(nil)
    NSApp.activate(ignoringOtherApps: true)
    w.makeFirstResponder(table)
    childKeep = [w, data]
}

func startChild(_ args: [String]) -> Process {
    let p = Process()
    p.executableURL = Bundle.main.executableURL
    p.arguments = args
    try? p.run()
    return p
}

// MARK: - 2. screen sharing and screenshots

final class OneFrame: NSObject, SCStreamOutput {
    let done = DispatchSemaphore(value: 0)
    var image: CGImage?
    func stream(_ stream: SCStream, didOutputSampleBuffer sampleBuffer: CMSampleBuffer, of type: SCStreamOutputType) {
        guard image == nil, let pixels = sampleBuffer.imageBuffer else { return }
        let ci = CIImage(cvImageBuffer: pixels)
        image = CIContext().createCGImage(ci, from: ci.extent)
        done.signal()
    }
}
/// What screen-sharing apps use: a running stream of the display.
func streamFrame(_ filter: SCContentFilter, _ size: CGSize) -> CGImage? {
    let cfg = SCStreamConfiguration()
    cfg.width = Int(size.width)
    cfg.height = Int(size.height)
    let out = OneFrame()
    let stream = SCStream(filter: filter, configuration: cfg, delegate: nil)
    do { try stream.addStreamOutput(out, type: .screen, sampleHandlerQueue: DispatchQueue(label: "frames")) } catch { log("stream: \(error)"); return nil }
    let sem = DispatchSemaphore(value: 0)
    stream.startCapture { e in if let e = e { log("stream start: \(e)") }; sem.signal() }
    _ = sem.wait(timeout: .now() + 10)
    _ = out.done.wait(timeout: .now() + 10)
    stream.stopCapture { _ in sem.signal() }
    _ = sem.wait(timeout: .now() + 10)
    return out.image
}
func showsWindow(_ img: CGImage?) -> String {
    guard let img = img else { return "no picture" }
    let found = ocr(img, fast: false).contains(where: { norm($0.0).contains("peeksecret") })
    return found ? "VISIBLE" : "hidden"
}

func checkShare() {
    let disp = CGDisplayBounds(CGMainDisplayID())
    for sharing in ["readOnly", "none"] {
        let child = startChild(["window", outDir, "-", fixtureDir, sharing])
        sleep(4)
        var o: [String: Any] = [:]
        if let c = shareable(), let d = c.displays.first {
            o["listed_by_screencapturekit"] = c.windows.contains { $0.owningApplication?.processID == child.processIdentifier }
            let filter = SCContentFilter(display: d, excludingWindows: [])
            let shot = capture(filter, disp, 1)
            o["screencapturekit_screenshot"] = showsWindow(shot)
            if let s = shot { savePNG(s, "\(outDir)/share-\(sharing)-sck.png") }
            o["screencapturekit_stream"] = showsWindow(streamFrame(filter, disp.size))
            if let w = c.windows.first(where: { $0.owningApplication?.processID == child.processIdentifier }) {
                o["screencapturekit_single_window"] = showsWindow(capture(SCContentFilter(desktopIndependentWindow: w), CGRect(x: 0, y: 0, width: w.frame.width, height: w.frame.height), 1))
            }
        }
        let file = "\(outDir)/share-\(sharing)-screencapture.png"
        run("/usr/sbin/screencapture", ["-x", file])
        o["screencapture_command"] = showsWindow(NSImage(contentsOfFile: file)?.cgImage(forProposedRect: nil, context: nil, hints: nil))
        report["sharing_\(sharing)"] = o
        saveReport()
        child.terminate()
        sleep(1)
    }
}

// MARK: - 4. a bounded walk over large tables and trees

func focusFacts(_ app: AXUIElement) -> String {
    let front = NSWorkspace.shared.frontmostApplication?.processIdentifier ?? 0
    var focus = "none"
    if let f = axElement(app, kAXFocusedUIElementAttribute) { focus = "\(axString(f, kAXRoleAttribute) ?? "") \(rectList(axFrame(f) ?? .zero))" }
    let window = focusWindow(app).flatMap { axString($0, kAXTitleAttribute) } ?? ""
    let mouse = CGEvent(source: nil)?.location ?? .zero
    return "front=\(front) focus=\(focus) window=\(window) pointer=\(Int(mouse.x)),\(Int(mouse.y))"
}

/// How many rows each table or outline in the window holds, asked as a count, never listed.
func tableSizes(_ w: AXUIElement) -> [[String: Any]] {
    tree([w], 400).filter { tableRoles.contains($0.role) }.map { n -> [String: Any] in
        var rows: CFIndex = -1
        AXUIElementGetAttributeValueCount(n.el, "AXRows" as CFString, &rows)
        return ["role": n.role, "rows": Int(rows), "frame": rectList(n.frame), "name": allText(n)]
    }
}

/// The walk from the window itself, then at points in it, with the product's caps.
func boundedWalk(_ app: AXUIElement, _ pid: pid_t, _ name: String, _ points: [CGPoint]) {
    // set on the system-wide element it covers every element this process asks, not the app's alone
    AXUIElementSetMessagingTimeout(AXUIElementCreateSystemWide(), 0.1)
    AXUIElementSetMessagingTimeout(app, 0.1)
    guard let w = focusWindow(app) else { report[name] = ["error": "no window"]; return }
    _ = observe(pid, [app])
    sleep(1)
    let before = focusFacts(app)
    let t0 = nowNs()
    var tw: [Double] = [], nodes: [Double] = [], chars: [Double] = []
    var tables = 0, truncated = 0
    for _ in 0..<30 {
        let t = nowNs()
        var r = Read(deadline: t + 150_000_000, point: points.first ?? .zero)
        var out: [String] = []
        r.subtree(w, 0, &out)
        tw.append(msSince(t)); nodes.append(Double(r.nodes)); chars.append(Double(r.chars))
        tables = r.tablesSkipped
        if r.truncated { truncated += 1 }
    }
    var th: [Double] = [], tr: [Double] = [], rows: [String] = []
    for n in 0..<60 where !points.isEmpty {
        let p = points[n % points.count]
        var t = nowNs()
        let h = hitInfo(app, p)
        th.append(msSince(t))
        if let h = h {
            t = nowNs()
            let r = Read.around(deepen(h.0, p), p)
            tr.append(msSince(t))
            if n < points.count { rows.append("\(h.1): \(r.nodes) nodes, \(String(r.text.prefix(80)))") }
        }
    }
    let after = focusFacts(app)
    let moved = Events.since(t0).filter { $0.contains("Focused") }
    var o: [String: Any] = [:]
    o["cap"] = ["nodes": 200, "chars": 4000, "ms": 150]
    o["first_walk_ms"] = r1(tw.first ?? -1)
    o["walks_over_150ms"] = tw.filter { $0 > 150 }.count
    o["reads_over_150ms"] = tr.filter { $0 > 150 }.count
    o["tables_in_window"] = tableSizes(w)
    o["window_walk_ms"] = stats(tw)
    o["nodes"] = stats(nodes)
    o["chars"] = stats(chars)
    o["tables_met_and_not_listed"] = tables
    o["truncated"] = truncated
    o["hit_ms"] = stats(th)
    o["read_at_point_ms"] = stats(tr)
    o["reads"] = rows
    o["focus_before"] = before
    o["focus_after"] = after
    o["focus_unchanged"] = before == after
    o["focus_notifications"] = moved
    report[name] = o
    saveReport()
}

func checkBigTable() {
    let child = startChild(["table", outDir, "-", fixtureDir])
    sleep(10)
    defer { child.terminate() }
    let app = AXUIElementCreateApplication(child.processIdentifier)
    AXUIElementSetMessagingTimeout(app, 1.0)
    guard let w = mainWindow(child.processIdentifier) else { report["error"] = "no window"; return }
    screenShot("bigtable")
    let b = w.bounds
    var points: [CGPoint] = []
    for (dx, dy) in [(40, 60), (340, 200), (700, 100), (750, 300)] { points.append(CGPoint(x: b.minX + CGFloat(dx), y: b.minY + CGFloat(dy))) }
    boundedWalk(app, child.processIdentifier, "appkit_20k_rows", points)
}

/// Finder in list view on a folder of 20,000 files.
func checkFinder() {
    let dir = "\(fixtureDir)/many"
    try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
    for i in 1...20000 { FileManager.default.createFile(atPath: String(format: "%@/order-%05d.txt", dir, i), contents: nil) }
    report["files"] = (try? FileManager.default.contentsOfDirectory(atPath: dir).count) ?? 0
    lsopen(["-a", "Finder", dir]); sleep(8)
    guard let foundApp = appElement("com.apple.finder") else { report["error"] = "Finder has no window"; screenShot("finder-none"); return }
    let (app, pid) = foundApp
    front(app)
    chord(19, .maskCommand); sleep(2) // View as List
    if let w = focusWindow(app) {
        var pos = CGPoint(x: 40, y: 40), size = CGSize(width: 900, height: 600)
        AXUIElementSetAttributeValue(w, kAXPositionAttribute as CFString, AXValueCreate(.cgPoint, &pos)!)
        AXUIElementSetAttributeValue(w, kAXSizeAttribute as CFString, AXValueCreate(.cgSize, &size)!)
    }
    sleep(25)
    front(app)
    screenShot("finder-list")
    guard let w = mainWindow(pid) else { report["error"] = "no window"; return }
    let b = w.bounds
    // four rows of the name column and one in the sidebar
    var points: [CGPoint] = []
    for dy in [150, 230, 310, 390] { points.append(CGPoint(x: b.minX + 300, y: b.minY + CGFloat(dy))) }
    points.append(CGPoint(x: b.minX + 60, y: b.minY + 160))
    boundedWalk(app, pid, "finder_list_20000_files", points)
    if let fw = focusWindow(app) { dumpTree([fw], "finder.txt") }
}

func checkIDE(_ xcode: Bool) {
    let big = "\(fixtureDir)/big"
    if xcode {
        // opening the folder opens the package as a project
        let xcodeApp = (try? String(contentsOfFile: "\(fixtureDir)/xcode-path", encoding: .utf8))?.trimmingCharacters(in: .whitespacesAndNewlines) ?? "Xcode"
        report["xcode_app"] = xcodeApp
        lsopen(["-a", xcodeApp, big]); sleep(45)
        lsopen(["-a", xcodeApp, "\(big)/Sources/Big/File1500.swift"]); sleep(10)
        chord(38, [.maskCommand, .maskShift]); sleep(6)
    } else {
        lsopen(["-na", "Visual Studio Code", "--args", "--disable-workspace-trust", "--skip-welcome", "--skip-release-notes", "--disable-telemetry", "--new-window", "\(big)/Sources/Big"]); sleep(20)
    }
    let bundle = xcode ? "com.apple.dt.Xcode" : "com.microsoft.VSCode"
    guard let foundApp = appElement(bundle) else { report["error"] = "no window"; screenShot("\(mode)"); return }
    let (app, pid) = foundApp
    front(app); sleep(2)
    if !xcode { AXUIElementSetAttributeValue(app, "AXManualAccessibility" as CFString, kCFBooleanTrue); sleep(8) }
    screenShot("\(mode)")
    guard let w = mainWindow(pid) else { return }
    let b = w.bounds
    // four rows of the file list and the middle of the editor
    var points: [CGPoint] = []
    for dy in [180, 260, 340, 420] { points.append(CGPoint(x: b.minX + 130, y: b.minY + CGFloat(dy))) }
    points.append(CGPoint(x: b.midX, y: b.midY))
    boundedWalk(app, pid, xcode ? "xcode_3000_files" : "vscode_3000_files", points)
    dumpTree([focusWindow(app) ?? app], "\(mode).txt")
    run("/usr/bin/pkill", ["-f", xcode ? "/Xcode[^/]*[.]app/" : "Visual Studio Code.app"])
}

// MARK: - 5. two displays

func checkDisplays() {
    var ids = [CGDirectDisplayID](repeating: 0, count: 8)
    var count: UInt32 = 0
    CGGetActiveDisplayList(8, &ids, &count)
    func scaleOf(_ id: CGDirectDisplayID) -> Double {
        guard let m = CGDisplayCopyDisplayMode(id) else { return 0 }
        return Double(m.pixelWidth) / Double(CGDisplayBounds(id).width)
    }
    report["displays"] = ids.prefix(Int(count)).map { id -> [String: Any] in ["id": Int(id), "bounds": rectList(CGDisplayBounds(id)), "scale": scaleOf(id), "main": id == CGMainDisplayID()] }
    guard let second = ids.prefix(Int(count)).first(where: { $0 != CGMainDisplayID() }) else { report["not_measured"] = "the runner has one display and refused a virtual one"; return }
    let sb = CGDisplayBounds(second)
    lsopen(["-a", "TextEdit", "\(fixtureDir)/doc.txt"]); sleep(4)
    guard let textEdit = appElement("com.apple.TextEdit"), let w = focusWindow(textEdit.0) else { report["error"] = "TextEdit didn't start"; return }
    let (app, pid) = textEdit
    var pos = CGPoint(x: sb.minX + 60, y: sb.minY + 60), size = CGSize(width: 700, height: 650)
    AXUIElementSetAttributeValue(w, kAXPositionAttribute as CFString, AXValueCreate(.cgPoint, &pos)!)
    AXUIElementSetAttributeValue(w, kAXSizeAttribute as CFString, AXValueCreate(.cgSize, &size)!)
    sleep(2); front(app); sleep(1)
    guard let win = mainWindow(pid) else { report["error"] = "no window"; return }
    report["window_on_second"] = sb.contains(CGPoint(x: win.bounds.midX, y: win.bounds.midY))
    report["window"] = rectList(win.bounds)
    guard let c = shareable(), let d = c.displays.first(where: { $0.displayID == second }) else { report["error"] = "second display can't be captured"; return }
    let filter = SCContentFilter(display: d, excludingWindows: [])
    // ScreenCaptureKit takes the rectangle in the display's own coordinates
    let local = win.bounds.intersection(sb).offsetBy(dx: -sb.minX, dy: -sb.minY).integral
    let native = CGFloat(scaleOf(second))
    guard let shot = capture(filter, local, native) else { report["error"] = "capture failed"; return }
    savePNG(shot, "\(outDir)/displays-second.png")
    let seen = ocr(shot, fast: false)
    var tight = 0, loose = 0, off = 0, match = 0, total = 0
    var th: [Double] = []
    for (text, box) in seen {
        guard let k = keysIn(text).first else { continue }
        let truth = CGRect(x: sb.minX + local.minX + box.minX * local.width, y: sb.minY + local.minY + box.minY * local.height, width: box.width * local.width, height: box.height * local.height)
        let p = CGPoint(x: truth.minX + truth.width * 0.3, y: truth.midY)
        total += 1
        let t = nowNs()
        let h = hit(app, p)
        th.append(msSince(t))
        guard let el = h else { off += 1; continue }
        let found = lineRect(deepen(el, p), p)
        if norm(found?.1 ?? "").contains(k) { match += 1 }
        switch grade(found?.0 ?? axFrame(el) ?? .zero, truth) { case "tight": tight += 1; case "loose": loose += 1; default: off += 1 }
    }
    report["second_display"] = ["lines": total, "tight": tight, "loose": loose, "off": off, "line_text_match": match, "hit_ms": stats(th)] as [String: Any]
    var tc: [Double] = [], to: [Double] = []
    for _ in 0..<30 {
        autoreleasepool {
            var t = nowNs()
            guard let img = capture(filter, CGRect(x: local.minX, y: local.minY, width: 600, height: 400), native) else { return }
            tc.append(msSince(t)); t = nowNs()
            _ = ocr(img, fast: true)
            to.append(msSince(t))
        }
    }
    report["capture_native_ms"] = stats(tc)
    report["ocr_native_ms"] = stats(to)
    screenShot("displays-main")
}

// MARK: - main

let nsapp = NSApplication.shared
nsapp.setActivationPolicy(.accessory)
if mode == "window" || mode == "table" {
    let sharing = argv.count > 5 ? argv[5] : "readOnly"
    DispatchQueue.main.async { MainActor.assumeIsolated { if mode == "window" { childWindow(sharing) } else { childTable() } } }
    DispatchQueue.global().asyncAfter(deadline: .now() + 240) { exit(0) }
} else {
    DispatchQueue.global(qos: .userInteractive).async {
        report["dialogs_before"] = clearSystemDialogs()
        switch mode {
        case "share": checkShare()
        case "saved": checkSaved()
        case "mailsetup": checkMailSetup()
        case "mailsender": checkMailSender()
        case "mailsent": checkMailSent()
        case "bigtable": checkBigTable()
        case "finder": checkFinder()
        case "ide-vscode": checkIDE(false)
        case "ide-xcode": checkIDE(true)
        case "displays": checkDisplays()
        default: break
        }
        saveReport()
        log("done \(mode)")
        exit(0)
    }
    DispatchQueue.global().asyncAfter(deadline: .now() + 300) { report["timeout"] = true; saveReport(); exit(3) }
}
nsapp.run()
