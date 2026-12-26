use std::io;
use std::path::PathBuf;
use tokio::process::{Child, Command};

pub fn powershell(script: &str) -> io::Result<Command> {
    let root = std::env::var_os("SystemRoot")
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Can't find Windows PowerShell."))?;
    let mut command =
        Command::new(PathBuf::from(root).join("System32/WindowsPowerShell/v1.0/powershell.exe"));
    command
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .args(["-NoProfile", "-NonInteractive", "-Command", script]);
    Ok(command)
}

/// Refresh the child environment without changing this multithreaded app's PATH.
/// pi's installer may have added Node or portable Git since Piron started.
pub fn tool_path() -> io::Result<std::ffi::OsString> {
    let mut dirs: Vec<_> = std::env::var_os("PATH")
        .iter()
        .flat_map(std::env::split_paths)
        .collect();
    let mut add = |dir: PathBuf| {
        if dir.is_dir() && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    };
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        add(PathBuf::from(local).join("pi-node/current"));
    }
    if let Some(home) = std::env::home_dir() {
        add(home.join(".pi/agent/win-git-bash/cmd"));
    }
    for program_files in ["ProgramFiles", "ProgramFiles(x86)"]
        .into_iter()
        .filter_map(std::env::var_os)
    {
        add(PathBuf::from(program_files).join("Git/cmd"));
    }
    std::env::join_paths(dirs).map_err(io::Error::other)
}

/// Closing the returned handle ends this child and its descendants.
pub fn job(child: &Child) -> io::Result<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::*;

    // SAFETY: null security attributes and name create an unnamed, non-inheritable job.
    let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreateJobObjectW transferred a fresh handle to us.
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let process = child.raw_handle().expect("new child has a handle");
    // SAFETY: both handles and the correctly sized limits buffer live through both calls.
    let ok = unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size_of_val(&limits) as u32,
        ) != 0
            && AssignProcessToJobObject(job.as_raw_handle(), process) != 0
    };
    if !ok {
        return Err(io::Error::last_os_error());
    }
    Ok(job)
}
