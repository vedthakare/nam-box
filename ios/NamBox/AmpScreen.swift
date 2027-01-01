import AVFoundation
import SwiftUI
import WebKit

/// The amp. On Wi-Fi the box serves its own screen. Over Bluetooth that would take half a minute, so
/// the copy in the app is used, and over the cable too.
struct AmpScreen: UIViewRepresentable {
    enum Page: Equatable {
        case box(Address)
        /// The copy inside the app, which makes the sound on the phone.
        case builtIn
    }
    let page: Page
    /// Whether the search is in front of it.
    var covered = false
    /// Called when there is something to show.
    var ready: () -> Void = {}

    func makeCoordinator() -> Keeper { Keeper(page, ready) }

    func makeUIView(context: Context) -> WKWebView {
        let setup = WKWebViewConfiguration()
        setup.allowsInlineMediaPlayback = true
        setup.userContentController.addUserScript(WKUserScript(source: Self.touches, injectionTime: .atDocumentEnd, forMainFrameOnly: true))
        setup.userContentController.add(context.coordinator, name: "feel")
        let view = WKWebView(frame: .zero, configuration: setup)
        view.isOpaque = false
        view.backgroundColor = UIColor(Color.deep)
        view.underPageBackgroundColor = UIColor(Color.deep)
        view.scrollView.backgroundColor = .clear
        view.scrollView.bounces = false
        view.scrollView.contentInsetAdjustmentBehavior = .never // the page keeps clear of the camera itself
        view.allowsLinkPreview = false
        view.navigationDelegate = context.coordinator
        view.uiDelegate = context.coordinator
        view.alpha = 0 // until there is something to show
        #if DEBUG
        view.isInspectable = true
        #endif
        context.coordinator.view = view
        context.coordinator.load()
        return view
    }

    func updateUIView(_ view: WKWebView, context: Context) {
        view.accessibilityElementsHidden = covered
    }

    static func dismantleUIView(_ view: WKWebView, coordinator: Keeper) {
        coordinator.view = nil
        view.stopLoading()
        view.configuration.userContentController.removeAllScriptMessageHandlers()
        view.loadHTMLString("", baseURL: nil) // stops any sound
    }

    /// Tells the app about taps, and about each twentieth of the way while a stage is pulled.
    private static let touches = """
    (() => {
      const tell = what => webkit.messageHandlers.feel.postMessage(what);
      addEventListener('click', e => { if (e.target.closest?.('button')) tell('tap'); }, true);
      let last = null;
      addEventListener('pointermove', () => {
        const col = document.querySelector('.col.pulled');
        if (!col) { last = null; return; }
        const [now, min, max] = ['now', 'min', 'max'].map(k => +col.getAttribute('aria-value' + k));
        const notch = Math.round((now - min) / (max - min) * 20);
        if (last !== null && notch !== last) tell(now === min || now === max ? 'end' : 'notch');
        last = notch;
      });
    })();
    """

    @MainActor
    final class Keeper: NSObject, WKNavigationDelegate, WKUIDelegate, WKDownloadDelegate, WKScriptMessageHandler {
        weak var view: WKWebView?
        private var files: [WKDownload: URL] = [:]
        private let page: Page
        private let ready: () -> Void
        private let tap = UIImpactFeedbackGenerator(style: .light)
        private let end = UIImpactFeedbackGenerator(style: .rigid)
        private let notch = UISelectionFeedbackGenerator()

        private static let copy = Bundle.main.url(forResource: "nam-box", withExtension: "html")

        init(_ page: Page, _ ready: @escaping () -> Void) {
            self.page = page
            self.ready = ready
        }

        func load() {
            switch page {
            case .box(let address):
                guard let url = address.url else { return }
                if address.way != .wifi {
                    guard let page = Self.copy.flatMap({ try? String(contentsOf: $0, encoding: .utf8) }) else { return }
                    let mark = address.way == .bluetooth ? "data-box=\"slow\"" : "data-box"
                    let marked = page.replacingOccurrences(of: "<html lang=\"en\">", with: "<html lang=\"en\" \(mark)>")
                    view?.loadHTMLString(marked, baseURL: url)
                    return
                }
                view?.load(URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 10))
            case .builtIn:
                guard let file = Self.copy else { return }
                view?.loadFileURL(file, allowingReadAccessTo: file)
            }
        }

        private func tryAgain() {
            Task { [weak self] in
                try? await Task.sleep(for: .seconds(1))
                self?.load()
            }
        }

