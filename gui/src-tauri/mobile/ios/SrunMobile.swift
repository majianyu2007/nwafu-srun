import AppIntents
import Foundation
import UIKit

@_silgen_name("srun_mobile_event")
private func srunMobileEvent(_ action: Int32)

@_cdecl("srun_mobile_observe_foreground")
public func srunMobileObserveForeground() {
    _ = NotificationCenter.default.addObserver(
        forName: UIApplication.didBecomeActiveNotification,
        object: nil,
        queue: .main
    ) { _ in srunMobileEvent(1) }
}

@available(iOS 16.0, *)
struct ConnectCampusIntent: AppIntent {
    static var title: LocalizedStringResource = "连接校园网"
    static var openAppWhenRun: Bool = true

    @MainActor
    func perform() async throws -> some IntentResult {
        srunMobileEvent(2)
        return .result()
    }
}

@available(iOS 16.0, *)
struct LogoutCampusIntent: AppIntent {
    static var title: LocalizedStringResource = "校园网下线"
    static var openAppWhenRun: Bool = true

    @MainActor
    func perform() async throws -> some IntentResult {
        srunMobileEvent(3)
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
