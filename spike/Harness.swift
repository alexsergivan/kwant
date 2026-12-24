// screen-help S0 spike (throwaway, never merged). Measures, on a macOS CI runner, what
// "point at something and ask" would cost: the accessibility hit test at a point, a capped read
// of the text around it, a region capture with on-device OCR, and the same reads through
// cua-driver (screen control's helper) started as this app's child.
//
//   harness <mode> <outdir> [driver-path] [file...]
//   mode: textedit|safari|chrome|notes|mail|vscode|slack|keys
import ApplicationServices
import Cocoa
import ScreenCaptureKit
import Vision

let argv = CommandLine.arguments
let mode = argv.count > 1 ? argv[1] : "safari"
let outDir = argv.count > 2 ? argv[2] : "/tmp/spike"
let driverPath = argv.count > 3 ? argv[3] : ""
let fixtureDir = argv.count > 4 ? argv[4] : ""

// MARK: - helpers

func nowNs() -> UInt64 { clock_gettime_nsec_np(CLOCK_UPTIME_RAW) }
func msSince(_ t: UInt64) -> Double { Double(nowNs() - t) / 1e6 }
func r1(_ v: Double) -> Double { (v * 100).rounded() / 100 }

func stats(_ a: [Double]) -> [String: Any] {
    if a.isEmpty { return ["n": 0] }
    let s = a.sorted()
    func p(_ q: Double) -> Double { s[max(0, min(s.count - 1, Int((Double(s.count) * q).rounded(.up)) - 1))] }
    return ["n": s.count, "p50": r1(p(0.50)), "p95": r1(p(0.95)), "max": r1(s.last!), "min": r1(s.first!)]
}

func norm(_ s: String) -> String { String(s.lowercased().unicodeScalars.filter { CharacterSet.alphanumerics.contains($0) }) }

/// The fixtures hold 24 lines, each with the unique words "Order 41NN".
let lineKeys: [String] = (1...24).map { String(format: "order41%02d", $0) }
func keysIn(_ text: String) -> [String] { let n = norm(text); return lineKeys.filter { n.contains($0) } }
let secretMarker = "SECRETPW9931"

var report: [String: Any] = ["mode": mode]
func saveReport() {
    if let d = try? JSONSerialization.data(withJSONObject: report, options: [.prettyPrinted, .sortedKeys]) {
        try? d.write(to: URL(fileURLWithPath: "\(outDir)/\(mode).json"))
    }
}
func log(_ s: String) { print("[\(String(format: "%.1f", Double(nowNs()) / 1e9))] \(s)"); fflush(stdout) }

func footprintMB() -> Double {
    var info = task_vm_info_data_t()
    var count = mach_msg_type_number_t(MemoryLayout<task_vm_info_data_t>.size / MemoryLayout<integer_t>.size)
    let kr = withUnsafeMutablePointer(to: &info) {
        $0.withMemoryRebound(to: integer_t.self, capacity: Int(count)) { task_info(mach_task_self_, task_flavor_t(TASK_VM_INFO), $0, &count) }
    }
    return kr == KERN_SUCCESS ? r1(Double(info.phys_footprint) / 1048576) : -1
}

@discardableResult
func run(_ path: String, _ args: [String]) -> Int32 {
    let p = Process()
    p.executableURL = URL(fileURLWithPath: path)
    p.arguments = args
    do { try p.run() } catch { log("run \(path) failed: \(error)"); return -1 }
    p.waitUntilExit()
    return p.terminationStatus
}

// MARK: - keys

let src = CGEventSource(stateID: .hidSystemState)
func key(_ code: CGKeyCode, _ down: Bool, _ flags: CGEventFlags = [], autorepeat: Bool = false) {
    guard let e = CGEvent(keyboardEventSource: src, virtualKey: code, keyDown: down) else { return }
    e.flags = flags
    if autorepeat { e.setIntegerValueField(.keyboardEventAutorepeat, value: 1) }
    e.post(tap: .cghidEventTap)
}
func chord(_ code: CGKeyCode, _ flags: CGEventFlags) {
    key(code, true, flags); usleep(30_000); key(code, false, flags); usleep(200_000)
}
func typeText(_ s: String) {
    let u = Array(s.utf16)
    var i = 0
    while i < u.count {
        let chunk = Array(u[i..<min(i + 16, u.count)])
        for down in [true, false] {
            guard let e = CGEvent(keyboardEventSource: src, virtualKey: 0, keyDown: down) else { continue }
            e.flags = []
            e.keyboardSetUnicodeString(stringLength: chunk.count, unicodeString: chunk)
            e.post(tap: .cghidEventTap)
        }
        usleep(8_000)
        i += 16
    }
}
let kReturn: CGKeyCode = 36, kEsc: CGKeyCode = 53, kN: CGKeyCode = 45, kL: CGKeyCode = 37

// MARK: - accessibility

func axValue(_ el: AXUIElement, _ name: String) -> CFTypeRef? {
    var v: CFTypeRef?
    return AXUIElementCopyAttributeValue(el, name as CFString, &v) == .success ? v : nil
}
func axString(_ el: AXUIElement, _ name: String) -> String? { axValue(el, name) as? String }
func axElement(_ el: AXUIElement, _ name: String) -> AXUIElement? {
    guard let v = axValue(el, name), CFGetTypeID(v) == AXUIElementGetTypeID() else { return nil }
    return (v as! AXUIElement)
}
func axChildren(_ el: AXUIElement, _ name: String = kAXChildrenAttribute) -> [AXUIElement] { (axValue(el, name) as? [AXUIElement]) ?? [] }
/// Listing these lists cells (walking them froze IntelliJ for another assistant), so nothing does.
let tableRoles: Set<String> = ["AXTable", "AXOutline", "AXGrid", "AXBrowser", "AXColumn"]
/// At most `count` children, fetched by index range.
func axKids(_ el: AXUIElement, _ count: Int) -> [AXUIElement] {
    var out: CFArray?
    guard count > 0, AXUIElementCopyAttributeValues(el, kAXChildrenAttribute as CFString, 0, count, &out) == .success else { return [] }
    return (out as? [AXUIElement]) ?? []
}
func axFrame(_ el: AXUIElement) -> CGRect? {
    guard let p = axValue(el, kAXPositionAttribute), let s = axValue(el, kAXSizeAttribute) else { return nil }
    var pt = CGPoint.zero, sz = CGSize.zero
    guard AXValueGetValue(p as! AXValue, .cgPoint, &pt), AXValueGetValue(s as! AXValue, .cgSize, &sz) else { return nil }
    return CGRect(origin: pt, size: sz)
}
func axMulti(_ el: AXUIElement, _ names: [String]) -> [Any?] {
    var out: CFArray?
    guard AXUIElementCopyMultipleAttributeValues(el, names as CFArray, AXCopyMultipleAttributeOptions(), &out) == .success,
          let arr = out as? [AnyObject] else { return names.map { _ in nil } }
    return arr.map { v -> Any? in
        if CFGetTypeID(v) == AXValueGetTypeID(), AXValueGetType(v as! AXValue) == .axError { return nil }
        if v is NSNull { return nil }
        return v
    }
}

