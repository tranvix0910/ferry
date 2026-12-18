namespace Ferry.App.Services;

/// Win32 MOD_* values, so they pass straight to RegisterHotKey.
[Flags]
internal enum HotkeyModifiers : uint { None = 0, Alt = 1, Ctrl = 2, Shift = 4, Win = 8 }

/// A global shortcut, stored in settings as "Ctrl+Alt+Space". Key is a Win32 virtual-key code (same values as
/// Windows.System.VirtualKey). No WinUI types: the tests link this file.
internal readonly record struct Hotkey(HotkeyModifiers Modifiers, uint Key)
{
    private const uint Space = 0x20;

    /// PLAN §5.1.
    public static readonly Hotkey Default = new(HotkeyModifiers.Ctrl | HotkeyModifiers.Alt, Space);

    private static readonly (HotkeyModifiers Mod, string Name)[] ModNames =
    [
        (HotkeyModifiers.Ctrl, "Ctrl"), (HotkeyModifiers.Alt, "Alt"), (HotkeyModifiers.Shift, "Shift"), (HotkeyModifiers.Win, "Win"),
    ];

    /// Name for a virtual-key code, or null when the key can't be part of a shortcut.
    // shortcut: letters, digits, F1-F24 and Space only; add punctuation and arrow keys when someone asks for them.
    public static string? KeyName(uint vk) => vk switch
    {
        Space => "Space",
        >= '0' and <= '9' or >= 'A' and <= 'Z' => ((char)vk).ToString(),
        >= 0x70 and <= 0x87 => $"F{vk - 0x6F}",
        _ => null,
    };

    /// Null for an unsupported key, or without Ctrl, Alt or Win: Shift alone would swallow typed capitals.
    public static Hotkey? Create(HotkeyModifiers modifiers, uint vk) =>
        KeyName(vk) is null || (modifiers & ~HotkeyModifiers.Shift) == HotkeyModifiers.None ? null : new Hotkey(modifiers, vk);

    public static Hotkey? Parse(string? text)
    {
        if (string.IsNullOrWhiteSpace(text)) return null;
        var parts = text.Split('+', StringSplitOptions.TrimEntries);
        var modifiers = HotkeyModifiers.None;
        foreach (var part in parts[..^1])
        {
            var match = Array.Find(ModNames, m => m.Name.Equals(part, StringComparison.OrdinalIgnoreCase));
            if (match.Name is null) return null;
            modifiers |= match.Mod;
        }
        var key = parts[^1];
        uint? vk = key.Equals("Space", StringComparison.OrdinalIgnoreCase) ? Space
            : key.Length == 1 && char.IsAsciiLetterOrDigit(key[0]) ? char.ToUpperInvariant(key[0])
            : key.Length > 1 && key[0] is 'F' or 'f' && uint.TryParse(key[1..], out var n) && n is >= 1 and <= 24 ? 0x6F + n
            : null;
        return vk is { } v ? Create(modifiers, v) : null;
    }

    /// The saved shortcut, or the default when unset or unreadable.
    public static Hotkey FromSetting(string? text) => Parse(text) ?? Default;

    public override string ToString()
    {
        var mods = Modifiers;
        return string.Join('+', ModNames.Where(m => mods.HasFlag(m.Mod)).Select(m => m.Name).Append(KeyName(Key)));
    }
}
