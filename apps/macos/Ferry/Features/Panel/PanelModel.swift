import Observation

@MainActor @Observable
final class PanelModel {
    var query = ""
    private(set) var coreGreeting = ""

    func loadGreeting() async {
        guard coreGreeting.isEmpty else { return }
        do {
            coreGreeting = try await CoreBridge.shared.hello("Ferry")
        } catch {
            coreGreeting = "Core unavailable"
        }
    }
}