func hit(_ app: AXUIElement, _ p: CGPoint) -> AXUIElement? {
    var out: AXUIElement?
    return AXUIElementCopyElementAtPosition(app, Float(p.x), Float(p.y), &out) == .success ? out : nil
}

/// What an outline needs: the element, its role and frame.
func hitInfo(_ app: AXUIElement, _ p: CGPoint) -> (AXUIElement, String, CGRect)? {
    guard let el = hit(app, p) else { return nil }
    let v = axMulti(el, [kAXRoleAttribute, kAXPositionAttribute, kAXSizeAttribute])
    var pt = CGPoint.zero, sz = CGSize.zero
    if let a = v[1] { AXValueGetValue(a as! AXValue, .cgPoint, &pt) }
    if let a = v[2] { AXValueGetValue(a as! AXValue, .cgSize, &sz) }
    return (el, (v[0] as? String) ?? "?", CGRect(origin: pt, size: sz))
}

/// Walks down from a hit that stopped at a container: the smallest child holding the point.
func deepen(_ el: AXUIElement, _ p: CGPoint) -> AXUIElement {
    var cur = el
    var visited = 0
    for _ in 0..<12 {
        var best: AXUIElement?
        var bestArea = CGFloat.greatestFiniteMagnitude
        if tableRoles.contains(axString(cur, kAXRoleAttribute) ?? "") { break }
        for c in axKids(cur, 80) {
            visited += 1
            if visited > 200 { break }
            if let f = axFrame(c), f.contains(p), f.width * f.height > 0, f.width * f.height < bestArea {
                best = c; bestArea = f.width * f.height
            }
        }
        guard let b = best else { break }
        cur = b
    }
    return cur
}

/// The rectangle of the text line under the point, for elements that hold a lot of text.
func lineRect(_ el: AXUIElement, _ p: CGPoint) -> (CGRect, String)? {
    var pt = p
    guard let pv = AXValueCreate(.cgPoint, &pt) else { return nil }
    var rangeRef: CFTypeRef?
    guard AXUIElementCopyParameterizedAttributeValue(el, "AXRangeForPosition" as CFString, pv, &rangeRef) == .success, let rr = rangeRef else { return nil }
    var range = CFRange()
    guard AXValueGetValue(rr as! AXValue, .cfRange, &range) else { return nil }
    var lineRef: CFTypeRef?
    guard AXUIElementCopyParameterizedAttributeValue(el, "AXLineForIndex" as CFString, NSNumber(value: range.location), &lineRef) == .success, let line = lineRef else { return nil }
    var lr: CFTypeRef?
    guard AXUIElementCopyParameterizedAttributeValue(el, "AXRangeForLine" as CFString, line, &lr) == .success, let lineRange = lr else { return nil }
    var br: CFTypeRef?
    guard AXUIElementCopyParameterizedAttributeValue(el, "AXBoundsForRange" as CFString, lineRange, &br) == .success, let b = br else { return nil }
    var rect = CGRect.zero
    guard AXValueGetValue(b as! AXValue, .cgRect, &rect) else { return nil }
    var sr: CFTypeRef?
    AXUIElementCopyParameterizedAttributeValue(el, "AXStringForRange" as CFString, lineRange, &sr)
    return (rect, (sr as? String) ?? "")
}

/// The capped read: the pointed element first, then its neighbours, outwards, until 4,000
/// characters, 200 nodes or 150 ms. Password fields are never read.
struct Read {
    var before: [String] = [], middle: [String] = [], after: [String] = []
    var nodes = 0, chars = 0, truncated = false, secureSkipped = 0, tablesSkipped = 0
    let deadline: UInt64
    let point: CGPoint
    var text: String { (before + middle + after).joined(separator: "\n") }
    var full: Bool { nodes >= 200 || chars >= 4000 || nowNs() > deadline }

    mutating func own(_ el: AXUIElement) -> ([String], [AXUIElement]) {
        nodes += 1
        let v = axMulti(el, [kAXRoleAttribute, kAXSubroleAttribute, kAXTitleAttribute, kAXDescriptionAttribute, "AXNumberOfCharacters"])
        let role = (v[0] as? String) ?? ""
        let secure = (v[1] as? String) == "AXSecureTextField"
        var parts: [String] = []
        if secure {
            secureSkipped += 1
        } else {
            let n = (v[4] as? Int) ?? 0
            var value: String?
            if n > 4000 {
                var p = point, loc = 0
                var rr: CFTypeRef?
                if let pv = AXValueCreate(.cgPoint, &p), AXUIElementCopyParameterizedAttributeValue(el, "AXRangeForPosition" as CFString, pv, &rr) == .success, let r = rr {
                    var cr = CFRange(); AXValueGetValue(r as! AXValue, .cfRange, &cr); loc = cr.location
                }
                var want = CFRange(location: max(0, loc - 2000), length: 0)
                want.length = min(4000, n - want.location)
                var sr: CFTypeRef?
                if let wv = AXValueCreate(.cfRange, &want), AXUIElementCopyParameterizedAttributeValue(el, "AXStringForRange" as CFString, wv, &sr) == .success {
                    value = sr as? String
                }
            } else {
                value = axString(el, kAXValueAttribute)
            }
            for s in [value, v[2] as? String, v[3] as? String] {
                if let s = s, !s.isEmpty, !parts.contains(s) { parts.append(String(s.prefix(max(0, 4000 - chars)))); chars += parts.last!.count }
            }
        }
        if secure { return (parts, []) }
        if tableRoles.contains(role) { tablesSkipped += 1; return (parts, []) }
        return (parts, axKids(el, max(0, 200 - nodes)))
    }

