import AppIntents
import Foundation
import UIKit
import WebKit

@_silgen_name("srun_mobile_register_lock_webview")
private func srunMobileRegisterLockWebview(_ cb: @convention(c) () -> Void)

@_silgen_name("srun_mobile_event")
private func srunMobileEvent(_ action: Int32)

@_silgen_name("srun_mobile_action")
private func srunMobileAction(
    _ action: Int32,
    _ ctx: UnsafeMutableRawPointer?,
    _ completion: @convention(c) (UnsafeMutableRawPointer?, Bool) -> Void
)

private final class ActionGate: @unchecked Sendable {
    private let lock = NSLock()
    private var continuation: CheckedContinuation<Bool, Never>?
    private var settled = false

    init(_ continuation: CheckedContinuation<Bool, Never>) {
        self.continuation = continuation
    }

    func finish(_ ok: Bool) {
        lock.lock()
        guard !settled else {
            lock.unlock()
            return
        }
        settled = true
        let cont = continuation
        continuation = nil
        lock.unlock()
        cont?.resume(returning: ok)
    }
}

private func runMobileAction(_ code: Int32) async -> Bool {
    await withCheckedContinuation { continuation in
        let gate = ActionGate(continuation)
        let retained = Unmanaged.passRetained(gate).toOpaque()
        DispatchQueue.global().asyncAfter(deadline: .now() + 12) {
            gate.finish(false)
        }
        srunMobileAction(code, retained) { ptr, ok in
            guard let ptr else { return }
            let box = Unmanaged<ActionGate>.fromOpaque(ptr).takeRetainedValue()
            box.finish(ok)
        }
    }
}

private func lockWebViews(in view: UIView) {
    if let webView = view as? WKWebView {
        let sv = webView.scrollView
        sv.bounces = false
        sv.alwaysBounceVertical = false
        sv.alwaysBounceHorizontal = false
        sv.isScrollEnabled = false
        sv.showsHorizontalScrollIndicator = false
        sv.showsVerticalScrollIndicator = false
        sv.contentInsetAdjustmentBehavior = .never
        sv.pinchGestureRecognizer?.isEnabled = false
        sv.isDirectionalLockEnabled = true
    }
    for subview in view.subviews {
        lockWebViews(in: subview)
    }
}

private func configureIosWebViews() {
    DispatchQueue.main.async {
        for scene in UIApplication.shared.connectedScenes {
            guard let windowScene = scene as? UIWindowScene else { continue }
            for window in windowScene.windows {
                lockWebViews(in: window)
            }
        }
    }
}

@_cdecl("srun_mobile_observe_foreground")
public func srunMobileObserveForeground() {
    srunMobileRegisterLockWebview {
        configureIosWebViews()
    }
    _ = NotificationCenter.default.addObserver(
        forName: UIApplication.didBecomeActiveNotification,
        object: nil,
        queue: .main
    ) { _ in
        configureIosWebViews()
        srunMobileEvent(1)
    }
    _ = NotificationCenter.default.addObserver(
        forName: UIWindow.didBecomeKeyNotification,
        object: nil,
        queue: .main
    ) { _ in
        configureIosWebViews()
    }
}

@available(iOS 16.0, *)
struct ConnectCampusIntent: AppIntent {
    static var title: LocalizedStringResource = "连接校园网"
    static var openAppWhenRun: Bool = true

    @MainActor
    func perform() async throws -> some IntentResult {
        _ = await runMobileAction(2)
        return .result()
    }
}

@available(iOS 16.0, *)
struct LogoutCampusIntent: AppIntent {
    static var title: LocalizedStringResource = "校园网下线"
    static var openAppWhenRun: Bool = true

    @MainActor
    func perform() async throws -> some IntentResult {
        _ = await runMobileAction(3)
        return .result()
    }
}

@available(iOS 16.0, *)
struct CampusShortcuts: AppShortcutsProvider {
    static var appShortcuts: [AppShortcut] {
        AppShortcut(
            intent: ConnectCampusIntent(),
            phrases: ["使用\(.applicationName)连接校园网", "Connect campus with \(.applicationName)"],
            shortTitle: "连接校园网",
            systemImageName: "wifi"
        )
        AppShortcut(
            intent: LogoutCampusIntent(),
            phrases: ["使用\(.applicationName)校园网下线", "Disconnect campus with \(.applicationName)"],
            shortTitle: "校园网下线",
            systemImageName: "wifi.slash"
        )
    }
}
