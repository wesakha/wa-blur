// WA Blur — overlay privasi untuk WhatsApp Desktop (macOS).
// Mem-blur daftar chat, isi pesan, nama di header, dan kolom ketik.
// Arahkan mouse ke satu pesan / satu baris chat untuk membukanya (seperti extension browser).
// Tidak memodifikasi WhatsApp: hanya jendela transparan di atas jendela WhatsApp.

import Cocoa
import ApplicationServices
import Carbon.HIToolbox
import ServiceManagement

let waBundleID = "net.whatsapp.WhatsApp"

// MARK: - Pengaturan

enum Region: String, CaseIterable {
    case chatList, messages, header, composer, updates
    var title: String {
        switch self {
        case .chatList: return "Chat list"
        case .messages: return "Messages"
        case .header: return "Chat name & info (header)"
        case .composer: return "Message input box"
        case .updates: return "Status list (Updates)"
        }
    }
    var defaultOn: Bool { self != .composer }
}

final class Settings {
    static let shared = Settings()
    private let d = UserDefaults.standard
    var enabled: Bool { get { d.object(forKey: "enabled") as? Bool ?? true } set { d.set(newValue, forKey: "enabled") } }
    var hoverReveal: Bool { get { d.object(forKey: "hoverReveal") as? Bool ?? true } set { d.set(newValue, forKey: "hoverReveal") } }
    /// Radius blur dalam point (Halus 4 / Sedang 6 / Kuat 10).
    var radius: Double { get { d.object(forKey: "radius") as? Double ?? 6 } set { d.set(newValue, forKey: "radius") } }
    func isOn(_ r: Region) -> Bool { d.object(forKey: "region." + r.rawValue) as? Bool ?? r.defaultOn }
    func set(_ r: Region, _ v: Bool) { d.set(v, forKey: "region." + r.rawValue) }
}

// MARK: - Pembacaan struktur WhatsApp lewat Accessibility

/// Satu area yang di-blur, beserta item-item di dalamnya yang bisa dibuka saat hover.
/// Semua koordinat relatif terhadap pojok kiri-atas jendela WhatsApp (sumbu y ke bawah).
struct BlurArea {
    var region: Region
    var rect: CGRect
    var items: [CGRect]
    var fixedHoles: [CGRect] = []   // selalu terlihat (mis. kolom ketik & tombolnya)
    var feather: CGFloat = 0        // tepi lembut (dipakai untuk teks header)
}

struct Snapshot {
    var windowFrameAX: CGRect = .zero   // frame jendela menurut AX (koordinat layar, y ke bawah)
    var areas: [BlurArea] = []
    var ok = false                      // false = AX gagal / tidak ada izin
}

final class AXScanner {
    private let attrs = ["AXIdentifier", "AXRole", "AXPosition", "AXSize", "AXChildren"] as CFArray

    private struct Node {
        var id: String
        var role: String
        var frame: CGRect
        var children: [AXUIElement]
    }

    private func read(_ e: AXUIElement) -> Node? {
        var values: CFArray?
        guard AXUIElementCopyMultipleAttributeValues(e, attrs, AXCopyMultipleAttributeOptions(rawValue: 0), &values) == .success,
              let arr = values as? [AnyObject], arr.count == 5 else { return nil }
        var p = CGPoint.zero, s = CGSize.zero
        if CFGetTypeID(arr[2]) == AXValueGetTypeID() { AXValueGetValue(arr[2] as! AXValue, .cgPoint, &p) }
        if CFGetTypeID(arr[3]) == AXValueGetTypeID() { AXValueGetValue(arr[3] as! AXValue, .cgSize, &s) }
        return Node(id: arr[0] as? String ?? "",
                    role: arr[1] as? String ?? "",
                    frame: CGRect(origin: p, size: s),
                    children: arr[4] as? [AXUIElement] ?? [])
    }