    mutating func subtree(_ el: AXUIElement, _ depth: Int, _ into: inout [String]) {
        if full { truncated = true; return }
        let (parts, kids) = own(el)
        for p in parts where into.last != p { into.append(p) }
        if depth > 30 { return }
        for k in kids {
            if full { truncated = true; return }
            subtree(k, depth + 1, &into)
        }
    }

    static func around(_ el: AXUIElement, _ point: CGPoint) -> Read {
        var r = Read(deadline: nowNs() + 150_000_000, point: point)
        var first: [String] = []
        r.subtree(el, 0, &first)
        r.middle = first
        var cur = el
        while !r.full {
            guard let parent = axElement(cur, kAXParentAttribute) else { break }
            let role = axString(parent, kAXRoleAttribute) ?? ""
            if role == "AXApplication" { break }
            let kids = tableRoles.contains(role) ? [] : axKids(parent, 1000)
            let idx = kids.firstIndex(where: { CFEqual($0, cur) }) ?? 0
            var d = 1
            while !r.full && (idx - d >= 0 || idx + d < kids.count) {
                if idx - d >= 0 { var t: [String] = []; r.subtree(kids[idx - d], 1, &t); r.before.insert(contentsOf: t, at: 0) }
                if idx + d < kids.count && !r.full { var t: [String] = []; r.subtree(kids[idx + d], 1, &t); r.after.append(contentsOf: t) }
                d += 1
            }
            if role == "AXWindow" { break }
            cur = parent
        }
        if r.full { r.truncated = true }
        return r
    }
}

func elementText(_ el: AXUIElement) -> String {
    var out: [String] = []
    for a in [kAXValueAttribute, kAXTitleAttribute, kAXDescriptionAttribute] { if let s = axString(el, a), !s.isEmpty { out.append(s) } }
    return out.joined(separator: " ")
}

// MARK: - windows

struct Win { let id: CGWindowID; let pid: pid_t; let bounds: CGRect; let owner: String; let name: String }
func windows() -> [Win] {
    let list = (CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]]) ?? []
    return list.compactMap { w -> Win? in
        guard (w[kCGWindowLayer as String] as? Int) == 0, let id = w[kCGWindowNumber as String] as? CGWindowID,
              let pid = w[kCGWindowOwnerPID as String] as? pid_t, let bd = w[kCGWindowBounds as String] as? NSDictionary,
              let b = CGRect(dictionaryRepresentation: bd as CFDictionary) else { return nil }
        return Win(id: id, pid: pid, bounds: b, owner: (w[kCGWindowOwnerName as String] as? String) ?? "", name: (w[kCGWindowName as String] as? String) ?? "")
    }
}

// MARK: - capture and OCR

func shareable() -> SCShareableContent? {
    let sem = DispatchSemaphore(value: 0)
    var out: SCShareableContent?
    SCShareableContent.getExcludingDesktopWindows(false, onScreenWindowsOnly: true) { c, e in
        if let e = e { log("shareable: \(e)") }
        out = c; sem.signal()
    }
    _ = sem.wait(timeout: .now() + 10)
    return out
}
func capture(_ filter: SCContentFilter, _ rect: CGRect, _ scale: CGFloat) -> CGImage? {
    let cfg = SCStreamConfiguration()
    cfg.sourceRect = rect
    cfg.width = Int(rect.width * scale)
    cfg.height = Int(rect.height * scale)
    cfg.showsCursor = false
    let sem = DispatchSemaphore(value: 0)
    var out: CGImage?
    SCScreenshotManager.captureImage(contentFilter: filter, configuration: cfg) { img, e in
        if let e = e { log("capture: \(e)") }
        out = img; sem.signal()
    }
    _ = sem.wait(timeout: .now() + 10)
    return out
}
/// Text lines with their boxes in the image's unit square, top-left origin.
func ocr(_ img: CGImage, fast: Bool) -> [(String, CGRect)] {
    let req = VNRecognizeTextRequest()
    req.recognitionLevel = fast ? .fast : .accurate
    req.usesLanguageCorrection = false
    do { try VNImageRequestHandler(cgImage: img, options: [:]).perform([req]) } catch { log("ocr: \(error)"); return [] }
    return (req.results ?? []).compactMap { o -> (String, CGRect)? in
        guard let c = o.topCandidates(1).first else { return nil }
        let b = o.boundingBox
        return (c.string, CGRect(x: b.minX, y: 1 - b.maxY, width: b.width, height: b.height))
    }
}

func savePNG(_ img: CGImage, _ path: String) {
    let rep = NSBitmapImageRep(cgImage: img)
    try? rep.representation(using: .png, properties: [:])?.write(to: URL(fileURLWithPath: path))
}

/// The window's picture with each point's element frame (red), line rect (blue) and OCR box (green).
func annotate(_ img: CGImage, _ origin: CGPoint, _ marks: [(CGRect, NSColor)], _ path: String) {
    let w = img.width, h = img.height
    guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return }
    ctx.draw(img, in: CGRect(x: 0, y: 0, width: w, height: h))
    for (r, c) in marks {
        ctx.setStrokeColor(c.cgColor); ctx.setLineWidth(1.5)
        ctx.stroke(CGRect(x: r.minX - origin.x, y: CGFloat(h) - (r.maxY - origin.y), width: r.width, height: r.height))
    }
    if let out = ctx.makeImage() { savePNG(out, path) }
}

func rectList(_ r: CGRect) -> [Int] { [Int(r.minX), Int(r.minY), Int(r.width), Int(r.height)] }

/// Whether a rectangle is good enough to draw a mark on the line the OCR found.
func grade(_ frame: CGRect, _ truth: CGRect) -> String {
    if frame.width <= 0 || frame.height <= 0 { return "none" }
    let grown = frame.insetBy(dx: -6, dy: -6)
    let covered = grown.intersection(truth)
    let cov = covered.isNull ? 0 : (covered.width * covered.height) / (truth.width * truth.height)
    if cov < 0.8 { return "off" }
    return frame.height <= truth.height * 3 ? "tight" : "loose"
}

// MARK: - cua-driver over MCP

