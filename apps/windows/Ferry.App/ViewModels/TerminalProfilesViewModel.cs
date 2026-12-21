using uniffi.ferry_ffi;

namespace Ferry.App.ViewModels;

/// One entry of the terminal's AWS profile picker. Name null = "No profile".
internal sealed record ProfileChoice(string? Name, string Label);

/// AWS profile picker in the terminal window toolbar. No WinUI types: the test project links this file.
internal sealed class TerminalProfilesViewModel
{
    public List<ProfileChoice> Choices { get; } = [];

    /// Last picked profile; new shell tabs start with it. Null = none.
    public string? Current { get; private set; }

    public int SelectedIndex => Math.Max(0, Choices.FindIndex(c => c.Name == Current));

    /// Rebuilds the list ("No profile" first). A profile that is gone (deleted) is no longer current.
    public void Load(IEnumerable<AwsProfile> profiles, string noProfileLabel)
    {
        Choices.Clear();
        Choices.Add(new ProfileChoice(null, noProfileLabel));
        foreach (var p in profiles) Choices.Add(new ProfileChoice(p.Name, p.Name));
        if (!Choices.Any(c => c.Name == Current)) Current = null;
    }

    /// Picks entry `index`. Returns the line to type into the active tab, or null when that tab isn't a plain shell
    /// (a connect tab runs ferry, not a shell). `switchCommand` is FerryCore.ProfileSwitchCommand for PowerShell.
    public string? Pick(int index, bool activeIsShell, Func<string?, string> switchCommand)
    {
        if (index < 0 || index >= Choices.Count) return null;
        Current = Choices[index].Name;
        return activeIsShell ? switchCommand(Current) + "\r" : null;
    }
}
