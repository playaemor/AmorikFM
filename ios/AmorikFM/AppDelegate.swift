import UIKit

@main
final class AppDelegate: UIResponder, UIApplicationDelegate {
    var window: UIWindow?
    private var rootWebVC: WebViewController?

    func application(
        _ application: UIApplication,
        didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil
    ) -> Bool {
        let win = UIWindow(frame: UIScreen.main.bounds)
        let vc = WebViewController()
        rootWebVC = vc
        win.rootViewController = vc
        win.makeKeyAndVisible()
        window = win
        if let launchUrl = launchOptions?[.url] as? URL {
            vc.handleDeepLink(launchUrl.absoluteString)
        }
        return true
    }

    func application(
        _ app: UIApplication,
        open url: URL,
        options: [UIApplication.OpenURLOptionsKey: Any] = [:]
    ) -> Bool {
        rootWebVC?.handleDeepLink(url.absoluteString)
        return true
    }

    func applicationWillTerminate(_ application: UIApplication) {
        rootWebVC?.handleAppTerminate()
    }
}
