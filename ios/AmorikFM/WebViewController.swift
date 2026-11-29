import UIKit
import WebKit

private final class WeakScriptMessageHandler: NSObject, WKScriptMessageHandler {
    weak var target: WKScriptMessageHandler?

    init(_ target: WKScriptMessageHandler) {
        self.target = target
    }

    func userContentController(
        _ userContentController: WKUserContentController,
        didReceive message: WKScriptMessage
    ) {
        target?.userContentController(userContentController, didReceive: message)
    }
}

final class WebViewController: UIViewController, WKScriptMessageHandler, WKNavigationDelegate, WKUIDelegate, WKDownloadDelegate, UIScrollViewDelegate {
    private let bgDark = UIColor(red: 14.0 / 255.0, green: 18.0 / 255.0, blue: 24.0 / 255.0, alpha: 1.0)
    private let playback = PlaybackController()
    private var webView: WKWebView?
    private var loaderWrap: UIView?
    private var activeDownloads: [ObjectIdentifier: URL] = [:]

    override var preferredStatusBarStyle: UIStatusBarStyle {
        .lightContent
    }

    override func viewDidLoad() {
        super.viewDidLoad()
        view.backgroundColor = bgDark

        playback.commandHandler = { [weak self] cmd, arg in
            self?.dispatchNativeCommand(cmd, arg: arg)
        }
        playback.playerEventHandler = { [weak self] payload in
            self?.dispatchNativeAudioEvent(payload)
        }

        setupWebView()
        setupLoaderOverlay()
        bootEmbeddedServerAndLoad()
    }

    private func setupWebView() {
        let config = WKWebViewConfiguration()
        config.allowsInlineMediaPlayback = true
        config.allowsAirPlayForMediaPlayback = true
        config.mediaTypesRequiringUserActionForPlayback = []
        config.websiteDataStore = .default()

        let savedState = PlaybackController.savedPlaybackStateJson()
        let jsLiteral = encodeJsString(savedState)
        let appVer = (Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String) ?? "2.2.0"
        let appVerLiteral = encodeJsString(appVer)
        let bridgeJs = """
        (function() {
          window.AmorikNative = {
            platform: 'ios',
            appVersion: \(appVerLiteral),
            _cachedState: \(jsLiteral),
            _post: function(msg) {
              if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.amorik) {
                window.webkit.messageHandlers.amorik.postMessage(msg);
              }
            },
            nativePlayQueue: function(json) {
              this._post({ type: 'nativePlayQueue', payload: String(json || '') });
            },
            nativeSyncQueue: function(json) {
              this._post({ type: 'nativeSyncQueue', payload: String(json || '') });
            },
            nativeCommand: function(cmd, arg) {
              this._post({ type: 'nativeCommand', cmd: String(cmd || ''), payload: Number(arg || 0) });
            },
            updatePlaybackState: function(json) {
              this._cachedState = String(json || '');
              this._post({ type: 'updatePlaybackState', payload: this._cachedState });
            },
            getPlaybackState: function() {
              return this._cachedState || '';
            }
          };
          var preventZoom = function(e) { e.preventDefault(); };
          document.addEventListener('gesturestart', preventZoom, { passive: false });
          document.addEventListener('gesturechange', preventZoom, { passive: false });
          document.addEventListener('gestureend', preventZoom, { passive: false });
        })();
        """

        let ucc = WKUserContentController()
        ucc.addUserScript(WKUserScript(source: bridgeJs, injectionTime: .atDocumentStart, forMainFrameOnly: false))
        ucc.add(WeakScriptMessageHandler(self), name: "amorik")
        config.userContentController = ucc

        let wv = WKWebView(frame: .zero, configuration: config)
        wv.translatesAutoresizingMaskIntoConstraints = false
        wv.isOpaque = false
        wv.backgroundColor = bgDark
        wv.scrollView.backgroundColor = bgDark
        wv.scrollView.contentInsetAdjustmentBehavior = .never
        wv.scrollView.bounces = false
        wv.scrollView.bouncesZoom = false
        wv.scrollView.minimumZoomScale = 1.0
        wv.scrollView.maximumZoomScale = 1.0
        wv.scrollView.pinchGestureRecognizer?.isEnabled = false
        wv.scrollView.delegate = self
        wv.navigationDelegate = self
        wv.uiDelegate = self
        view.addSubview(wv)

        NSLayoutConstraint.activate([
            wv.topAnchor.constraint(equalTo: view.topAnchor),
            wv.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            wv.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            wv.trailingAnchor.constraint(equalTo: view.trailingAnchor)
        ])
        self.webView = wv
    }

