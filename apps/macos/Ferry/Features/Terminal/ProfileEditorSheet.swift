import SwiftUI

/// New AWS profile: SSO or access key. Calls `created` with the profile name after the core writes it.
struct ProfileEditorSheet: View {
    @State private var model = ProfileEditorModel()
    @Environment(\.dismiss) private var dismiss
    let created: (String) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            Form {
                Picker("Type", selection: $model.kind) {
                    ForEach(ProfileEditorModel.Kind.allCases) { Text($0.title).tag($0) }
                }
                .pickerStyle(.segmented)
                TextField("Profile Name", text: $model.name, prompt: Text("work-dev"))
                switch model.kind {
                case .sso:
                    TextField("Start URL", text: $model.startURL, prompt: Text("https://example.awsapps.com/start"))
                    TextField("SSO Region", text: $model.ssoRegion, prompt: Text("us-east-1"))
                    TextField("Account ID", text: $model.accountID, prompt: Text("123456789012"))
                    TextField("Role Name", text: $model.roleName, prompt: Text("AdministratorAccess"))
                case .accessKey:
                    TextField("Access Key ID", text: $model.accessKeyID, prompt: Text("AKIA…"))
                    SecureField("Secret Access Key", text: $model.secretAccessKey)
                    SecureField("Session Token", text: $model.sessionToken, prompt: Text("Only for temporary keys (ASIA…)"))
                }
                TextField("Default Region", text: $model.region, prompt: Text("Optional, e.g. ap-southeast-1"))
                Section {
                    if let error = model.error {
                        Label(error, systemImage: IconKey.error.symbol())
                            .foregroundStyle(.red)
                    }
                } footer: {
                    Text(model.kind == .sso
                        ? "Written to ~/.aws/config. Sign in with Ferry or `aws sso login`."
                        : "Keys go to ~/.aws/credentials (readable only by you), the region to ~/.aws/config. Both files are backed up first.")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                }
            }
            .formStyle(.grouped)
            HStack {
                Spacer()
                Button("Cancel", role: .cancel) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button("Create") {
                    Task {
                        if let name = await model.create() {
                            created(name)
                            dismiss()
                        }
                    }
                }
                .keyboardShortcut(.defaultAction)
                .disabled(!model.canCreate)
            }
            .padding()
        }
        .frame(width: 460)
        .autocorrectionDisabled()
    }
}
