import AppKit

final class DebugBar: NSObject, NSApplicationDelegate, StreamDelegate {
    private let panel = NSPanel(
        contentRect: NSRect(x: 0, y: 0, width: 300, height: 44),
        styleMask: [.borderless, .nonactivatingPanel],
        backing: .buffered,
        defer: false
    )
    private var input: InputStream?
    private var output: OutputStream?
    private var buffer = Data()
    private var paused = false
    private var runButton: NSButton?
    private var placed = false

    func applicationDidFinishLaunching(_ notification: Notification) {
        let port = UInt32(CommandLine.arguments.dropFirst().first ?? "") ?? 47655
        connect(port: port)
        build()
        panel.orderOut(nil)
        followWu()
        Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in
            self?.followWu()
        }
    }

    func connect(port: UInt32) {
        var readStream: Unmanaged<CFReadStream>?
        var writeStream: Unmanaged<CFWriteStream>?
        CFStreamCreatePairWithSocketToHost(
            nil,
            "127.0.0.1" as CFString,
            port,
            &readStream,
            &writeStream
        )
        input = readStream?.takeRetainedValue()
        output = writeStream?.takeRetainedValue()
        input?.delegate = self
        input?.schedule(in: .main, forMode: .common)
        input?.open()
        output?.open()
    }

    func stream(_ aStream: Stream, handle eventCode: Stream.Event) {
        if eventCode.contains(.endEncountered) || eventCode.contains(.errorOccurred) {
            NSApp.terminate(nil)
            return
        }
        guard eventCode.contains(.hasBytesAvailable), let input else { return }
        var chunk = [UInt8](repeating: 0, count: 1024)
        let count = input.read(&chunk, maxLength: chunk.count)
        if count <= 0 { return }
        buffer.append(contentsOf: chunk.prefix(count))
        while let newline = buffer.firstIndex(of: 10) {
            let line = String(data: buffer.prefix(upTo: newline), encoding: .utf8) ?? ""
            buffer.removeSubrange(...newline)
            apply(line.trimmingCharacters(in: .whitespacesAndNewlines))
        }
    }

    func apply(_ line: String) {
        switch line {
        case "state paused":
            setPaused(true)
        case "state running":
            setPaused(false)
        case "state gone":
            NSApp.terminate(nil)
        default:
            break
        }
    }

    func build() {
        panel.isFloatingPanel = true
        panel.level = .floating
        panel.collectionBehavior = [.fullScreenAuxiliary, .ignoresCycle]
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.hidesOnDeactivate = false
        panel.isMovableByWindowBackground = false

        let background = NSView(frame: NSRect(x: 0, y: 0, width: 300, height: 44))
        background.wantsLayer = true
        background.layer?.backgroundColor = NSColor(
            srgbRed: 0.145,
            green: 0.145,
            blue: 0.149,
            alpha: 0.96
        ).cgColor
        background.layer?.cornerRadius = 8
        panel.contentView = background

        let stack = NSStackView()
        stack.orientation = .horizontal
        stack.alignment = .centerY
        stack.spacing = 2
        stack.translatesAutoresizingMaskIntoConstraints = false
        background.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: background.leadingAnchor, constant: 8),
            stack.trailingAnchor.constraint(equalTo: background.trailingAnchor, constant: -8),
            stack.topAnchor.constraint(equalTo: background.topAnchor, constant: 6),
            stack.bottomAnchor.constraint(equalTo: background.bottomAnchor, constant: -6),
        ])

        let items: [(String, String, String, String)] = [
            ("Pause", "pause.fill", "runPause", "normal"),
            ("Step Over", "arrow.down.to.line", "next", "normal"),
            ("Step Into", "arrow.down.forward", "stepIn", "normal"),
            ("Step Out", "arrow.up.backward", "stepOut", "normal"),
            ("Hot Reload", "bolt.fill", "hotReload", "normal"),
            ("Hot Restart", "arrow.clockwise", "hotRestart", "normal"),
            ("DevTools", "chart.bar.xaxis", "devtools", "normal"),
            ("Stop", "stop.fill", "terminate", "stop"),
        ]
        for (index, item) in items.enumerated() {
            if index == 4 || index == 7 {
                stack.addArrangedSubview(separator())
            }
            let control = button(tip: item.0, symbol: item.1, command: item.2, kind: item.3)
            if item.2 == "runPause" {
                runButton = control
            }
            stack.addArrangedSubview(control)
        }

        panel.setContentSize(NSSize(width: 300, height: 44))
    }

    func followWu() {
        guard let frame = wuFrame(), wuIsFront() else {
            if panel.isVisible {
                panel.orderOut(nil)
            }
            return
        }
        let size = panel.frame.size
        let minX = frame.minX + 8
        let maxX = max(minX, frame.maxX - size.width - 8)
        let minY = frame.minY + 8
        let maxY = max(minY, frame.maxY - size.height - 6)
        let origin = NSPoint(
            x: min(max(frame.midX - size.width / 2, minX), maxX),
            y: min(max(frame.maxY - size.height - 6, minY), maxY)
        )
        if !placed || panel.frame.origin != origin {
            panel.setFrameOrigin(origin)
            placed = true
        }
        if !panel.isVisible {
            panel.orderFrontRegardless()
        }
    }

    func wuIsFront() -> Bool {
        let application = NSWorkspace.shared.frontmostApplication
        let name = application?.localizedName ?? ""
        let identifier = application?.bundleIdentifier ?? ""
        return name == "Wu" || identifier == "me.farshed.Wu" || identifier.contains("Wu")
    }

    func wuFrame() -> NSRect? {
        guard
            let list = CGWindowListCopyWindowInfo(
                [.optionOnScreenOnly, .excludeDesktopElements],
                kCGNullWindowID
            ) as? [[String: Any]]
        else { return nil }
        var best: NSRect?
        var bestArea: CGFloat = 0
        let primaryTop = (NSScreen.screens.first { $0.frame.contains(CGPoint(x: 0, y: 0)) }
            ?? NSScreen.screens[0]).frame.maxY
        for item in list {
            guard (item[kCGWindowOwnerName as String] as? String) == "Wu" else { continue }
            guard (item[kCGWindowLayer as String] as? Int) == 0 else { continue }
            guard let bounds = item[kCGWindowBounds as String] as? [String: Any] else { continue }
            let x = (bounds["X"] as? NSNumber)?.doubleValue ?? 0
            let y = (bounds["Y"] as? NSNumber)?.doubleValue ?? 0
            let width = (bounds["Width"] as? NSNumber)?.doubleValue ?? 0
            let height = (bounds["Height"] as? NSNumber)?.doubleValue ?? 0
            if width < 200 || height < 200 { continue }
            let rect = NSRect(
                x: x,
                y: primaryTop - y - height,
                width: width,
                height: height
            )
            let area = rect.width * rect.height
            if area > bestArea {
                bestArea = area
                best = rect
            }
        }
        return best
    }

    func separator() -> NSView {
        let line = NSView()
        line.wantsLayer = true
        line.layer?.backgroundColor = NSColor(white: 1, alpha: 0.16).cgColor
        line.translatesAutoresizingMaskIntoConstraints = false
        line.widthAnchor.constraint(equalToConstant: 1).isActive = true
        line.heightAnchor.constraint(equalToConstant: 18).isActive = true
        return line
    }

    func button(tip: String, symbol: String, command: String, kind: String) -> NSButton {
        let button = NSButton()
        let config = NSImage.SymbolConfiguration(pointSize: 14, weight: .medium)
        button.image = NSImage(systemSymbolName: symbol, accessibilityDescription: tip)?
            .withSymbolConfiguration(config)
        button.imagePosition = .imageOnly
        button.isBordered = false
        button.toolTip = tip
        button.target = self
        button.action = #selector(tapped)
        button.identifier = NSUserInterfaceItemIdentifier(command)
        switch kind {
        case "stop":
            button.contentTintColor = NSColor(srgbRed: 0.95, green: 0.32, blue: 0.32, alpha: 1)
        default:
            button.contentTintColor = NSColor(white: 0.9, alpha: 1)
        }
        button.translatesAutoresizingMaskIntoConstraints = false
        button.widthAnchor.constraint(equalToConstant: 32).isActive = true
        button.heightAnchor.constraint(equalToConstant: 32).isActive = true
        return button
    }

    func setPaused(_ value: Bool) {
        paused = value
        let tip = value ? "Continue" : "Pause"
        let symbol = value ? "play.fill" : "pause.fill"
        let config = NSImage.SymbolConfiguration(pointSize: 14, weight: .medium)
        runButton?.toolTip = tip
        runButton?.image = NSImage(systemSymbolName: symbol, accessibilityDescription: tip)?
            .withSymbolConfiguration(config)
        runButton?.contentTintColor = value
            ? NSColor(srgbRed: 0.30, green: 0.78, blue: 0.45, alpha: 1)
            : NSColor(white: 0.9, alpha: 1)
    }

    @objc func tapped(_ sender: NSButton) {
        guard var command = sender.identifier?.rawValue else { return }
        if command == "runPause" {
            command = paused ? "continue" : "pause"
            setPaused(!paused)
        }
        let line = command + "\n"
        guard let data = line.data(using: .utf8) else { return }
        _ = data.withUnsafeBytes { raw in
            output?.write(raw.bindMemory(to: UInt8.self).baseAddress!, maxLength: raw.count)
        }
    }
}

let app = NSApplication.shared
let bar = DebugBar()
app.setActivationPolicy(.accessory)
app.delegate = bar
app.run()