        func webView(_ view: WKWebView, didFinish navigation: WKNavigation!) {
            ready()
            UIView.animate(withDuration: 0.25) { view.alpha = 1 }
        }
        func webView(_ view: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: Error) {
            // A link that turns out to be a file ends this way too (102, "frame load interrupted").
            if (error as? URLError)?.code != .cancelled, (error as NSError).code != 102 { tryAgain() }
        }
        func webView(_ view: WKWebView, didFail navigation: WKNavigation!, withError error: Error) {
            if (error as? URLError)?.code != .cancelled { tryAgain() }
        }
        func webViewWebContentProcessDidTerminate(_ view: WKWebView) { load() }

        // MARK: Files that leave the page

        func webView(_ view: WKWebView, decidePolicyFor action: WKNavigationAction) async -> WKNavigationActionPolicy {
            action.shouldPerformDownload ? .download : .allow
        }
        func webView(_ view: WKWebView, decidePolicyFor answer: WKNavigationResponse) async -> WKNavigationResponsePolicy {
            let how = (answer.response as? HTTPURLResponse)?.value(forHTTPHeaderField: "Content-Disposition") ?? ""
            return how.lowercased().hasPrefix("attachment") ? .download : .allow
        }
        func webView(_ view: WKWebView, navigationAction: WKNavigationAction, didBecome download: WKDownload) { download.delegate = self }
        func webView(_ view: WKWebView, navigationResponse: WKNavigationResponse, didBecome download: WKDownload) { download.delegate = self }

        func download(_ download: WKDownload, decideDestinationUsing answer: URLResponse, suggestedFilename name: String) async -> URL? {
            if let code = (answer as? HTTPURLResponse)?.statusCode, code != 200 { return nil }
            let folder = FileManager.default.temporaryDirectory.appending(path: UUID().uuidString)
            try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            // The box sends no name of its own. If the link's did not come through, the address has it.
            let key = answer.url.flatMap { URLComponents(url: $0, resolvingAgainstBaseURL: true) }?.queryItems?.first { $0.name == "key" }?.value
            let known = key.flatMap { $0.hasPrefix("file:") ? String($0.dropFirst(5)) : nil }
            let best = name.lowercased().hasSuffix(".nam") ? name : known ?? name
            let file = folder.appending(path: best.replacingOccurrences(of: "/", with: "-"))
            files[download] = file
            return file
        }
        func downloadDidFinish(_ download: WKDownload) {
            guard let file = files.removeValue(forKey: download) else { return }
            let sheet = UIActivityViewController(activityItems: [file], applicationActivities: nil)
            sheet.completionWithItemsHandler = { _, _, _, _ in try? FileManager.default.removeItem(at: file.deletingLastPathComponent()) }
            if let view {
                sheet.popoverPresentationController?.sourceView = view
                sheet.popoverPresentationController?.sourceRect = CGRect(x: view.bounds.midX, y: view.bounds.midY, width: 0, height: 0)
            }
            show(sheet)
        }
        func download(_ download: WKDownload, didFailWithError error: Error, resumeData: Data?) {
            if let file = files.removeValue(forKey: download) { try? FileManager.default.removeItem(at: file.deletingLastPathComponent()) }
            let note = UIAlertController(title: "The file did not arrive", message: "Check that the box is on, then try again.", preferredStyle: .alert)
            note.addAction(UIAlertAction(title: "OK", style: .default))
            show(note)
        }
        private func show(_ thing: UIViewController) {
            var top = view?.window?.rootViewController
            while let next = top?.presentedViewController { top = next }
            top?.present(thing, animated: true)
        }

        /// Links to other websites open in Safari.
        func webView(_ view: WKWebView, createWebViewWith setup: WKWebViewConfiguration, for action: WKNavigationAction, windowFeatures: WKWindowFeatures) -> WKWebView? {
            if let url = action.request.url, url.scheme == "https" { UIApplication.shared.open(url) }
            return nil
        }

        /// The iPhone has already asked about the microphone itself. Asking twice helps nobody.
        func webView(_ view: WKWebView, requestMediaCapturePermissionFor origin: WKSecurityOrigin, initiatedByFrame frame: WKFrameInfo, type: WKMediaCaptureType, decisionHandler: @escaping @MainActor (WKPermissionDecision) -> Void) {
            decisionHandler(type == .microphone ? .grant : .deny)
        }

        func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage) {
            switch message.body as? String {
            case "tap": tap.impactOccurred()
            case "end": end.impactOccurred()
            case "notch": notch.selectionChanged()
            default: break
            }
        }
    }
}
