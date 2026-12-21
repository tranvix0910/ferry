using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Text;
using Microsoft.Win32.SafeHandles;

namespace Ferry.App.Services;

/// One child process on a Windows pseudo console (ConPTY). Output and exit callbacks run on background threads.
internal sealed class PseudoConsole : IDisposable
{
    private IntPtr _hpc;
    private readonly SafeProcessHandle _process;
    private readonly FileStream _input;
    private readonly FileStream _output;
    private readonly RegisteredWaitHandle _wait;
    private readonly Action<string> _onOutput;
    private int _disposed;

    /// `environment` is a TerminalLaunch.EnvironmentBlock. `onExit` gets the exit code.
    public PseudoConsole(string commandLine, string environment, string workingDirectory, short cols, short rows,
        Action<string> onOutput, Action<int> onExit)
    {
        _onOutput = onOutput;
        if (!CreatePipe(out var inRead, out var inWrite, IntPtr.Zero, 0)) throw new Win32Exception();
        if (!CreatePipe(out var outRead, out var outWrite, IntPtr.Zero, 0)) throw new Win32Exception();
        var hr = CreatePseudoConsole(new Coord(cols, rows), inRead, outWrite, 0, out _hpc);
        // The pseudo console holds its own copies of these ends.
        inRead.Dispose();
        outWrite.Dispose();
        if (hr != 0) throw Marshal.GetExceptionForHR(hr)!;
        _input = new FileStream(inWrite, FileAccess.Write, 1);
        _output = new FileStream(outRead, FileAccess.Read, 1);

        var size = IntPtr.Zero;
        InitializeProcThreadAttributeList(IntPtr.Zero, 1, 0, ref size);
        var attrs = Marshal.AllocHGlobal(size);
        var env = Marshal.StringToHGlobalUni(environment);
        try
        {
            if (!InitializeProcThreadAttributeList(attrs, 1, 0, ref size)) throw new Win32Exception();
            if (!UpdateProcThreadAttribute(attrs, 0, ProcThreadAttributePseudoConsole, _hpc, IntPtr.Size, IntPtr.Zero, IntPtr.Zero))
                throw new Win32Exception();
            var si = new StartupInfoEx { StartupInfo = { cb = Marshal.SizeOf<StartupInfoEx>() }, lpAttributeList = attrs };
            if (!CreateProcessW(null, new StringBuilder(commandLine), IntPtr.Zero, IntPtr.Zero, false,
                    ExtendedStartupInfoPresent | CreateUnicodeEnvironment, env, workingDirectory, ref si, out var pi))
                throw new Win32Exception();
            CloseHandle(pi.hThread);
            _process = new SafeProcessHandle(pi.hProcess, ownsHandle: true);
        }
        catch
        {
            ClosePseudoConsole(_hpc);
            _input.Dispose();
            _output.Dispose();
            throw;
        }
        finally
        {
            DeleteProcThreadAttributeList(attrs);
            Marshal.FreeHGlobal(attrs);
            Marshal.FreeHGlobal(env);
        }

        _wait = ThreadPool.RegisterWaitForSingleObject(new ProcessWait(_process), (_, _) =>
        {
            try
            {
                GetExitCodeProcess(_process, out var code);
                onExit(code);
            }
            catch (ObjectDisposedException)
            {
                // The tab closed while the process exited.
            }
        }, null, Timeout.Infinite, executeOnlyOnce: true);
        new Thread(ReadLoop) { IsBackground = true, Name = "ConPTY output" }.Start();
    }

    private void ReadLoop()
    {
        var decoder = Encoding.UTF8.GetDecoder(); // keeps a UTF-8 sequence split across reads
        var bytes = new byte[16 * 1024];
        var chars = new char[Encoding.UTF8.GetMaxCharCount(bytes.Length)];
        try
        {
            int n;
            while ((n = _output.Read(bytes, 0, bytes.Length)) > 0)
            {
                var count = decoder.GetChars(bytes, 0, n, chars, 0);
                if (count > 0) _onOutput(new string(chars, 0, count));
            }
        }
        catch (Exception e) when (e is IOException or ObjectDisposedException)
        {
            // Pipe closed: the tab was closed.
        }
    }

