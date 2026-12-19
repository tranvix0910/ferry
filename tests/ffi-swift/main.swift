// FFI spike proof (issue #2): hello, async ping, one callback, one typed error.
import Foundation

final class Listener: EventListener, @unchecked Sendable {
    let got = DispatchSemaphore(value: 0)
    func onEvent(event: CoreEvent) {
        precondition(event == .hostsChanged, "unexpected event \(event)")
        got.signal()
    }
}

let listener = Listener()
let core = FerryCore(listener: listener)

let greeting = try core.hello(name: "Swift")
precondition(greeting == "Hello, Swift!", greeting)
precondition(listener.got.wait(timeout: .now() + 5) == .success, "no callback")

do {
    _ = try core.hello(name: "")
    preconditionFailure("expected FfiError")
} catch FfiError.Invalid(let field, _) {
    precondition(field == "name")
}

let pong = await core.ping(delayMs: 10)
precondition(pong == "pong after 10 ms", pong)
print("swift ffi ok: \(greeting) / \(pong) / callback received / typed error")