final class Driver {
    let p = Process()
    let inPipe = Pipe(), outPipe = Pipe()
    var buf = Data()
    let cond = NSCondition()
    var nextId = 0
    init?(_ path: String) {
        p.executableURL = URL(fileURLWithPath: path)
        p.arguments = ["mcp", "--direct"]
        var env = ProcessInfo.processInfo.environment
        env["CUA_TELEMETRY"] = "0"; env["DO_NOT_TRACK"] = "1"
        p.environment = env
        p.standardInput = inPipe; p.standardOutput = outPipe
        FileManager.default.createFile(atPath: "\(outDir)/\(mode)-driver.err", contents: nil)
        p.standardError = FileHandle(forWritingAtPath: "\(outDir)/\(mode)-driver.err")
        outPipe.fileHandleForReading.readabilityHandler = { [unowned self] h in
            let d = h.availableData
            self.cond.lock(); self.buf.append(d); self.cond.signal(); self.cond.unlock()
        }
        do { try p.run() } catch { log("driver: \(error)"); return nil }
    }
    func send(_ o: [String: Any]) {
        var d = try! JSONSerialization.data(withJSONObject: o)
        d.append(10)
        inPipe.fileHandleForWriting.write(d)
    }
    func request(_ method: String, _ params: [String: Any], timeout: TimeInterval = 20) -> [String: Any]? {
        nextId += 1
        let id = nextId
        send(["jsonrpc": "2.0", "id": id, "method": method, "params": params])
        let end = Date().addingTimeInterval(timeout)
        cond.lock(); defer { cond.unlock() }
        while true {
            while let nl = buf.firstIndex(of: 10) {
                let line = buf.subdata(in: buf.startIndex..<nl)
                buf.removeSubrange(buf.startIndex...nl)
                if let o = (try? JSONSerialization.jsonObject(with: line)) as? [String: Any], (o["id"] as? Int) == id { return o }
            }
            if !cond.wait(until: end) { return nil }
        }
    }
    func tool(_ name: String, _ args: [String: Any]) -> [String: Any]? {
        (request("tools/call", ["name": name, "arguments": args])?["result"]) as? [String: Any]
    }
    func stop() { outPipe.fileHandleForReading.readabilityHandler = nil; p.terminate() }
}

/// The driver's rows with a frame: actionable elements and display-only text.
func driverRows(_ s: [String: Any]) -> [(CGRect, String)] {
    var out: [(CGRect, String)] = []
    for k in ["elements", "observations"] {
        for e in (s[k] as? [[String: Any]]) ?? [] {
            guard let f = e["frame"] as? [String: Any], let x = (f["x"] as? NSNumber)?.doubleValue, let y = (f["y"] as? NSNumber)?.doubleValue,
                  let w = (f["w"] as? NSNumber)?.doubleValue, let h = (f["h"] as? NSNumber)?.doubleValue else { continue }
            let text = ["label", "value"].compactMap { e[$0] as? String }.joined(separator: " ")
            out.append((CGRect(x: x, y: y, width: w, height: h), text))
        }
    }
    return out
}
func driverHit(_ rows: [(CGRect, String)], _ p: CGPoint) -> (CGRect, String)? {
    rows.filter { $0.0.contains(p) && $0.0.width > 0 && $0.0.height > 0 }.min { $0.0.width * $0.0.height < $1.0.width * $1.0.height }
}

// MARK: - apps

struct Spec { let bundle: String; let chromium: Bool }
let specs: [String: Spec] = [
    "textedit": Spec(bundle: "com.apple.TextEdit", chromium: false),
    "safari": Spec(bundle: "com.apple.Safari", chromium: false),
    "chrome": Spec(bundle: "com.google.Chrome", chromium: true),
    "notes": Spec(bundle: "com.apple.Notes", chromium: false),
    "mail": Spec(bundle: "com.apple.mail", chromium: false),
    "vscode": Spec(bundle: "com.microsoft.VSCode", chromium: true),
    "slack": Spec(bundle: "com.tinyspeck.slackmacgap", chromium: true),
]

func runningApp(_ bundle: String) -> NSRunningApplication? { NSRunningApplication.runningApplications(withBundleIdentifier: bundle).first }

func front(_ app: AXUIElement) {
    AXUIElementSetAttributeValue(app, kAXFrontmostAttribute as CFString, kCFBooleanTrue)
    if let w = axElement(app, kAXFocusedWindowAttribute) ?? axElement(app, kAXMainWindowAttribute) { AXUIElementPerformAction(w, kAXRaiseAction as CFString) }
    usleep(400_000)
}

/// Presses the first buttons with one of these titles (first-run sheets).
func pressButtons(_ app: AXUIElement, _ titles: [String]) -> [String] {
    var pressed: [String] = []
    var queue = axChildren(app, kAXWindowsAttribute)
    var n = 0
    while !queue.isEmpty && n < 600 {
        let el = queue.removeFirst(); n += 1
        if axString(el, kAXRoleAttribute) == "AXButton" {
            let t = axString(el, kAXTitleAttribute) ?? axString(el, kAXDescriptionAttribute) ?? ""
            if titles.contains(t) { AXUIElementPerformAction(el, kAXPressAction as CFString); pressed.append(t); usleep(800_000) }
        }
        queue.append(contentsOf: axChildren(el))
    }
    return pressed
}

/// The largest on-screen window of the process.
func mainWindow(_ pid: pid_t) -> Win? { windows().filter { $0.pid == pid && $0.bounds.width > 200 && $0.bounds.height > 150 }.max { $0.bounds.width * $0.bounds.height < $1.bounds.width * $1.bounds.height } }

func lsopen(_ args: [String]) { run("/usr/bin/open", args) }

func noteLines() -> [String] { (try? String(contentsOfFile: "\(fixtureDir)/doc.txt", encoding: .utf8))?.split(separator: "\n").map(String.init) ?? [] }

func launch() -> NSRunningApplication? {
    let spec = specs[mode]!
    let html = "\(fixtureDir)/page.html", txt = "\(fixtureDir)/doc.txt"
    switch mode {
    case "textedit": lsopen(["-a", "TextEdit", txt])
    case "safari": lsopen(["-a", "Safari", html])
    case "chrome": lsopen(["-na", "Google Chrome", "--args", "--no-first-run", "--no-default-browser-check", "--use-mock-keychain", "--user-data-dir=/tmp/spike-chrome", "file://\(html)"])
    case "notes": lsopen(["-a", "Notes"])
    case "mail": lsopen(FileManager.default.fileExists(atPath: "\(fixtureDir)/mail-account") ? ["-a", "Mail"] : ["-a", "Mail", "\(fixtureDir)/mail.eml"])
    case "vscode": lsopen(["-na", "Visual Studio Code", "--args", "--disable-workspace-trust", "--skip-welcome", "--skip-release-notes", "--disable-telemetry", "--new-window", txt])
    case "slack": lsopen(["-a", "Slack"])
    default: break
    }
    for _ in 0..<60 {
        usleep(500_000)
        if let a = runningApp(spec.bundle), mainWindow(a.processIdentifier) != nil { break }
    }
    sleep(mode == "vscode" || mode == "slack" || mode == "mail" ? 12 : 6)
    guard let a = runningApp(spec.bundle) else { return nil }
    let ax = AXUIElementCreateApplication(a.processIdentifier)
    AXUIElementSetMessagingTimeout(ax, 1.0)
    front(ax)
    if mode == "mail" && FileManager.default.fileExists(atPath: "\(fixtureDir)/mail-account") {
        chord(125, []); sleep(4)
    }
    if mode == "notes" {
        report["first_run_buttons"] = pressButtons(ax, ["Continue", "Get Started", "OK", "Not Now"])
        sleep(2); front(ax)
        chord(kN, .maskCommand); sleep(2)
        for l in noteLines() { typeText(l); key(kReturn, true); key(kReturn, false); usleep(20_000) }
        sleep(3)
    }
    return a
}

