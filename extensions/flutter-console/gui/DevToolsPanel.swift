import AppKit
import WebKit

final class Panel: NSObject, NSApplicationDelegate {
    let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 1100, height: 760),
        styleMask: [.titled, .closable, .miniaturizable, .resizable],
        backing: .buffered,
        defer: false
    )
    let webView = WKWebView()
    var lastWuFrame: NSRect?
    var pageURL: String

    init(pageURL: String) {
        self.pageURL = pageURL
        super.init()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        window.title = "Flutter DevTools"
        window.titlebarAppearsTransparent = false
        window.isReleasedWhenClosed = false
        webView.translatesAutoresizingMaskIntoConstraints = false
        window.contentView?.addSubview(webView)
        if let content = window.contentView {
            NSLayoutConstraint.activate([
                webView.leadingAnchor.constraint(equalTo: content.leadingAnchor),
                webView.trailingAnchor.constraint(equalTo: content.trailingAnchor),
                webView.topAnchor.constraint(equalTo: content.topAnchor),
                webView.bottomAnchor.constraint(equalTo: content.bottomAnchor),
            ])
        }
        load(pageURL)
        snap(to: wuFrame())
        window.makeKeyAndOrderFront(nil)
        Timer.scheduledTimer(withTimeInterval: 0.4, repeats: true) { [weak self] _ in
            self?.followWu()
            self?.reloadIfPageChanged()
        }
    }

    func load(_ page: String) {
        guard let url = URL(string: page) else { return }
        pageURL = page
        webView.load(URLRequest(url: url))
    }

    func reloadIfPageChanged() {
        let path = NSString(string: "~/.config/wu/extensions/flutter-console/devtools_page.url")
            .expandingTildeInPath
        guard let page = try? String(contentsOfFile: path, encoding: .utf8) else { return }
        let trimmed = page.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty || trimmed == pageURL { return }
        load(trimmed)
    }

    func followWu() {
        guard let frame = wuFrame() else { return }
        if frame.equalTo(lastWuFrame ?? .zero) { return }
        lastWuFrame = frame
        snap(to: frame)
    }

    func snap(to frame: NSRect?) {
        guard let frame else {
            window.center()
            return
        }
        let width = min(max(frame.width * 0.62, 960), frame.width - 24)
        window.setFrame(
            NSRect(x: frame.maxX - width, y: frame.minY, width: width, height: frame.height),
            display: true
        )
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
        let screenTop = NSScreen.screens.map(\.frame.maxY).max() ?? 0
        for item in list {
            guard (item[kCGWindowOwnerName as String] as? String) == "Wu" else { continue }
            guard (item[kCGWindowLayer as String] as? Int) == 0 else { continue }
            guard let bounds = item[kCGWindowBounds as String] as? [String: Any] else { continue }
            let x = (bounds["X"] as? NSNumber)?.doubleValue ?? 0
            let y = (bounds["Y"] as? NSNumber)?.doubleValue ?? 0
            let width = (bounds["Width"] as? NSNumber)?.doubleValue ?? 0
            let height = (bounds["Height"] as? NSNumber)?.doubleValue ?? 0
            let rect = NSRect(
                x: x,
                y: screenTop - y - height,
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
}

let page = CommandLine.arguments.dropFirst().first ?? "about:blank"
let app = NSApplication.shared
let panel = Panel(pageURL: page)
app.setActivationPolicy(.regular)
app.delegate = panel
app.run()