    func scan(pid: pid_t) -> Snapshot {
        var snap = Snapshot()
        guard AXIsProcessTrusted() else { return snap }
        let app = AXUIElementCreateApplication(pid)
        AXUIElementSetMessagingTimeout(app, 0.25)
        var winRef: AnyObject?
        guard AXUIElementCopyAttributeValue(app, kAXMainWindowAttribute as CFString, &winRef) == .success
                || AXUIElementCopyAttributeValue(app, kAXFocusedWindowAttribute as CFString, &winRef) == .success,
              let winObj = winRef else { return snap }
        let win = winObj as! AXUIElement
        guard let wnode = read(win) else { return snap }
        snap.windowFrameAX = wnode.frame
        snap.ok = true

        var chatList: (CGRect, [CGRect])?
        var messages: CGRect?
        var bubbles: [CGRect] = []
        var header: CGRect?
        var headerTitle: CGRect?          // grup teks nama (+ anggota) di sebelah kanan foto profil
        var headerBar: CGRect?
        var headerControls: [CGRect] = []
        var headerControlsMaxY: CGFloat = -.greatestFiniteMagnitude
        var composer: CGRect?
        var chatBarTop: CGFloat = .greatestFiniteMagnitude
        var chatBarButtons: [String: CGRect] = [:]
        var navBars: [CGRect] = []
        var updatesParent: CGRect?
        var updatesRows: [CGRect] = []
        var sidebarMaxX: CGFloat = -.greatestFiniteMagnitude
        var searchFields: [CGRect] = []
        var chipCells: [CGRect] = []

        func walk(_ e: AXUIElement, parent: CGRect, depth: Int) {
            guard depth < 22, let n = read(e) else { return }
            switch n.id {
            case "ChatListView_TableView":
                var rows: [CGRect] = []
                for c in n.children {
                    guard let cn = read(c) else { continue }
                    if cn.id == "ChatListView_chipButtonsCell" { chipCells.append(cn.frame); continue }
                    if cn.frame.height >= 36 && cn.frame.height <= 220 && cn.frame.width > n.frame.width * 0.6 {
                        rows.append(cn.frame)
                    }
                }
                chatList = (n.frame, rows)
                return
            case "ChatMessagesTableView":
                messages = n.frame
            case "WAMessageBubbleTableViewCell":
                bubbles.append(n.frame)
                return
            case "ChatBar_ComposerTextView":
                composer = n.frame
                chatBarTop = min(chatBarTop, n.frame.minY)
                return
            case "ChatBar_AttachMediaButton", "ChatBar_VoiceMessageButton", "ChatBar_EmojiButton":
                chatBarTop = min(chatBarTop, n.frame.minY)
                chatBarButtons[n.id] = n.frame
                return
            case "WDSNavigationBar":
                navBars.append(n.frame)
                // Bar header chat: cari tombol header, grup teks judul, dan tombol call/menu.
                var kids: [(AXUIElement, Node)] = []
                for c in n.children { if let cn = read(c) { kids.append((c, cn)) } }
                if let (_, hb) = kids.first(where: { $0.1.id == "NavigationBar_HeaderViewButton" }) {
                    header = hb.frame
                    headerControlsMaxY = max(headerControlsMaxY, hb.frame.maxY)
                    headerTitle = kids.first(where: { $0.1.id.isEmpty && $0.1.frame.minX >= hb.frame.minX - 1
                                                      && $0.1.frame.minX <= hb.frame.minX + 16 && $0.1.frame.height <= 40 })?.1.frame
                    headerBar = n.frame
                    for (_, k) in kids where k.id.hasPrefix("NavigationBar_") {
                        headerControlsMaxY = max(headerControlsMaxY, k.frame.maxY)
                        if k.id != "NavigationBar_HeaderViewButton" { headerControls.append(k.frame) }
                    }
                }
            case "updatesTab_status_row":
                updatesParent = parent
                updatesRows.append(n.frame)
                return
            case "TokenizedSearchBar_TextView":
                searchFields.append(n.frame)
                return
            default:
                if n.id.hasPrefix("SidebarButton_") { sidebarMaxX = max(sidebarMaxX, parent.maxX); return }
            }
            for c in n.children { walk(c, parent: n.frame, depth: depth + 1) }
        }
        walk(win, parent: wnode.frame, depth: 0)

        // Potong area tabel supaya tidak menutupi navigation bar (judul/pencarian) di kolom yang sama.
        func clipTop(_ r: CGRect) -> CGRect {
            var r = r
            for nb in navBars where nb.minX < r.maxX - 10 && nb.maxX > r.minX + 10 && nb.minY <= r.minY + 20 {
                let top = nb.maxY
                if top > r.minY && top < r.maxY { r = CGRect(x: r.minX, y: top, width: r.width, height: r.maxY - top) }
            }
            return r
        }

        let o = wnode.frame.origin
        func rel(_ r: CGRect) -> CGRect { r.offsetBy(dx: -o.x, dy: -o.y) }
        let winBounds = CGRect(origin: .zero, size: wnode.frame.size)

        /// Jangan menutupi sidebar kiri (Chats/Updates/…), kolom pencarian, dan chip filter.
        func clipColumn(_ r: CGRect) -> CGRect {
            // Catatan: frame navigation bar kolom ini tetap 100pt walau sudah mengecil saat di-scroll,
            // jadi batas atas diambil dari kolom pencarian / chip filter, bukan dari navigation bar.
            var a = r
            if sidebarMaxX > a.minX && sidebarMaxX < a.maxX { a = CGRect(x: sidebarMaxX, y: a.minY, width: a.maxX - sidebarMaxX, height: a.height) }
            for f in searchFields + chipCells where f.midX > a.minX && f.midX < a.maxX {
                let top = f.maxY + 4
                if top > a.minY && top < a.maxY { a = CGRect(x: a.minX, y: top, width: a.width, height: a.maxY - top) }
            }
            return a
        }

        if let (r, rows) = chatList {
            let a = clipColumn(r)
            snap.areas.append(BlurArea(region: .chatList, rect: rel(a).intersection(winBounds), items: rows.map(rel)))
        }
        if let r = messages {
            // Area pesan diteruskan sampai bawah jendela (pesan ikut ter-scroll di belakang bar ketik
            // yang transparan), lalu kolom ketik & tombolnya dilubangi supaya tetap terlihat jelas.
            // Pesan juga ter-scroll di belakang bar header yang transparan: mulai blur tepat di bawah
            // isi header (nama, foto, tombol call), bukan di bawah bar-nya.
            var a = clipTop(r)
            if headerControlsMaxY > r.minY && headerControlsMaxY + 2 < a.minY {
                let top = headerControlsMaxY + 2
                a = CGRect(x: a.minX, y: top, width: a.width, height: a.maxY - top)
            }
            var fixed: [CGRect] = []
            let attach = chatBarButtons["ChatBar_AttachMediaButton"]
            let voice = chatBarButtons["ChatBar_VoiceMessageButton"]
            if let at = attach { fixed.append(at.insetBy(dx: -2, dy: -2)) }
            if let vo = voice { fixed.append(vo.insetBy(dx: -2, dy: -2)) }
            if let at = attach, let vo = voice {
                var top = at.minY, bottom = at.maxY
                if let c = composer { top = min(top, c.minY - 10); bottom = max(bottom, c.maxY + 10) }
                fixed.append(CGRect(x: at.maxX + 4, y: top - 1, width: vo.minX - at.maxX - 8, height: bottom - top + 2))
            } else if let c = composer {
                fixed.append(c.insetBy(dx: -12, dy: -10))
            }
            snap.areas.append(BlurArea(region: .messages, rect: rel(a).intersection(winBounds), items: bubbles.map(rel),
                                       fixedHoles: fixed.map(rel)))
        }
        if let r = header, let bar = headerBar {
            // Seluruh panel header di-blur rata (tanpa sudut membulat) dengan kekuatan yang sama seperti area
            // pesan, menyambung tanpa celah ke blur pesan di bawahnya — termasuk strip paling atas tempat pesan
            // ikut ter-scroll di belakang bar. Hanya tombol call/menu yang tetap tajam.
            let bottom = headerControlsMaxY + 2   // sama dengan batas atas area pesan: menyambung tanpa tumpang tindih
            let panel = CGRect(x: bar.minX, y: wnode.frame.minY, width: bar.width, height: bottom - wnode.frame.minY)
            let controls = headerControls.reduce(CGRect.null) { $0.union($1) }
            // Foto profil tidak terlihat oleh Accessibility: lingkaran ~36pt tepat di kiri tombol header.
            let title = headerTitle ?? r
            let avatar = CGRect(x: r.minX - r.height - 2, y: r.minY, width: r.height, height: r.height)
            let reveal = avatar.union(title).union(r).insetBy(dx: -6, dy: -4)
            snap.areas.append(BlurArea(region: .header, rect: rel(panel).intersection(winBounds), items: [rel(reveal)],
                                       fixedHoles: controls.isNull ? [] : [rel(controls.insetBy(dx: -8, dy: -6))]))
        }
        if let r = composer {
            let a = r.insetBy(dx: -8, dy: -6)
            snap.areas.append(BlurArea(region: .composer, rect: rel(a), items: [rel(a)]))
        }
        if let p = updatesParent, !updatesRows.isEmpty {
            var a = clipColumn(p)
            if let first = updatesRows.map(\.minY).min(), first - 40 > a.minY { a = CGRect(x: a.minX, y: first - 40, width: a.width, height: a.maxY - first + 40) }
            snap.areas.append(BlurArea(region: .updates, rect: rel(a).intersection(winBounds), items: updatesRows.map(rel)))
        }
        snap.areas.removeAll { $0.rect.isNull || $0.rect.width < 4 || $0.rect.height < 4 }
        return snap
    }
}