// MARK: - system prompts that would sit on top of what is measured

let dialogMarks = ["bypass the system", "find devices", "downloaded from"]

func screenText() -> [(String, CGRect)] {
    guard let c = shareable(), let d = c.displays.first else { return [] }
    let b = CGDisplayBounds(d.displayID)
    guard let img = capture(SCContentFilter(display: d, excludingWindows: []), CGRect(origin: .zero, size: b.size), 1) else { return [] }
    var out: [(String, CGRect)] = []
    for (t, r) in ocr(img, fast: false) {
        let origin = CGPoint(x: b.minX + r.minX * b.width, y: b.minY + r.minY * b.height)
        out.append((t, CGRect(origin: origin, size: CGSize(width: r.width * b.width, height: r.height * b.height))))
    }
    return out
}
func dialogsShowing(_ text: [(String, CGRect)]) -> [String] {
    let all = text.map { $0.0 }.joined(separator: " ")
    return dialogMarks.filter { all.contains($0) }
}
func clickAt(_ p: CGPoint) {
    for t in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
        CGEvent(mouseEventSource: src, mouseType: t, mouseCursorPosition: p, mouseButton: .left)?.post(tap: .cghidEventTap)
        usleep(150_000)
    }
}
/// Answers "Allow" on a throwaway runner, and reports what is still on screen afterwards.
func clearSystemDialogs() -> [String: Any] {
    _ = screenText() // the first capture is what raises the screen recording prompt
    sleep(5)
    var clicked: [String] = []
    for _ in 0..<6 {
        let text = screenText()
        let showing = dialogsShowing(text)
        if showing.isEmpty { break }
        guard let allow = text.first(where: { $0.0.trimmingCharacters(in: .whitespaces) == "Allow" }) else { break }
        clicked.append(showing.joined(separator: ", "))
        clickAt(CGPoint(x: allow.1.midX, y: allow.1.midY))
        sleep(2)
    }
    return ["clicked": clicked, "left": dialogsShowing(screenText())]
}

// MARK: - the measurement

