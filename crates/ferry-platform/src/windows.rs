use crate::{BinaryKind, Platform, ProcessInfo, SafeCommand, SupervisedChild, TerminalKind};
use std::io;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use windows::Win32::Foundation::{CloseHandle, HANDLE, NO_ERROR};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows::Win32::Networking::WinSock::AF_INET;
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
    TerminateJobObject,
};
use windows::Win32::System::Threading::{
    CREATE_NEW_CONSOLE, CREATE_NO_WINDOW, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_TERMINATE, QueryFullProcessImageNameW, TerminateProcess,
};
use windows::core::PWSTR;

pub struct Windows;

/// Owned Job Object handle. Closing it kills every process in the job (KILL_ON_JOB_CLOSE),
/// so children die with Ferry even if Ferry crashes.
pub(crate) struct Job(HANDLE);

// SAFETY: a kernel handle is just an opaque value; Job Object APIs are thread-safe.
unsafe impl Send for Job {}
// SAFETY: as above, no interior state on the Rust side.
unsafe impl Sync for Job {}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: self.0 is a valid handle we own and close exactly once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn win_err(e: windows::core::Error) -> io::Error {
    io::Error::other(e)
}

impl Job {
    fn new() -> io::Result<Self> {
        // SAFETY: no security attributes and no name; returns an owned handle or an error.
        let job = Job(unsafe { CreateJobObjectW(None, None) }.map_err(win_err)?);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: info is a live, correctly sized struct for this info class.
        unsafe {
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        }
        .map_err(win_err)?;
        Ok(job)
    }
}

impl Platform for Windows {
    fn data_dir(&self) -> PathBuf {
        if let Some(dir) = crate::data_dir_override() {
            return dir;
        }
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_default()
            .join("Ferry")
    }

    fn find_binary(&self, kind: BinaryKind) -> Option<PathBuf> {
        // Absolute paths only; never search the current directory (binary planting).
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        let path = match kind {
            BinaryKind::Ssh => env("SystemRoot")?.join(r"System32\OpenSSH\ssh.exe"),
            BinaryKind::SessionManagerPlugin => {
                env("ProgramFiles")?.join(r"Amazon\SessionManagerPlugin\bin\session-manager-plugin.exe")
            }
            BinaryKind::AwsCli => env("ProgramFiles")?.join(r"Amazon\AWSCLIV2\aws.exe"),
        };
        path.is_file().then_some(path)
    }