// MARK: - Jendela overlay

final class FlippedView: NSView { override var isFlipped: Bool { true } }

/// NSVisualEffectView tanpa lapisan abu-abu/tint: hanya gaussian blur murni dari isi di belakangnya,
/// supaya hasilnya mirip CSS `filter: blur()` di extension browser.
final class CleanBlurView: NSVisualEffectView {
    var radius: Double = 8 { didSet { if radius != oldValue { clean() } } }

    override init(frame: NSRect) {
        super.init(frame: frame)
        blendingMode = .behindWindow
        state = .active
        material = .popover
        wantsLayer = true
    }
    required init?(coder: NSCoder) { fatalError() }

    override func layout() { super.layout(); clean() }
    override func viewDidChangeEffectiveAppearance() { super.viewDidChangeEffectiveAppearance(); clean() }
    override func viewDidMoveToWindow() { super.viewDidMoveToWindow(); clean() }

    func clean() {
        guard let root = layer else { return }
        func visit(_ l: CALayer) {
            if l.name == "backdrop" {
                let kept = (l.filters ?? []).compactMap { f -> NSObject? in
                    guard let f = f as? NSObject else { return nil }
                    let name = (f.value(forKey: "name") as? String) ?? (f.value(forKey: "type") as? String) ?? ""
                    if name.contains("gaussianBlur") {
                        f.setValue(radius, forKey: "inputRadius")
                        f.setValue(true, forKey: "inputNormalizeEdges")
                        return f
                    }
                    return name.contains("sdrNormalize") ? f : nil   // buang colorSaturate
                }
                l.filters = kept
            } else if l.name == "fill" || l.name == "tone" || l.name == "desktop tint" {
                l.isHidden = true
            }
            for c in l.sublayers ?? [] { visit(c) }
        }
        CATransaction.begin(); CATransaction.setDisableActions(true)
        visit(root)
        CATransaction.commit()
    }
}

