import SwiftUI

/// Confirms an EC2 Start, Stop or Reboot (#35). Production hosts need the name typed.
struct PowerConfirmSheet: View {
    @Bindable var model: PanelModel
    @Environment(\.dismiss) private var dismiss
    @FocusState private var nameFocused: Bool

    var body: some View {
        if let request = model.powerRequest {
            let plan = request.plan
            VStack(alignment: .leading, spacing: Theme.spacing * 2) {
                HStack(alignment: .top, spacing: Theme.spacing * 1.5) {
                    Image(systemName: plan.requiresTypedName ? "exclamationmark.triangle.fill" : plan.action.symbol)
                        .symbolRenderingMode(.hierarchical)
                        .font(.system(size: 32))
                        .foregroundStyle(plan.requiresTypedName ? .orange : Theme.teal)
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 4) {
                        Text(plan.action.confirmTitle(plan.hostName))
                            .font(.title3.weight(.semibold))
                            .accessibilityAddTraits(.isHeader)
                        Text(explanation(plan))
                            .font(.callout)
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }
                Form {
                    LabeledContent("Host", value: plan.hostName)
                    LabeledContent("Account") { mono(plan.accountId) }
                    LabeledContent("Region") { mono(plan.region) }
                    LabeledContent("Instance") { mono(plan.instanceId) }
                    if plan.requiresTypedName {
                        LabeledContent("Environment") {
                            Label("Production", systemImage: "exclamationmark.shield.fill")
                                .foregroundStyle(.orange)
                                .symbolRenderingMode(.hierarchical)
                        }
                    }
                }
                .formStyle(.grouped)
                .scrollDisabled(true)
                .fixedSize(horizontal: false, vertical: true)
                if plan.requiresTypedName {
                    VStack(alignment: .leading, spacing: 4) {
                        Text("Type \(Text(plan.hostName).font(.callout.monospaced().weight(.semibold))) to confirm.")
                            .font(.callout)
                        TextField("Host Name", text: typed, prompt: Text(plan.hostName))
                            .textFieldStyle(.roundedBorder)
                            .font(.body.monospaced())
                            .focused($nameFocused)
                            .onSubmit(confirm)
                            .accessibilityLabel(Text("Type \(plan.hostName) to confirm"))
                    }
                }
                if let error = request.error {
                    Label(error, systemImage: IconKey.error.symbol())
                        .font(.callout)
                        .foregroundStyle(.red)
                        .symbolRenderingMode(.hierarchical)
                }
                HStack {
                    Spacer()
                    Button("Cancel", role: .cancel) { model.powerRequest = nil }
                        .keyboardShortcut(.cancelAction)
                    Button(role: plan.action.isDestructive ? .destructive : nil, action: confirm) {
                        if request.running { ProgressView().controlSize(.small) } else { Text(plan.action.title) }
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(plan.action.isDestructive ? .red : nil)
                    .keyboardShortcut(.defaultAction)
                    .disabled(!request.canConfirm)
                }
            }
            .padding(Theme.spacing * 3)
            .frame(width: 440)
            .onAppear { nameFocused = plan.requiresTypedName }
        }
    }

    private var typed: Binding<String> {
        Binding(get: { model.powerRequest?.typedName ?? "" }, set: { model.powerRequest?.typedName = $0 })
    }

    private func confirm() {
        Task { await model.confirmPower() }
    }

    private func explanation(_ plan: PowerPlan) -> String {
        switch plan.action {
        case .start: String(localized: "The instance starts and is billed while it runs.")
        case .stop: String(localized: "Open sessions and tunnels through this host end. Data on instance store volumes is lost.")
        case .reboot: String(localized: "Open sessions and tunnels through this host end while it restarts.")
        }
    }

    private func mono(_ s: String) -> some View {
        Text(s).font(.body.monospaced()).textSelection(.enabled)
    }
}

#if DEBUG
#Preview("Stop, Production") {
    PowerConfirmSheet(model: .sample(power: SampleData.powerPlan()))
}

#Preview("Start") {
    PowerConfirmSheet(model: .sample(power: SampleData.powerPlan(.start, production: false)))
}
#endif
