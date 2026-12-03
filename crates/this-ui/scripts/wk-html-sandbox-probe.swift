// Actual macOS WKWebView, not Playwright's WebKit port. Synthetic loopback pages only.
// Reuses the nonPersistent / hidden-window approach of the existing local WK probes.
import AppKit
import Foundation
import WebKit

@MainActor
final class Probe: NSObject, NSApplicationDelegate, WKNavigationDelegate, WKScriptMessageHandler {
    let origin: URL
    let stopProbe: Bool
    var window: NSWindow?
    var web: WKWebView?
    var firstDone: Date?
    var nativeStopEpochMs: Double?
    var failures = [String]()
    var frameReports = [[String: Any]]()
    var finished = false

    init(origin: URL, stopProbe: Bool) {
        self.origin = origin
        self.stopProbe = stopProbe
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        let config = WKWebViewConfiguration()
        config.websiteDataStore = .nonPersistent()
        config.preferences.javaScriptCanOpenWindowsAutomatically = false
        // Measurement only, in an isolated content world. This is NOT a Tauri
        // command handler, a native permission, or an authorization decision.
        config.userContentController.add(self, contentWorld: .defaultClient, name: "fixtureOrigin")
        let report = """
        (()=>{
          const send=event=>{
            let depth=0,w=window;while(w!==w.parent&&depth<8){depth++;w=w.parent;}
            const csp=[...document.querySelectorAll('meta[http-equiv]')].filter(x=>x.httpEquiv.toLowerCase()==='content-security-policy').map(x=>x.content);
            window.webkit.messageHandlers.fixtureOrigin.postMessage({depth,href:location.href,csp,event});
          };
          addEventListener('securitypolicyviolation',e=>send({directive:e.effectiveDirective,blocked:e.blockedURI,disposition:e.disposition}));
          send(null);
        })();
        """
        config.userContentController.addUserScript(WKUserScript(source: report, injectionTime: .atDocumentEnd,
                                                               forMainFrameOnly: false, in: .defaultClient))
        let rect = NSRect(x: -10000, y: -10000, width: 600, height: 400)
        let view = WKWebView(frame: NSRect(origin: .zero, size: rect.size), configuration: config)
        view.navigationDelegate = self
        let container = NSWindow(contentRect: rect, styleMask: [.borderless], backing: .buffered, defer: false)
        container.isReleasedWhenClosed = false
        container.alphaValue = 0
        container.ignoresMouseEvents = true
        container.contentView = view
        container.orderBack(nil)
        window = container
        web = view
        view.load(URLRequest(url: origin, cachePolicy: .reloadIgnoringLocalCacheData))
        poll()
    }

    func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
        let frame = message.frameInfo
        frameReports.append([
            "requestURL": frame.request.url?.absoluteString ?? "nil",
            "isMainFrame": frame.isMainFrame,
            "securityOrigin": ["protocol": frame.securityOrigin.protocol, "host": frame.securityOrigin.host,
                               "port": frame.securityOrigin.port] as [String: Any],
            "observation": message.body
        ])
    }

    func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                 decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
        guard let url = action.request.url else { return decisionHandler(.cancel) }
        // Containment, not the tested boundary: the collector has the SAME origin,
        // so this delegate permits the direct-mount leak witnesses unchanged.
        let loopback = url.scheme == origin.scheme && url.host == "127.0.0.1" && url.port == origin.port
        decisionHandler(loopback || ["about", "blob", "data"].contains(url.scheme ?? "") ? .allow : .cancel)
    }

    func webView(_ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: any Error) {
        failures.append(error.localizedDescription)
    }

    func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
        finish(["error": "WebContent process terminated"], 1)
    }

    func poll() {
        guard !finished, let view = web else { return }
        let script = "JSON.stringify({done:window.done===true,messages:window.messages||[],ua:navigator.userAgent})"
        view.evaluateJavaScript(script) { value, _ in
            guard !self.finished else { return }
            if let text = value as? String, let bytes = text.data(using: .utf8),
               let snapshot = try? JSONSerialization.jsonObject(with: bytes) as? [String: Any],
               snapshot["done"] as? Bool == true {
                if self.firstDone == nil {
                    self.firstDone = Date()
                    if self.stopProbe {
                        // The JS probe starts a FINITE 1.5-second busy loop 225 ms after
                        // its bridge acknowledgement. Native stop runs independently.
                        DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) {
                            self.nativeStopEpochMs = Date().timeIntervalSince1970 * 1000
                            self.web?.stopLoading()
                        }
                    }
                }
                let messages = snapshot["messages"] as? [[String: Any]] ?? []
                let busyFinished = messages.contains { $0["type"] as? String == "fixture:busy-finished" }
                let ready = self.stopProbe ? (self.nativeStopEpochMs != nil && busyFinished) : Date().timeIntervalSince(self.firstDone!) > 0.4
                if ready { return self.finish(snapshot, 0) }
            }
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.03) { self.poll() }
        }
    }

    func finish(_ snapshot: [String: Any], _ code: Int32) {
        guard !finished else { return }
        finished = true
        var result = snapshot
        result["engine"] = "WKWebView"
        result["webkitBuild"] = Bundle(for: WKWebView.self).infoDictionary?["CFBundleVersion"] as? String ?? "unknown"
        result["os"] = ProcessInfo.processInfo.operatingSystemVersionString
        result["ephemeral"] = web.map { !$0.configuration.websiteDataStore.isPersistent } ?? false
        result["nativeStopEpochMs"] = nativeStopEpochMs
        result["navigationFailures"] = failures
        result["frameReports"] = frameReports
        if let data = try? JSONSerialization.data(withJSONObject: result, options: [.sortedKeys]),
           let text = String(data: data, encoding: .utf8) { print(text) }
        window?.close()
        exit(code)
    }
}

@main
struct Main {
    @MainActor
    static func main() {
        guard CommandLine.arguments.count >= 2, let url = URL(string: CommandLine.arguments[1]),
              url.scheme == "http", url.host == "127.0.0.1" else { exit(2) }
        // Independent of the native main queue and of WebContent's JS execution.
        // The Node parent also kills this OWN probe process after 15 seconds.
        DispatchQueue.global().asyncAfter(deadline: .now() + 12) {
            FileHandle.standardError.write(Data("WKWebView fixture watchdog expired\n".utf8))
            exit(124)
        }
        let app = NSApplication.shared
        app.setActivationPolicy(.prohibited)
        let probe = Probe(origin: url, stopProbe: CommandLine.arguments.contains("--stop-probe"))
        app.delegate = probe
        withExtendedLifetime(probe) { app.run() }
    }
}