final class OverlayWindow: NSPanel {
    private var blurViews: [CleanBlurView] = []
    private var lastKey = ""

    init() {
        super.init(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        isOpaque = false
        backgroundColor = .clear
        hasShadow = false
        ignoresMouseEvents = true
        level = .normal
        isReleasedWhenClosed = false
        hidesOnDeactivate = false
        sharingType = .readOnly
        collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .ignoresCycle, .stationary]
        contentView = FlippedView()
    }

    /// rects: area blur (koordinat view, y ke bawah). holes: bagian yang sedang dibuka (hover).
    func render(areas: [(CGRect, [CGRect], CGFloat, CGFloat)], radius: Double) {
        let key = areas.map { "\($0.0)|\($0.1)|\($0.2)|\($0.3)" }.joined(separator: ";") + "\(radius)"
        if key == lastKey { return }
        lastKey = key
        guard let root = contentView else { return }
        while blurViews.count < areas.count {
            let v = CleanBlurView(frame: .zero)
            root.addSubview(v)
            blurViews.append(v)
        }
        for (i, v) in blurViews.enumerated() {
            guard i < areas.count else { v.isHidden = true; continue }
            let (rect, holes, corner, feather) = areas[i]
            if feather > 0 && !holes.isEmpty { v.isHidden = true; continue }   // header dibuka saat hover
            v.isHidden = false
            // Header: blur lebih kuat supaya teks jadi sapuan halus, bukan titik-titik huruf.
            v.radius = feather > 0 ? radius * 1.6 : radius
            v.frame = rect
            v.maskImage = feather > 0
                ? Self.softMask(size: rect.size, corner: corner, feather: feather)
                : Self.mask(size: rect.size, corner: corner, holes: holes.map { $0.offsetBy(dx: -rect.minX, dy: -rect.minY) })
        }
    }

