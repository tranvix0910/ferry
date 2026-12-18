import SwiftUI

/// Native SSO sign-in sheet: the device code in large digits, Copy and Open Browser (#34).
struct DeviceCodeView: View {
    @Bindable var model: PanelModel
    @Environment(\.glassSnapshot) private var snapshot

    var body: some View {
        if let state = model.deviceCode {
            VStack(spacing: Theme.spacing * 2) {
                header(state)
                Text(verbatim: state.userCode)
                    .font(.system(size: 40, weight: .semibold, design: .monospaced))
                    .tracking(4)
                    .textSelection(.enabled)
                    .padding(.horizontal, Theme.spacing * 3)
                    .padding(.vertical, Theme.spacing * 1.5)
                    .background(.background.secondary, in: .rect(cornerRadius: Theme.cornerRadius))
                    .accessibilityLabel(Text("Device code \(spelled(state.userCode))"))
                Text(verbatim: state.verificationUri)
                    .font(.callout.monospaced())
                    .foregroundStyle(.secondary)
                    .textSelection(.enabled)
                    .lineLimit(1)
                    .truncationMode(.middle)
                if let error = state.error {
                    Label(error, systemImage: IconKey.warning.symbol())
                        .font(.callout)
                        .foregroundStyle(.orange)
                        .symbolRenderingMode(.hierarchical)
                        .fixedSize(horizontal: false, vertical: true)
                } else {
                    HStack(spacing: Theme.spacing) {
                        ProgressView().controlSize(.small)
                        Text("Waiting for approval in the browser")
                    }
                    .font(.callout)
                    .foregroundStyle(.secondary)
                    .accessibilityElement(children: .combine)
                }
                GlassGroup {
                    HStack(spacing: Theme.spacing) {
                        Button(state.error == nil ? "Cancel" : "Close", role: .cancel) { model.deviceCode = nil }
                            .keyboardShortcut(.cancelAction)
                        Spacer()
                        Button("Copy Code", systemImage: IconKey.copy.symbol()) { model.copyDeviceCode() }
                            .keyboardShortcut("c")
                        Button("Open Browser", systemImage: IconKey.console.symbol()) { model.openVerificationPage() }
                            .modifier(ProminentButton(glass: !snapshot))
                            .keyboardShortcut(.defaultAction)
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.large)
                }
            }
            .padding(Theme.spacing * 3)
            .frame(width: 440)
            .glassSurface(in: .rect(cornerRadius: Theme.cornerRadius * 1.5))
        }
    }

    private func header(_ state: DeviceCodeState) -> some View {
        VStack(spacing: Theme.spacing) {
            Image(icon: .key)
                .symbolRenderingMode(.hierarchical)
                .font(.system(size: 32))
                .foregroundStyle(Theme.teal)
                .accessibilityHidden(true)
            Text("Sign In to \(state.profile)")
                .font(.title2.weight(.semibold))
                .accessibilityAddTraits(.isHeader)
            Text("Confirm this code on the AWS sign-in page. Ferry saves the session where the AWS CLI looks for it.")
                .font(.callout)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    /// "ABCD-EFGH" reads letter by letter instead of as a word.
    private func spelled(_ code: String) -> String {
        code.filter { $0 != "-" }.map(String.init).joined(separator: " ")
    }
}

#if DEBUG
#Preview("Device Code") {
    DeviceCodeView(model: .sample(deviceCode: true)).padding()
}
#endif
