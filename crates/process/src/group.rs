use std::io;
use tokio::process::{Child, Command};

/// Own a child tree until its RPC session or background command ends.
#[derive(Debug)]
pub struct Group {
    pub pid: u32,
    #[cfg(windows)]
    job: std::os::windows::io::OwnedHandle,
}

impl Group {
    pub fn spawn(command: &mut Command) -> io::Result<(Child, Self)> {
        #[cfg(unix)]
        command.process_group(0);
        #[cfg(windows)]
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
        let child = command.kill_on_drop(true).spawn()?;
        let pid = child.id().expect("new child has a pid");
        let group = Self {
            pid,
            #[cfg(windows)]
            job: crate::windows::job(&child)?,
        };
        Ok((child, group))
    }

    pub fn kill(&self) {
        #[cfg(unix)]
        kill_group(self.pid);
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            // SAFETY: we own this job handle for the duration of the call.
            unsafe {
                windows_sys::Win32::System::JobObjects::TerminateJobObject(
                    self.job.as_raw_handle(),
                    1,
                );
            }
        }
    }
}

/// Stop the entire child process group, including any tools it started.
#[cfg(unix)]
pub fn kill_group(pid: u32) {
    use nix::sys::signal::{Signal, killpg};
    use nix::unistd::Pid;
    // Group 0 would be our own.
    if let Ok(pid) = i32::try_from(pid)
        && pid > 0
    {
        // The group may be gone already.
        let _ = killpg(Pid::from_raw(pid), Signal::SIGKILL);
    }
}