    private static let ciContext = CIContext()

    /// Masker bertepi lembut: kotak membulat yang dipudarkan ke luar, supaya blur tidak terlihat seperti kotak.
    private static func softMask(size: CGSize, corner: CGFloat, feather: CGFloat) -> NSImage {
        let scale: CGFloat = 2
        let w = Int(ceil(size.width * scale)), h = Int(ceil(size.height * scale))
        guard w > 0, h > 0,
              let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0,
                                  space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
        else { return mask(size: size, corner: corner, holes: []) }
        let inner = CGRect(x: 0, y: 0, width: CGFloat(w), height: CGFloat(h)).insetBy(dx: feather * scale, dy: feather * scale)
        ctx.setFillColor(NSColor.black.cgColor)
        ctx.addPath(CGPath(roundedRect: inner, cornerWidth: min(corner * scale, inner.height / 2),
                           cornerHeight: min(corner * scale, inner.height / 2), transform: nil))
        ctx.fillPath()
        guard let hard = ctx.makeImage() else { return mask(size: size, corner: corner, holes: []) }
        let ci = CIImage(cgImage: hard)
        let blurred = ci.clampedToExtent().applyingGaussianBlur(sigma: Double(feather * scale) / 2).cropped(to: ci.extent)
        guard let out = ciContext.createCGImage(blurred, from: ci.extent) else { return mask(size: size, corner: corner, holes: []) }
        return NSImage(cgImage: out, size: size)
    }

    private static func mask(size: CGSize, corner: CGFloat, holes: [CGRect]) -> NSImage {
        NSImage(size: size, flipped: true) { bounds in
            NSColor.black.setFill()
            NSBezierPath(roundedRect: bounds, xRadius: corner, yRadius: corner).fill()
            NSGraphicsContext.current?.compositingOperation = .clear
            for h in holes {
                let r = min(20, h.height / 2)
                NSBezierPath(roundedRect: h, xRadius: r, yRadius: r).fill()
            }
            return true
        }
    }
}

// MARK: - Controller utama

final class Controller {
    let overlay = OverlayWindow()
    let scanner = AXScanner()
    let scanQueue = DispatchQueue(label: "wablur.scan", qos: .userInteractive)
    var snapshot = Snapshot()
    var scanning = false
    var lastScan = Date.distantPast
    var timer: Timer?
    var onStateChange: (() -> Void)?
    var guardUntil = Date.distantPast
    var statusText: String {
        if !AXIsProcessTrusted() { return "Status: Accessibility permission NOT granted" }
        if !snapshot.ok { return "Status: could not read the WhatsApp window" }
        return "Status: OK · \(snapshot.areas.count) areas detected"
    }

