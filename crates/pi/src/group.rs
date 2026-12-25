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
            job: job(&child)?,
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

#[cfg(windows)]
fn job(child: &Child) -> io::Result<std::os::windows::io::OwnedHandle> {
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
