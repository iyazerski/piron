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
pub fn job(child: &Child) -> io::Result<win32job::Job> {
    use win32job::{ExtendedLimitInfo, Job};

    let job = Job::create_with_limit_info(ExtendedLimitInfo::new().limit_kill_on_job_close())
        .map_err(io::Error::other)?;
    let handle = child.raw_handle().expect("new child has a handle");
    job.assign_process(handle as isize)
        .map_err(io::Error::other)?;
    Ok(job)
}