    func start() {
        timer = Timer.scheduledTimer(withTimeInterval: 1.0 / 30.0, repeats: true) { [weak self] _ in self?.tick() }
        RunLoop.main.add(timer!, forMode: .common)
        NSEvent.addGlobalMonitorForEvents(matching: [.scrollWheel, .leftMouseDown, .keyDown]) { [weak self] e in
            guard let self, self.overlay.isVisible else { return }
            let overWA = self.overlay.frame.contains(NSEvent.mouseLocation)
            let waFront = NSWorkspace.shared.frontmostApplication?.bundleIdentifier == waBundleID
            switch e.type {
            case .scrollWheel where overWA: self.bumpGuard()
            case .leftMouseDown where overWA: self.bumpGuard()
            case .keyDown where waFront && [36, 76, 125, 126].contains(e.keyCode): self.bumpGuard() // Enter, ↑, ↓
            default: break
            }
        }
        let nc = NSWorkspace.shared.notificationCenter
        nc.addObserver(forName: NSWorkspace.didActivateApplicationNotification, object: nil, queue: .main) { [weak self] _ in
            self?.lastScan = .distantPast
            self?.tick()
        }
    }

    func bumpGuard() {
        guardUntil = Date().addingTimeInterval(0.25)
        lastScan = .distantPast   // pindai ulang secepatnya
    }

    private func waApp() -> NSRunningApplication? {
        NSRunningApplication.runningApplications(withBundleIdentifier: waBundleID).first
    }

    /// Jendela WhatsApp terbesar yang sedang tampil: (window id, frame AX, indeks di urutan depan→belakang).
    private func waWindow(pid: pid_t) -> (CGWindowID, CGRect, [CGWindowID])? {
        guard let list = CGWindowListCopyWindowInfo([.optionOnScreenOnly, .excludeDesktopElements], kCGNullWindowID) as? [[String: Any]] else { return nil }
        var best: (CGWindowID, CGRect)?
        var order: [CGWindowID] = []
        for w in list {
            guard let num = w[kCGWindowNumber as String] as? CGWindowID else { continue }
            order.append(num)
            guard (w[kCGWindowOwnerPID as String] as? pid_t) == pid,
                  (w[kCGWindowLayer as String] as? Int) == 0,
                  let bd = w[kCGWindowBounds as String] as? NSDictionary,
                  let r = CGRect(dictionaryRepresentation: bd),
                  r.width > 300, r.height > 200 else { continue }
            if best == nil || r.width * r.height > best!.1.width * best!.1.height { best = (num, r) }
        }
        guard let b = best else { return nil }
        return (b.0, b.1, order)
    }