    /// Keystrokes and pastes from xterm.js.
    // shortcut: writes on the caller's (UI) thread; a huge paste into a stalled shell can block briefly. Queue it if that shows up.
    public void Write(string text)
    {
        if (Volatile.Read(ref _disposed) != 0) return;
        try
        {
            _input.Write(Encoding.UTF8.GetBytes(text));
            _input.Flush();
        }
        catch (Exception e) when (e is IOException or ObjectDisposedException)
        {
            // The shell exited.
        }
    }

    public void Resize(short cols, short rows)
    {
        if (Volatile.Read(ref _disposed) == 0 && cols > 0 && rows > 0) ResizePseudoConsole(_hpc, new Coord(cols, rows));
    }

    /// Ends the session. Closing the pseudo console ends every process attached to it (ssh, the SSM plugin);
    /// TerminateProcess covers a child that detached. Runs off the UI thread: ClosePseudoConsole can wait for output to drain.
    public void Dispose()
    {
        if (Interlocked.Exchange(ref _disposed, 1) != 0) return;
        _wait.Unregister(null);
        var hpc = _hpc;
        _hpc = IntPtr.Zero;
        Task.Run(() =>
        {
            ClosePseudoConsole(hpc);
            TerminateProcess(_process, 1);
            _process.Dispose();
            _input.Dispose();
            _output.Dispose();
        });
    }

    private sealed class ProcessWait : WaitHandle
    {
        public ProcessWait(SafeProcessHandle process) => SafeWaitHandle = new SafeWaitHandle(process.DangerousGetHandle(), ownsHandle: false);
    }

    private const uint ExtendedStartupInfoPresent = 0x00080000;
    private const uint CreateUnicodeEnvironment = 0x00000400;
    private static readonly IntPtr ProcThreadAttributePseudoConsole = 0x00020016;

    [StructLayout(LayoutKind.Sequential)]
    private readonly struct Coord(short x, short y)
    {
        public readonly short X = x;
        public readonly short Y = y;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct StartupInfo
    {
        public int cb;
        public IntPtr lpReserved, lpDesktop, lpTitle;
        public int dwX, dwY, dwXSize, dwYSize, dwXCountChars, dwYCountChars, dwFillAttribute, dwFlags;
        public short wShowWindow, cbReserved2;
        public IntPtr lpReserved2, hStdInput, hStdOutput, hStdError;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct StartupInfoEx
    {
        public StartupInfo StartupInfo;
        public IntPtr lpAttributeList;
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct ProcessInformation
    {
        public IntPtr hProcess, hThread;
        public int dwProcessId, dwThreadId;
    }

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool CreatePipe(out SafeFileHandle read, out SafeFileHandle write, IntPtr attributes, int size);

    [DllImport("kernel32.dll")]
    private static extern int CreatePseudoConsole(Coord size, SafeFileHandle input, SafeFileHandle output, uint flags, out IntPtr hpc);

    [DllImport("kernel32.dll")]
    private static extern int ResizePseudoConsole(IntPtr hpc, Coord size);

    [DllImport("kernel32.dll")]
    private static extern void ClosePseudoConsole(IntPtr hpc);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool InitializeProcThreadAttributeList(IntPtr list, int count, int flags, ref IntPtr size);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool UpdateProcThreadAttribute(IntPtr list, uint flags, IntPtr attribute, IntPtr value, IntPtr size,
        IntPtr previous, IntPtr returnSize);

    [DllImport("kernel32.dll")]
    private static extern void DeleteProcThreadAttributeList(IntPtr list);

    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    private static extern bool CreateProcessW(string? application, StringBuilder commandLine, IntPtr processAttributes,
        IntPtr threadAttributes, bool inheritHandles, uint flags, IntPtr environment, string? currentDirectory,
        ref StartupInfoEx startupInfo, out ProcessInformation processInformation);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool GetExitCodeProcess(SafeProcessHandle process, out int exitCode);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool TerminateProcess(SafeProcessHandle process, int exitCode);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool CloseHandle(IntPtr handle);
}