    private func setupLoaderOverlay() {
        let wrap = UIView()
        wrap.translatesAutoresizingMaskIntoConstraints = false
        wrap.backgroundColor = bgDark

        let stack = UIStackView()
        stack.axis = .vertical
        stack.alignment = .center
        stack.spacing = 12
        stack.translatesAutoresizingMaskIntoConstraints = false

        let spinner = UIActivityIndicatorView(style: .large)
        spinner.color = UIColor(red: 0.0, green: 229.0 / 255.0, blue: 163.0 / 255.0, alpha: 1.0)
        spinner.startAnimating()

        let label = UILabel()
        label.text = "Запуск AmorikFM..."
        label.textColor = .white
        label.font = .systemFont(ofSize: 15, weight: .semibold)

        stack.addArrangedSubview(spinner)
        stack.addArrangedSubview(label)
        wrap.addSubview(stack)
        view.addSubview(wrap)

        NSLayoutConstraint.activate([
            wrap.topAnchor.constraint(equalTo: view.topAnchor),
            wrap.bottomAnchor.constraint(equalTo: view.bottomAnchor),
            wrap.leadingAnchor.constraint(equalTo: view.leadingAnchor),
            wrap.trailingAnchor.constraint(equalTo: view.trailingAnchor),
            stack.centerXAnchor.constraint(equalTo: wrap.centerXAnchor),
            stack.centerYAnchor.constraint(equalTo: wrap.centerYAnchor)
        ])
        self.loaderWrap = wrap
    }