    func tick() {
        let s = Settings.shared
        guard s.enabled, let app = waApp(), !app.isHidden, let (wid, frameAX, order) = waWindow(pid: app.processIdentifier) else {
            if overlay.isVisible { overlay.orderOut(nil) }
            return
        }

        // Pindai struktur WhatsApp ~8x per detik di background.
        if !scanning && Date().timeIntervalSince(lastScan) > 0.07 {
            scanning = true
            let pid = app.processIdentifier
            scanQueue.async { [weak self] in
                guard let self else { return }
                let snap = self.scanner.scan(pid: pid)
                DispatchQueue.main.async {
                    let wasOK = self.snapshot.ok
                    self.snapshot = snap
                    self.scanning = false
                    self.lastScan = Date()
                    if wasOK != snap.ok { self.onStateChange?() }
                }
            }
        }

        // Posisikan overlay tepat di atas jendela WhatsApp (koordinat Cocoa, y ke atas).
        let primaryH = NSScreen.screens.first?.frame.height ?? 0
        let cocoaFrame = CGRect(x: frameAX.minX, y: primaryH - frameAX.maxY, width: frameAX.width, height: frameAX.height)
        if overlay.frame != cocoaFrame { overlay.setFrame(cocoaFrame, display: false) }

        var areas: [(CGRect, [CGRect], CGFloat, CGFloat)] = []
        let mouse = NSEvent.mouseLocation
        let mouseInWin = CGPoint(x: mouse.x - cocoaFrame.minX, y: cocoaFrame.maxY - mouse.y)
        let trafficLights = CGRect(x: 0, y: 0, width: 84, height: 30)  // tombol tutup/minimize tetap terlihat
        let snapFresh = snapshot.ok && abs(snapshot.windowFrameAX.width - frameAX.width) < 2 && abs(snapshot.windowFrameAX.height - frameAX.height) < 2

        if snapshot.ok && !snapFresh {
            // Jendela sedang di-resize: blur seluruh isi jendela sampai pindaian berikutnya (aman, tidak bocor).
            areas = [(CGRect(origin: .zero, size: frameAX.size), [trafficLights], 10, 0)]
        } else if snapshot.ok {
            // Sesaat setelah scroll / klik / Enter, isi bisa bergeser sebelum posisi terbaca ulang:
            // blur seluruh area sementara supaya tidak ada yang bocor.
            let guarding = Date() < guardUntil
            for a in snapshot.areas where s.isOn(a.region) {
                // Seluruh area di-blur; item di bawah kursor "dilubangi" mengikuti bentuk gelembungnya.
                // Kolom ketik tetap terlihat, kecuali "Message input box" sengaja di-blur.
                var holes: [CGRect] = (a.region == .messages && s.isOn(.composer)) ? [] : a.fixedHoles
                if s.hoverReveal && !guarding && a.rect.contains(mouseInWin),
                   !a.fixedHoles.contains(where: { $0.contains(mouseInWin) }),
                   let hit = a.items.first(where: { $0.contains(mouseInWin) }) {
                    // Pesan diberi sedikit margin agar tepi gelembung tidak terpotong sisa blur di sekitarnya.
                    let pad: CGFloat = a.region == .messages ? 6 : 0
                    holes.append(hit.insetBy(dx: -pad, dy: -pad))
                }
                // Area rata tanpa sudut membulat, supaya terlihat seperti panelnya sendiri yang buram.
                areas.append((a.rect, holes, 0, a.feather))
            }
        } else {
            // Tanpa izin Accessibility: blur seluruh jendela kecuali title bar.
            areas = [(CGRect(origin: .zero, size: frameAX.size), [trafficLights], 10, 0)]
        }
        overlay.render(areas: areas, radius: s.radius)

        if !overlay.isVisible { overlay.orderFront(nil) }
        // Pastikan overlay berada tepat di atas jendela WhatsApp (bukan di atas aplikasi lain).
        let mine = CGWindowID(overlay.windowNumber)
        if let wi = order.firstIndex(of: wid) {
            let mi = order.firstIndex(of: mine)
            if mi == nil || mi! != wi - 1 { overlay.order(.above, relativeTo: Int(wid)) }
        }
    }
}

// MARK: - Hotkey global (⌃⌥B) tanpa izin tambahan

var hotKeyHandler: (() -> Void)?

func registerHotKey() {
    var spec = EventTypeSpec(eventClass: OSType(kEventClassKeyboard), eventKind: UInt32(kEventHotKeyPressed))
    InstallEventHandler(GetApplicationEventTarget(), { _, _, _ in
        DispatchQueue.main.async { hotKeyHandler?() }
        return noErr
    }, 1, &spec, nil, nil)
    var ref: EventHotKeyRef?
    let id = EventHotKeyID(signature: OSType(0x5742_4C52), id: 1) // 'WBLR'
    RegisterEventHotKey(UInt32(kVK_ANSI_B), UInt32(controlKey | optionKey), id, GetApplicationEventTarget(), 0, &ref)
}

// MARK: - Menu bar