func measure() {
    guard specs[mode] != nil else { return }
    report["axTrusted"] = AXIsProcessTrusted()
    report["screenAccess"] = CGPreflightScreenCaptureAccess()
    let disp = CGDisplayBounds(CGMainDisplayID())
    report["display"] = rectList(disp)
    report["scale"] = Double(CGDisplayCopyDisplayMode(CGMainDisplayID())!.pixelWidth) / Double(disp.width)
    report["dialogs_before"] = clearSystemDialogs()
    guard let running = launch() else { report["error"] = "app didn't start"; return }
    let pid = running.processIdentifier
    if let b = running.bundleURL.flatMap({ Bundle(url: $0) }) { report["app_version"] = b.infoDictionary?["CFBundleShortVersionString"] as? String ?? "?" }
    let app = AXUIElementCreateApplication(pid)
    AXUIElementSetMessagingTimeout(app, 1.0)

    if let w = axElement(app, kAXFocusedWindowAttribute) ?? axElement(app, kAXMainWindowAttribute) ?? axChildren(app, kAXWindowsAttribute).first {
        var pos = CGPoint(x: 40, y: 40), size = CGSize(width: min(960, disp.width - 60), height: min(660, disp.height - 80))
        AXUIElementSetAttributeValue(w, kAXPositionAttribute as CFString, AXValueCreate(.cgPoint, &pos)!)
        AXUIElementSetAttributeValue(w, kAXSizeAttribute as CFString, AXValueCreate(.cgSize, &size)!)
    } else {
        report["no_ax_window_before_opt_in"] = true
    }
    sleep(1)
    front(app)
    sleep(2)
    guard let win = mainWindow(pid) else { report["error"] = "no window"; return }
    report["window"] = rectList(win.bounds)

    // Ground truth from the pixels: where the fixture's lines are.
    guard let content = shareable(), let display = content.displays.first else { report["error"] = "no shareable content"; return }
    let filter = SCContentFilter(display: display, excludingWindows: [])
    let winRect = win.bounds.intersection(disp).integral
    guard let shot = capture(filter, winRect, 1) else { report["error"] = "capture failed"; return }
    savePNG(shot, "\(outDir)/\(mode)-window.png")
    let seen = ocr(shot, fast: false)
    var truth: [(String, CGRect)] = []
    for (text, box) in seen {
        if let k = keysIn(text).first {
            truth.append((k, CGRect(x: winRect.minX + box.minX * winRect.width, y: winRect.minY + box.minY * winRect.height, width: box.width * winRect.width, height: box.height * winRect.height)))
        }
    }
    report["fixture_lines_visible"] = truth.count
    report["ocr_window_text_sample"] = String(seen.map { $0.0 }.joined(separator: " | ").prefix(1200))
    var points: [(String?, CGPoint, CGRect?)] = truth.prefix(20).map { ($0.0, CGPoint(x: $0.1.minX + $0.1.width * 0.3, y: $0.1.midY), $0.1) }
    if points.isEmpty {
        // An app with no fixture (sign-in screens): whatever text it shows.
        for (_, box) in seen.prefix(12) {
            let r = CGRect(x: winRect.minX + box.minX * winRect.width, y: winRect.minY + box.minY * winRect.height, width: box.width * winRect.width, height: box.height * winRect.height)
            points.append((nil, CGPoint(x: r.midX, y: r.midY), r))
        }
    }
    if points.isEmpty { points = [(nil, CGPoint(x: winRect.midX, y: winRect.midY), nil)] }
    saveReport()

    func textMatches(_ i: Int, _ s: String) -> Bool {
        if let k = points[i].0 { return norm(s).contains(k) }
        return false
    }
    func pointResults() -> [[String: Any]] {
        points.indices.map { i -> [String: Any] in
            let (k, p, t) = points[i]
            var o: [String: Any] = ["key": k ?? "", "point": [Int(p.x), Int(p.y)]]
            if let found = hitInfo(app, p) {
                let (el, role, frame) = found
                let deep = deepen(el, p)
                let deepFrame = axFrame(deep) ?? .zero
                o["role"] = role; o["frame"] = rectList(frame); o["text_match"] = textMatches(i, elementText(el))
                o["deep_role"] = axString(deep, kAXRoleAttribute) ?? "?"; o["deep_frame"] = rectList(deepFrame); o["deep_text_match"] = textMatches(i, elementText(deep))
                if let t = t {
                    o["grade"] = grade(frame, t); o["deep_grade"] = grade(deepFrame, t)
                    if let line = lineRect(deep, p) { o["line_grade"] = grade(line.0, t); o["line_frame"] = rectList(line.0); o["line_text_match"] = textMatches(i, line.1) }
                }
            } else {
                o["role"] = "none"
            }
            return o
        }
    }

    // Before any opt-in: what a first look gets, and again a few seconds later.
    report["cold_first"] = pointResults()
    sleep(4)
    report["cold_after_4s"] = pointResults()
    saveReport()

    var optIn: [String: Any] = [:]
    if specs[mode]!.chromium {
        let t = nowNs()
        let e1 = AXUIElementSetAttributeValue(app, "AXManualAccessibility" as CFString, kCFBooleanTrue)
        optIn["AXManualAccessibility_error"] = e1.rawValue
        if e1 != .success && mode == "chrome" {
            sleep(3)
            optIn["cold_after_manual_refused"] = pointResults().filter { ($0["deep_text_match"] as? Bool) == true }.count
            let e2 = AXUIElementSetAttributeValue(app, "AXEnhancedUserInterface" as CFString, kCFBooleanTrue)
            optIn["AXEnhancedUserInterface_error"] = e2.rawValue
        }
        // how long until the tree answers with text
        var ready = -1.0
        for _ in 0..<40 {
            var answered = false
            for i in points.indices where points[i].0 != nil {
                if let h = hit(app, points[i].1), textMatches(i, elementText(deepen(h, points[i].1))) { answered = true; break }
            }
            if answered { ready = msSince(t); break }
            usleep(250_000)
        }
        optIn["ms_until_text"] = r1(ready)
        sleep(2)
    }
    report["opt_in"] = optIn

    // 1. Hit test
    var tHit: [Double] = [], tWin: [Double] = [], tDeep: [Double] = []
    for n in 0..<200 {
        let p = points[n % points.count].1
        var t = nowNs()
        _ = windows().first { $0.pid != getpid() && $0.bounds.contains(p) }
        tWin.append(msSince(t))
        t = nowNs()
        let h = hitInfo(app, p)
        tHit.append(msSince(t))
        if let h = h { t = nowNs(); _ = deepen(h.0, p); tDeep.append(msSince(t) ) }
    }
    report["hit_ms"] = stats(tHit)
    report["top_window_lookup_ms"] = stats(tWin)
    report["deepen_extra_ms"] = stats(tDeep)
    let results = pointResults()
    report["points"] = results

    // A click-through overlay over everything, as point mode would draw: who does the
    // system-wide hit test see then?
    var overlay: NSWindow?
    DispatchQueue.main.sync {
        let w = NSWindow(contentRect: NSScreen.main!.frame, styleMask: .borderless, backing: .buffered, defer: false)
        w.isOpaque = false; w.backgroundColor = NSColor.red.withAlphaComponent(0.05); w.level = .screenSaver
        w.ignoresMouseEvents = true; w.orderFrontRegardless()
        overlay = w
    }
    sleep(1)
    let sys = AXUIElementCreateSystemWide()
    AXUIElementSetMessagingTimeout(sys, 1.0)
    var sysPid: pid_t = 0
    let sysHit = hit(sys, points[0].1)
    if let h = sysHit { AXUIElementGetPid(h, &sysPid) }
    let appStill = hit(app, points[0].1).map { textMatches(0, elementText(deepen($0, points[0].1))) } ?? false
    var sees = "another process"
    if sysHit == nil { sees = "nothing" } else if sysPid == pid { sees = "the app under it" } else if sysPid == getpid() { sees = "our overlay" }
    let overlayFacts: [String: Any] = ["system_wide_sees": sees, "app_element_hit_still_reads_the_line": appStill]
    report["overlay"] = overlayFacts
    DispatchQueue.main.sync { overlay?.orderOut(nil) }
    sleep(1)

    // 2. Capped read
    var tRead: [Double] = [], nodes: [Double] = [], chars: [Double] = [], lines: [Double] = []
    var truncated = 0, secretLeaks = 0, hasOwnLine = 0, reads = 0, secureSkipped = 0
    var sample = ""
    var tablesSkipped = 0
    for n in 0..<60 {
        let i = n % points.count
        guard let h = hit(app, points[i].1) else { continue }
        let t = nowNs()
        let r = Read.around(deepen(h, points[i].1), points[i].1)
        tRead.append(msSince(t))
        reads += 1
        nodes.append(Double(r.nodes)); chars.append(Double(r.chars)); lines.append(Double(keysIn(r.text).count))
        if r.truncated { truncated += 1 }
        if norm(r.text).contains(norm(secretMarker)) { secretLeaks += 1 }
        secureSkipped += r.secureSkipped
        tablesSkipped += r.tablesSkipped
        if let k = points[i].0, norm(r.text).contains(k) { hasOwnLine += 1 }
        if sample.isEmpty && r.chars > 0 { sample = String(r.text.prefix(600)) }
    }
    report["read_ms"] = stats(tRead)
    report["read"] = ["reads": reads, "has_pointed_line": hasOwnLine, "truncated": truncated, "nodes": stats(nodes), "chars": stats(chars),
                      "fixture_lines_in_text": stats(lines), "tables_not_listed": tablesSkipped, "password_leaks": secretLeaks, "secure_fields_skipped": secureSkipped, "sample": sample] as [String: Any]
    saveReport()

    // 3. Capture a 600x400 region and OCR it
    func region(_ p: CGPoint) -> CGRect {
        CGRect(x: min(max(disp.minX, p.x - 300), disp.maxX - 600), y: min(max(disp.minY, p.y - 200), disp.maxY - 400), width: 600, height: 400)
    }
    var t0 = nowNs()
    if let c = shareable(), let d = c.displays.first { _ = capture(SCContentFilter(display: d, excludingWindows: []), region(points[0].1), 1) }
    report["first_capture_with_content_list_ms"] = r1(msSince(t0))
    for scale in [CGFloat(1), CGFloat(2)] {
        var tc: [Double] = [], to: [Double] = [], tt: [Double] = []
        var found = 0, expected = 0, mem: [String: Double] = [:]
        mem["before"] = footprintMB()
        let runs = scale == 1 ? 200 : 50
        for n in 0..<runs {
            autoreleasepool {
                let i = n % points.count
                let r = region(points[i].1)
                t0 = nowNs()
                guard let img = capture(filter, r, scale) else { return }
                let a = msSince(t0)
                let t1 = nowNs()
                let got = ocr(img, fast: true)
                let b = msSince(t1)
                tc.append(a); to.append(b); tt.append(a + b)
                if n < points.count {
                    let text = got.map { $0.0 }.joined(separator: " ")
                    for (k, box) in truth where r.contains(box) { expected += 1; if norm(text).contains(k) { found += 1 } }
                }
            }
            if [0, 9, 49, 99, 149, 199].contains(n) { mem["after_\(n + 1)"] = footprintMB() }
        }
        report["capture_ocr_\(Int(scale))x"] = ["capture_ms": stats(tc), "ocr_ms": stats(to), "total_ms": stats(tt), "memory_mb": mem,
                                              "lines_in_region": expected, "lines_recognised": found] as [String: Any]
        saveReport()
    }
    // accurate recognition, for comparison
    var ta: [Double] = []
    var foundA = 0, expectedA = 0
    for n in 0..<20 {
        autoreleasepool {
            let r = region(points[n % points.count].1)
            guard let img = capture(filter, r, 1) else { return }
            let t = nowNs()
            let got = ocr(img, fast: false)
            ta.append(msSince(t))
            let text = got.map { $0.0 }.joined(separator: " ")
            for (k, box) in truth where r.contains(box) { expectedA += 1; if norm(text).contains(k) { foundA += 1 } }
        }
    }
    report["ocr_accurate_1x"] = ["ocr_ms": stats(ta), "lines_in_region": expectedA, "lines_recognised": foundA] as [String: Any]

    var marks: [(CGRect, NSColor)] = []
    for (i, r) in results.enumerated() {
        if let t = points[i].2 { marks.append((t, .systemGreen)) }
        if let f = r["deep_frame"] as? [Int] { marks.append((CGRect(x: f[0], y: f[1], width: f[2], height: f[3]), .systemRed)) }
        if let f = r["line_frame"] as? [Int] { marks.append((CGRect(x: f[0], y: f[1], width: f[2], height: f[3]), .systemBlue)) }
    }
    if let fresh = capture(filter, winRect, 1) { annotate(fresh, winRect.origin, marks, "\(outDir)/\(mode)-marks.png") }
    saveReport()

    report["dialogs_after"] = dialogsShowing(screenText())
    measureDriver(pid, win, points, app)
    if mode == "safari" || mode == "chrome" { privateWindows(pid, app) }
}