    private func bootEmbeddedServerAndLoad() {
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            guard let self = self else { return }
            let fm = FileManager.default
            let docs = fm.urls(for: .documentDirectory, in: .userDomainMask).first
                ?? URL(fileURLWithPath: NSTemporaryDirectory())
            let rootDir = docs.appendingPathComponent("AmorikFM", isDirectory: true)
            try? fm.createDirectory(at: rootDir, withIntermediateDirectories: true)

            let port: UInt16 = rootDir.path.withCString { cPath in
                amorik_start_server(cPath)
            }

            DispatchQueue.main.async {
                guard port > 0, let url = URL(string: "http://127.0.0.1:\(port)/") else {
                    self.showBootError()
                    return
                }
                self.playback.baseUrl = "http://127.0.0.1:\(port)"
                self.webView?.load(URLRequest(url: url))
            }
        }
    }

    private func showBootError() {
        guard let wrap = loaderWrap else { return }
        for sub in wrap.subviews { sub.removeFromSuperview() }
        let label = UILabel()
        label.translatesAutoresizingMaskIntoConstraints = false
        label.text = "Не удалось запустить сервер AmorikFM"
        label.textColor = UIColor(red: 1.0, green: 0.55, blue: 0.58, alpha: 1.0)
        label.font = .systemFont(ofSize: 15, weight: .semibold)
        label.numberOfLines = 0
        label.textAlignment = .center
        wrap.addSubview(label)
        NSLayoutConstraint.activate([
            label.centerYAnchor.constraint(equalTo: wrap.centerYAnchor),
            label.leadingAnchor.constraint(equalTo: wrap.leadingAnchor, constant: 24),
            label.trailingAnchor.constraint(equalTo: wrap.trailingAnchor, constant: -24)
        ])
    }

    private func encodeJsString(_ value: String) -> String {
        if let data = try? JSONSerialization.data(withJSONObject: [value]),
           let arrStr = String(data: data, encoding: .utf8),
           arrStr.count >= 2 {
            let start = arrStr.index(after: arrStr.startIndex)
            let end = arrStr.index(before: arrStr.endIndex)
            return String(arrStr[start..<end])
        }
        return "\"\""
    }

    func dispatchNativeCommand(_ cmd: String, arg: Int64) {
        DispatchQueue.main.async { [weak self] in
            guard let self = self else { return }
            let js = "window.__amorikNativeCmd && window.__amorikNativeCmd(\(self.encodeJsString(cmd)), \(arg));"
            self.webView?.evaluateJavaScript(js, completionHandler: nil)
        }
    }

    func dispatchNativeAudioEvent(_ payload: [String: Any]) {
        guard let data = try? JSONSerialization.data(withJSONObject: payload),
              let rawJson = String(data: data, encoding: .utf8) else { return }
        let escaped = encodeJsString(rawJson)
        DispatchQueue.main.async { [weak self] in
            guard let self = self else { return }
            let js = "window.__amorikNativeAudioEvent && window.__amorikNativeAudioEvent(\(escaped));"
            self.webView?.evaluateJavaScript(js, completionHandler: nil)
        }
    }

    private var pendingDeepLink: String?

    func handleDeepLink(_ urlString: String) {
        let trimmed = urlString.trimmingCharacters(in: .whitespacesAndNewlines)
        guard trimmed.lowercased().hasPrefix("amorikfm://") else { return }
        pendingDeepLink = trimmed
        dispatchPendingDeepLinkIfReady()
    }

    private func dispatchPendingDeepLinkIfReady() {
        guard let link = pendingDeepLink, let wv = webView else { return }
        guard let data = try? JSONSerialization.data(withJSONObject: [link]),
              let arrJson = String(data: data, encoding: .utf8) else { return }
        DispatchQueue.main.async { [weak self] in
            wv.evaluateJavaScript("if (typeof window.__amorikOnDeepLink === 'function') { window.__amorikOnDeepLink(\(arrJson)[0]); 'ok'; } else { 'wait'; }") { res, _ in
                if (res as? String) == "ok" {
                    self?.pendingDeepLink = nil
                }
            }
        }
    }

    func handleAppTerminate() {
        let sem = DispatchSemaphore(value: 0)
        if Thread.isMainThread {
            webView?.evaluateJavaScript("window.__amorikNativeCmd && window.__amorikNativeCmd('stop', 0);") { _, _ in
                sem.signal()
            }
            RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.12))
        } else {
            DispatchQueue.main.async { [weak self] in
                self?.webView?.evaluateJavaScript("window.__amorikNativeCmd && window.__amorikNativeCmd('stop', 0);") { _, _ in
                    sem.signal()
                }
            }
            _ = sem.wait(timeout: .now() + 0.25)
        }
        playback.stopAndClear()
    }

    // MARK: - WKScriptMessageHandler

    func userContentController(
        _ userContentController: WKUserContentController,
        didReceive message: WKScriptMessage
    ) {
        guard message.name == "amorik",
              let body = message.body as? [String: Any],
              let type = body["type"] as? String else { return }
        if type == "updatePlaybackState", let json = body["payload"] as? String {
            playback.updateFromJson(json)
        } else if type == "nativePlayQueue", let json = body["payload"] as? String {
            playback.playFromJsonPayload(json)
        } else if type == "nativeSyncQueue", let json = body["payload"] as? String {
            playback.syncQueueFromJsonPayload(json)
        } else if type == "nativeCommand", let cmd = body["cmd"] as? String {
            let arg = (body["payload"] as? NSNumber)?.doubleValue ?? 0
            playback.handleNativeCommand(cmd, arg: arg)
        }
    }

    // MARK: - WKNavigationDelegate & WKDownloadDelegate

    func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
        webView.scrollView.minimumZoomScale = 1.0
        webView.scrollView.maximumZoomScale = 1.0
        webView.scrollView.pinchGestureRecognizer?.isEnabled = false
        dispatchPendingDeepLinkIfReady()
        guard let wrap = loaderWrap, !wrap.isHidden else { return }
        UIView.animate(withDuration: 0.18, animations: {
            wrap.alpha = 0
        }) { _ in
            wrap.isHidden = true
        }
    }

    func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationAction: WKNavigationAction,
        decisionHandler: @escaping (WKNavigationActionPolicy) -> Void
    ) {
        if #available(iOS 14.5, *), navigationAction.shouldPerformDownload {
            decisionHandler(.download)
            return
        }
        guard let url = navigationAction.request.url else {
            decisionHandler(.allow)
            return
        }
        let host = (url.host ?? "").lowercased()
        let scheme = (url.scheme ?? "").lowercased()
        let isMainOrPopup = navigationAction.targetFrame == nil || navigationAction.targetFrame?.isMainFrame == true
        if isMainOrPopup && (scheme == "http" || scheme == "https") && host != "127.0.0.1" && host != "localhost" {
            UIApplication.shared.open(url)
            decisionHandler(.cancel)
            return
        }
        decisionHandler(.allow)
    }

    func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationResponse: WKNavigationResponse,
        decisionHandler: @escaping (WKNavigationResponsePolicy) -> Void
    ) {
        let path = navigationResponse.response.url?.path ?? ""
        if path.contains("/download-file") || path.contains("/api/profile/export") || !navigationResponse.canShowMIMEType {
            decisionHandler(.download)
            return
        }
        decisionHandler(.allow)
    }

    func webView(_ webView: WKWebView, navigationResponse: WKNavigationResponse, didBecome download: WKDownload) {
        download.delegate = self
    }

    func webView(_ webView: WKWebView, navigationAction: WKNavigationAction, didBecome download: WKDownload) {
        download.delegate = self
    }

    func download(
        _ download: WKDownload,
        decideDestinationUsing response: URLResponse,
        suggestedFilename: String,
        completionHandler: @escaping (URL?) -> Void
    ) {
        let safeName = suggestedFilename.isEmpty ? "amorikfm_export" : suggestedFilename
        let dest = FileManager.default.temporaryDirectory.appendingPathComponent(safeName)
        try? FileManager.default.removeItem(at: dest)
        activeDownloads[ObjectIdentifier(download)] = dest
        completionHandler(dest)
    }

    func downloadDidFinish(_ download: WKDownload) {
        let key = ObjectIdentifier(download)
        guard let dest = activeDownloads.removeValue(forKey: key) else { return }
        DispatchQueue.main.async { [weak self] in
            guard let self = self else { return }
            let vc = UIActivityViewController(activityItems: [dest], applicationActivities: nil)
            if let pop = vc.popoverPresentationController {
                pop.sourceView = self.view
                pop.sourceRect = CGRect(x: self.view.bounds.midX, y: self.view.bounds.maxY - 60, width: 1, height: 1)
            }
            self.present(vc, animated: true)
        }
    }

    func download(_ download: WKDownload, didFailWithError error: Error, resumeData: Data?) {
        activeDownloads.removeValue(forKey: ObjectIdentifier(download))
    }

    // MARK: - UIScrollViewDelegate

    func viewForZooming(in scrollView: UIScrollView) -> UIView? {
        return nil
    }

    func scrollViewWillBeginZooming(_ scrollView: UIScrollView, with view: UIView?) {
        scrollView.pinchGestureRecognizer?.isEnabled = false
    }

    // MARK: - WKUIDelegate

    func webView(
        _ webView: WKWebView,
        createWebViewWith configuration: WKWebViewConfiguration,
        for navigationAction: WKNavigationAction,
        windowFeatures: WKWindowFeatures
    ) -> WKWebView? {
        if let url = navigationAction.request.url {
            UIApplication.shared.open(url)
        }
        return nil
    }
}
