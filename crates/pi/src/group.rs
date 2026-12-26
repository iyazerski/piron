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
            job: piron_process::windows::job(&child)?,
        };
        Ok((child, group))
    }

    pub fn kill(&self) {
        #[cfg(unix)]
        crate::kill_group(self.pid);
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