// MARK: - through cua-driver

func measureDriver(_ pid: pid_t, _ win: Win, _ points: [(String?, CGPoint, CGRect?)], _ app: AXUIElement) {
    var d: [String: Any] = [:]
    defer { report["driver"] = d; saveReport() }
    var t = nowNs()
    guard let drv = Driver(driverPath) else { d["error"] = "didn't start"; return }
    defer { drv.stop() }
    guard drv.request("initialize", ["protocolVersion": "2025-06-18", "capabilities": [String: Any](), "clientInfo": ["name": "spike", "version": "1"]]) != nil else { d["error"] = "no initialize"; return }
    drv.send(["jsonrpc": "2.0", "method": "notifications/initialized"])
    d["start_to_initialized_ms"] = r1(msSince(t))
    let session = "spike"
    var args: [String: Any] = ["pid": Int(pid), "window_id": Int(win.id), "include_screenshot": false, "tree_format": "elements", "max_elements": 200, "session": session]
    t = nowNs()
    let first = drv.tool("get_window_state", args)
    d["start_first_read_ms"] = r1(msSince(t))
    guard let s = first?["structuredContent"] as? [String: Any] else { d["error"] = "no structured content: \(String(describing: first).prefix(600))"; return }
    d["response_keys"] = Array(s.keys).sorted()
    if let data = try? JSONSerialization.data(withJSONObject: s, options: [.prettyPrinted]) { try? data.write(to: URL(fileURLWithPath: "\(outDir)/\(mode)-driver-state.json")) }

    for cap in [200, 2000] {
        args["max_elements"] = cap
        var times: [Double] = [], bytes: [Double] = []
        var last: [String: Any] = [:]
        for _ in 0..<(cap == 200 ? 30 : 10) {
            autoreleasepool {
                let t = nowNs()
                let r = drv.tool("get_window_state", args)
                times.append(msSince(t))
                last = (r?["structuredContent"] as? [String: Any]) ?? [:]
                if let data = try? JSONSerialization.data(withJSONObject: last) { bytes.append(Double(data.count)) }
            }
        }
        let rows = driverRows(last)
        var tight = 0, loose = 0, off = 0, miss = 0, match = 0
        for (k, p, truth) in points {
            guard let h = driverHit(rows, p) else { miss += 1; continue }
            if let k = k, norm(h.1).contains(k) { match += 1 }
            if let t = truth { switch grade(h.0, t) { case "tight": tight += 1; case "loose": loose += 1; default: off += 1 } }
        }
        let text = rows.map { $0.1 }.joined(separator: "\n")
        d["read_\(cap)"] = ["ms": stats(times), "bytes": stats(bytes), "rows": rows.count, "truncated": last["truncated"] as? Bool ?? false,
                            "fixture_lines_in_rows": keysIn(text).count, "password_leak": norm(text).contains(norm(secretMarker)),
                            "hit_in_memory": ["points": points.count, "tight": tight, "loose": loose, "off": off, "none": miss, "text_match": match]] as [String: Any]
    }
    // the driver's own picture of the window (no tree)
    var tp: [Double] = []
    let file = "\(outDir)/\(mode)-driver-shot.png"
    for _ in 0..<15 {
        let t = nowNs()
        _ = drv.tool("get_window_state", ["pid": Int(pid), "window_id": Int(win.id), "include_accessibility_tree": false, "screenshot_out_file": file, "session": session])
        tp.append(msSince(t))
    }
    d["screenshot_only_ms"] = stats(tp)
    d["screenshot_written"] = FileManager.default.fileExists(atPath: file)
}