final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuDelegate {
    let controller = Controller()
    var statusItem: NSStatusItem!

    func applicationDidFinishLaunching(_ n: Notification) {
        statusItem = NSStatusBar.system.statusItem(withLength: NSStatusItem.variableLength)
        let menu = NSMenu()
        menu.delegate = self
        statusItem.menu = menu
        updateIcon()

        hotKeyHandler = { [weak self] in self?.toggleEnabled() }
        registerHotKey()

        if !AXIsProcessTrusted() {
            let opts = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
            _ = AXIsProcessTrustedWithOptions(opts)
        }
        controller.onStateChange = { [weak self] in self?.updateIcon() }
        controller.start()
    }

    func updateIcon() {
        let on = Settings.shared.enabled
        let img = NSImage(systemSymbolName: on ? "eye.slash.fill" : "eye", accessibilityDescription: "WA Blur")
        img?.isTemplate = true
        statusItem.button?.image = img
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        let s = Settings.shared

        let toggle = NSMenuItem(title: "Blur enabled", action: #selector(toggleEnabled), keyEquivalent: "b")
        toggle.keyEquivalentModifierMask = [.control, .option]
        toggle.state = s.enabled ? .on : .off
        menu.addItem(toggle)
        let st = NSMenuItem(title: controller.statusText, action: nil, keyEquivalent: "")
        st.isEnabled = false
        menu.addItem(st)
        menu.addItem(.separator())

        let hdr = NSMenuItem(title: "Blurred areas", action: nil, keyEquivalent: "")
        hdr.isEnabled = false
        menu.addItem(hdr)
        for r in Region.allCases {
            let it = NSMenuItem(title: r.title, action: #selector(toggleRegion(_:)), keyEquivalent: "")
            it.representedObject = r.rawValue
            it.state = s.isOn(r) ? .on : .off
            it.indentationLevel = 1
            menu.addItem(it)
        }
        menu.addItem(.separator())

        let hover = NSMenuItem(title: "Reveal on hover", action: #selector(toggleHover), keyEquivalent: "")
        hover.state = s.hoverReveal ? .on : .off
        menu.addItem(hover)
        let strength = NSMenuItem(title: "Blur strength", action: nil, keyEquivalent: "")
        let sub = NSMenu()
        for (title, r) in [("Light", 4.0), ("Medium", 6.0), ("Strong", 10.0)] {
            let it = NSMenuItem(title: title, action: #selector(setRadius(_:)), keyEquivalent: "")
            it.representedObject = r
            it.state = s.radius == r ? .on : .off
            it.target = self
            sub.addItem(it)
        }
        strength.submenu = sub
        menu.addItem(strength)
        let login = NSMenuItem(title: "Launch at login", action: #selector(toggleLogin), keyEquivalent: "")
        login.state = SMAppService.mainApp.status == .enabled ? .on : .off
        menu.addItem(login)
        menu.addItem(.separator())

        if !AXIsProcessTrusted() {
            menu.addItem(NSMenuItem(title: "⚠︎ Grant Accessibility permission… (blurring the whole window for now)", action: #selector(openAXSettings), keyEquivalent: ""))
            menu.addItem(.separator())
        }
        menu.addItem(NSMenuItem(title: "Quit WA Blur", action: #selector(quit), keyEquivalent: "q"))
        for it in menu.items where it.action != nil { it.target = self }
    }

    @objc func toggleEnabled() {
        Settings.shared.enabled.toggle()
        updateIcon()
        controller.tick()
    }
    @objc func toggleRegion(_ sender: NSMenuItem) {
        guard let raw = sender.representedObject as? String, let r = Region(rawValue: raw) else { return }
        Settings.shared.set(r, !Settings.shared.isOn(r))
        controller.tick()
    }
    @objc func toggleHover() { Settings.shared.hoverReveal.toggle() }
    @objc func setRadius(_ sender: NSMenuItem) {
        guard let r = sender.representedObject as? Double else { return }
        Settings.shared.radius = r
        controller.tick()
    }
    @objc func toggleLogin() {
        do {
            if SMAppService.mainApp.status == .enabled { try SMAppService.mainApp.unregister() }
            else { try SMAppService.mainApp.register() }
        } catch {
            let a = NSAlert()
            a.messageText = "Could not change the login setting"
            a.informativeText = error.localizedDescription + "\n\nTry moving WA Blur.app to the Applications folder."
            a.runModal()
        }
    }
    @objc func openAXSettings() {
        let opts = [kAXTrustedCheckOptionPrompt.takeUnretainedValue() as String: true] as CFDictionary
        _ = AXIsProcessTrustedWithOptions(opts)
        NSWorkspace.shared.open(URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")!)
    }
    @objc func quit() { NSApp.terminate(nil) }
}

let app = NSApplication.shared
let delegate = AppDelegate()
app.delegate = delegate
app.setActivationPolicy(.accessory)
app.run()
