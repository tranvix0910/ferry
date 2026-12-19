using Ferry.App.Services;
using Xunit;

public class HotkeyTests
{
    [Fact]
    public void DefaultIsCtrlAltSpace() => Assert.Equal("Ctrl+Alt+Space", Hotkey.Default.ToString());

    [Theory]
    [InlineData("Ctrl+Alt+Space", "Ctrl+Alt+Space")]
    [InlineData("alt + ctrl + space", "Ctrl+Alt+Space")]
    [InlineData("Win+Shift+k", "Shift+Win+K")]
    [InlineData("Ctrl+F12", "Ctrl+F12")]
    [InlineData("Alt+7", "Alt+7")]
    public void ParsesAndFormats(string text, string expected) => Assert.Equal(expected, Hotkey.Parse(text)?.ToString());

    [Theory]
    [InlineData(null)]
    [InlineData("")]
    [InlineData("Space")]          // no modifier
    [InlineData("Shift+A")]        // Shift alone would eat typed capitals
    [InlineData("Ctrl+Meta+A")]    // unknown modifier
    [InlineData("Ctrl+Tab")]       // unsupported key
    [InlineData("Ctrl+F25")]
    [InlineData("Ctrl+")]
    public void RejectsInvalid(string? text) => Assert.Null(Hotkey.Parse(text));

    [Fact]
    public void FromSettingFallsBackToDefault()
    {
        Assert.Equal(Hotkey.Default, Hotkey.FromSetting("garbage"));
        Assert.Equal(new Hotkey(HotkeyModifiers.Ctrl | HotkeyModifiers.Shift, 'P'), Hotkey.FromSetting("Ctrl+Shift+P"));
    }

    [Fact]
    public void CreateRoundTrips()
    {
        var k = Hotkey.Create(HotkeyModifiers.Alt | HotkeyModifiers.Win, 0x70);
        Assert.Equal("Alt+Win+F1", k?.ToString());
        Assert.Equal(k, Hotkey.Parse(k!.Value.ToString()));
        Assert.Null(Hotkey.Create(HotkeyModifiers.Ctrl, 0x09)); // Tab
    }
}
