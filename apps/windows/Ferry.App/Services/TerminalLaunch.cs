using System.Collections;
using System.Text;

namespace Ferry.App.Services;

/// What an in-app terminal tab runs: shell path, command line and environment. No WinUI types: the tests link this file.
internal static class TerminalLaunch
{
    /// PowerShell 7 (pwsh.exe) from PATH, else Windows PowerShell. Relative PATH entries are skipped so a
    /// pwsh.exe in the working folder never runs.
    public static string Shell(string? path, string systemRoot, Func<string, bool> exists)
    {
        foreach (var dir in (path ?? "").Split(';', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries))
        {
            if (!Path.IsPathFullyQualified(dir)) continue;
            var pwsh = Path.Combine(dir, "pwsh.exe");
            if (exists(pwsh)) return pwsh;
        }
        return Path.Combine(systemRoot, "System32", "WindowsPowerShell", "v1.0", "powershell.exe");
    }

    /// Joins argv into one CreateProcess command line, quoted the way CommandLineToArgvW splits it back.
    public static string CommandLine(IEnumerable<string> argv) => string.Join(' ', argv.Select(Quote));

    private static string Quote(string arg)
    {
        if (arg.Length > 0 && arg.IndexOfAny([' ', '\t', '\n', '\v', '"']) < 0) return arg;
        var sb = new StringBuilder("\"");
        var slashes = 0;
        foreach (var c in arg)
        {
            if (c == '\\')
            {
                slashes++;
                continue;
            }
            // Backslashes count only before a quote: double them there, plus one to escape the quote.
            sb.Append('\\', c == '"' ? slashes * 2 + 1 : slashes).Append(c);
            slashes = 0;
        }
        return sb.Append('\\', slashes * 2).Append('"').ToString();
    }

    /// CREATE_UNICODE_ENVIRONMENT block: the parent's variables, plus AWS_PROFILE when a profile is given.
    /// Sorted case-insensitively as Windows expects; ends with the extra NUL.
    public static string EnvironmentBlock(IDictionary parent, string? awsProfile)
    {
        var env = new SortedDictionary<string, string>(StringComparer.OrdinalIgnoreCase);
        foreach (DictionaryEntry e in parent) env[(string)e.Key] = e.Value as string ?? "";
        if (awsProfile is not null)
        {
            if (awsProfile.Length == 0 || awsProfile.Contains('\0')) throw new ArgumentException("bad profile name", nameof(awsProfile));
            env["AWS_PROFILE"] = awsProfile;
            // Exported keys would win over AWS_PROFILE.
            foreach (var key in new[] { "AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY", "AWS_SESSION_TOKEN" }) env.Remove(key);
        }
        return string.Concat(env.Select(kv => $"{kv.Key}={kv.Value}\0")) + "\0";
    }
}