// MARK: - private windows

func windowFacts(_ pid: pid_t, _ app: AXUIElement) -> [[String: Any]] {
    axChildren(app, kAXWindowsAttribute).map { w -> [String: Any] in
        var names: CFArray?
        AXUIElementCopyAttributeNames(w, &names)
        var o: [String: Any] = [:]
        for n in (names as? [String]) ?? [] {
            if let s = axString(w, n) { o[n] = s } else if let b = axValue(w, n) as? NSNumber { o[n] = b }
        }
        // the chrome around the page, not the page
        var marks: [String] = []
        var queue: [(AXUIElement, Int)] = [(w, 0)]
        var n = 0
        while !queue.isEmpty && n < 250 {
            let (el, depth) = queue.removeFirst(); n += 1
            let role = axString(el, kAXRoleAttribute) ?? ""
            if role == "AXWebArea" { continue }
            let parts = ["AXIdentifier", kAXTitleAttribute, kAXDescriptionAttribute, kAXValueAttribute].compactMap { axString(el, $0) }.filter { !$0.isEmpty }
            if !parts.isEmpty { marks.append("\(depth) \(role) \(parts.joined(separator: " / "))") }
            if depth < 7 { queue.append(contentsOf: axChildren(el).map { ($0, depth + 1) }) }
        }
        o["subtree"] = marks
        return o
    }
}

func privateWindows(_ pid: pid_t, _ app: AXUIElement) {
    var o: [String: Any] = [:]
    front(app)
    o["normal_ax"] = windowFacts(pid, app)
    o["normal_cg"] = windows().filter { $0.pid == pid }.map { ["name": $0.name, "bounds": rectList($0.bounds)] as [String: Any] }
    chord(kN, [.maskCommand, .maskShift]); sleep(3)
    chord(kL, .maskCommand); typeText("file://\(fixtureDir)/page.html"); key(kReturn, true); key(kReturn, false); sleep(4)
    o["both_ax"] = windowFacts(pid, app)
    o["both_cg"] = windows().filter { $0.pid == pid }.map { ["name": $0.name, "bounds": rectList($0.bounds)] as [String: Any] }
    if let w = axElement(app, kAXFocusedWindowAttribute) {
        o["focused_title"] = axString(w, kAXTitleAttribute) ?? ""
        o["focused_identifier"] = axString(w, "AXIdentifier") ?? ""
    }
    if let c = shareable(), let d = c.displays.first, let shot = capture(SCContentFilter(display: d, excludingWindows: []), CGDisplayBounds(CGMainDisplayID()), 1) {
        savePNG(shot, "\(outDir)/\(mode)-private.png")
    }
    report["private"] = o
}

// MARK: - hold or tap (drives a separate Tauri app that holds the shortcut)

func sendKeys() {
    let k: CGKeyCode = 40, cmd: CGKeyCode = 55, opt: CGKeyCode = 58
    let both: CGEventFlags = [.maskCommand, .maskAlternate]
    var trials: [[String: Any]] = []
    func modsDown() { key(cmd, true, .maskCommand); key(opt, true, both) }
    func modsUp() { key(opt, false, .maskCommand); key(cmd, false, []) }
    func trial(_ kind: String, _ holdMs: Int, _ body: () -> Void) {
        modsDown(); usleep(15_000)
        let down = nowNs()
        key(k, true, both)
        body()
        trials.append(["kind": kind, "hold_ms": holdMs, "down_ns": down])
        usleep(250_000)
    }
    func finish(_ idx: Int, _ up: UInt64) { trials[idx]["up_ns"] = up }
    func simple(_ kind: String, _ ms: Int, count: Int) {
        for _ in 0..<count {
            var up: UInt64 = 0
            trial(kind, ms) { usleep(useconds_t(ms * 1000)); up = nowNs(); key(k, false, both); modsUp() }
            finish(trials.count - 1, up)
        }
    }
    for ms in [40, 80, 120, 200] { simple("tap", ms, count: 20) }
    for ms in [250, 275, 300, 350, 600, 1500] { simple("hold", ms, count: 20) }
    for _ in 0..<20 {
        var up: UInt64 = 0
        trial("hold_with_autorepeat", 1000) {
            usleep(250_000)
            for _ in 0..<23 { key(k, true, both, autorepeat: true); usleep(33_000) }
            up = nowNs(); key(k, false, both); modsUp()
        }
        finish(trials.count - 1, up)
    }
    for _ in 0..<20 {
        var up: UInt64 = 0
        trial("modifiers_released_first", 600) { usleep(600_000); up = nowNs(); modsUp(); usleep(150_000); key(k, false, []) }
        finish(trials.count - 1, up)
    }
    for _ in 0..<20 {
        var up: UInt64 = 0
        trial("key_released_first", 600) { usleep(600_000); up = nowNs(); key(k, false, both); usleep(150_000); modsUp() }
        finish(trials.count - 1, up)
    }
    for _ in 0..<10 {
        var up: UInt64 = 0
        trial("hold_and_drag", 700) {
            usleep(100_000)
            func mouse(_ t: CGEventType, _ p: CGPoint) { let e = CGEvent(mouseEventSource: src, mouseType: t, mouseCursorPosition: p, mouseButton: .left); e?.flags = both; e?.post(tap: .cghidEventTap) }
            mouse(.leftMouseDown, CGPoint(x: 300, y: 500))
            for s in 1...20 { mouse(.leftMouseDragged, CGPoint(x: 300 + s * 10, y: 500 + s * 4)); usleep(20_000) }
            mouse(.leftMouseUp, CGPoint(x: 500, y: 580))
            usleep(200_000)
            up = nowNs(); key(k, false, both); modsUp()
        }
        finish(trials.count - 1, up)
    }
    report["trials"] = trials
    saveReport()
}

// MARK: - main

let nsapp = NSApplication.shared
nsapp.setActivationPolicy(.accessory)
DispatchQueue.global(qos: .userInteractive).async {
    if mode == "keys" { sendKeys() } else { measure() }
    saveReport()
    log("done \(mode)")
    exit(0)
}
// nothing may hang the job
DispatchQueue.global().asyncAfter(deadline: .now() + 420) { report["timeout"] = true; saveReport(); exit(3) }
nsapp.run()