    fn spawn_supervised(&self, cmd: SafeCommand) -> io::Result<SupervisedChild> {
        let job = Job::new()?;
        let mut child = cmd.to_command()?.creation_flags(CREATE_NO_WINDOW.0).spawn()?;
        // shortcut: the child can fork before it is assigned; spawn suspended if that ever matters.
        // SAFETY: both handles are valid for the duration of the call.
        let assigned = unsafe { AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle())) };
        if let Err(e) = assigned {
            let _ = child.kill();
            let _ = child.wait();
            return Err(win_err(e));
        }
        Ok(SupervisedChild {
            pid: child.id(),
            child: Mutex::new(child),
            job,
        })
    }

    fn kill_tree(&self, child: &SupervisedChild) -> io::Result<()> {
        // SAFETY: the job handle is owned by `child` and still open.
        unsafe { TerminateJobObject(child.job.0, 1) }.map_err(win_err)?;
        let _ = child.child.lock().unwrap_or_else(|e| e.into_inner()).wait();
        Ok(())
    }

    fn port_owner(&self, port: u16) -> Option<ProcessInfo> {
        let mut size = 0u32;
        // SAFETY: a null buffer with size 0 only asks for the required size.
        unsafe {
            GetExtendedTcpTable(
                None,
                &mut size,
                false,
                AF_INET.0 as u32,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        // u32 buffer keeps the table 4-byte aligned.
        let mut buf = vec![0u32; (size as usize).div_ceil(4) + 1];
        size = (buf.len() * 4) as u32;
        // SAFETY: buf is writable for `size` bytes.
        let rc = unsafe {
            GetExtendedTcpTable(
                Some(buf.as_mut_ptr().cast()),
                &mut size,
                false,
                AF_INET.0 as u32,
                TCP_TABLE_OWNER_PID_LISTENER,
                0,
            )
        };
        if rc != NO_ERROR.0 {
            return None;
        }
        let table = buf.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>();
        // SAFETY: the call succeeded, so the buffer holds dwNumEntries rows after the count.
        let rows: &[MIB_TCPROW_OWNER_PID] = unsafe {
            std::slice::from_raw_parts((&raw const (*table).table).cast(), (*table).dwNumEntries as usize)
        };
        // dwLocalPort is in network byte order in the low 16 bits.
        let row = rows.iter().find(|r| u16::from_be(r.dwLocalPort as u16) == port)?;
        Some(ProcessInfo {
            pid: row.dwOwningPid,
            name: image_name(row.dwOwningPid).unwrap_or_default(),
        })
    }

    fn open_terminal(&self, term: TerminalKind, args: &[String]) -> io::Result<()> {
        let (ferry, id, rest) = crate::connect_argv(args)?;
        match term {
            TerminalKind::WindowsTerminal => {
                let wt = wt_path().ok_or(io::ErrorKind::NotFound)?;
                Command::new(wt)
                    .args(wt_args(&ferry.to_string_lossy(), id, rest))
                    .spawn()?;
            }
            TerminalKind::Console => {
                Command::new(ferry)
                    .args(rest)
                    .creation_flags(CREATE_NEW_CONSOLE.0)
                    .spawn()?;
            }
            _ => return Err(io::ErrorKind::Unsupported.into()),
        }
        Ok(())
    }

    fn process_name(&self, pid: u32) -> Option<String> {
        image_name(pid)
    }

    fn kill_pid(&self, pid: u32) {
        // shortcut: Windows has no graceful terminate for console-less children; Job Objects make orphans rare.
        // SAFETY: OpenProcess returns an owned handle or an error.
        let Ok(h) = (unsafe { OpenProcess(PROCESS_TERMINATE, false, pid) }) else {
            return;
        };
        // SAFETY: h is a valid handle with PROCESS_TERMINATE access, closed once below.
        let _ = unsafe { TerminateProcess(h, 1) };
        // SAFETY: h is owned here and closed once.
        let _ = unsafe { CloseHandle(h) };
    }

    fn installed_terminals(&self) -> Vec<TerminalKind> {
        let mut v = Vec::new();
        if wt_path().is_some() {
            v.push(TerminalKind::WindowsTerminal);
        }
        v.push(TerminalKind::Console);
        v
    }
}

/// The Store app execution alias; absolute so the current directory is never searched.
fn wt_path() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"Microsoft\WindowsApps\wt.exe");
    p.exists().then_some(p)
}

fn wt_args(ferry: &str, id: &str, rest: &[String]) -> Vec<String> {
    ["new-tab", "--title", id, "--", ferry]
        .map(String::from)
        .into_iter()
        .chain(rest.iter().cloned())
        .collect()
}

fn image_name(pid: u32) -> Option<String> {
    // SAFETY: OpenProcess returns an owned handle or an error.
    let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: buf is writable for `len` u16s; h is valid until closed below.
    let ok = unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len) };
    // SAFETY: h is owned here and closed once.
    let _ = unsafe { CloseHandle(h) };
    ok.ok()?;
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    Some(path.rsplit('\\').next().unwrap_or(&path).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wt_argv() {
        assert_eq!(
            wt_args(
                r"C:\Ferry\ferry.exe",
                "ssh:prod",
                &["connect".into(), "ssh:prod".into()]
            ),
            [
                "new-tab",
                "--title",
                "ssh:prod",
                "--",
                r"C:\Ferry\ferry.exe",
                "connect",
                "ssh:prod"
            ]
        );
    }

    #[test]
    fn kill_tree_kills_job() {
        let p = Windows;
        let sys = std::env::var("SystemRoot").unwrap();
        let child = p
            .spawn_supervised(SafeCommand::new(
                format!(r"{sys}\System32\ping.exe"),
                ["-n", "30", "127.0.0.1"],
            ))
            .unwrap();
        p.kill_tree(&child).unwrap();
        assert!(child.try_wait().unwrap().is_some());
    }

    #[test]
    fn port_owner_finds_listener() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let info = Windows.port_owner(l.local_addr().unwrap().port()).unwrap();
        assert_eq!(info.pid, std::process::id());
    }
}
