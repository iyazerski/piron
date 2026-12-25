//! The desktop owns the engine's stdio. Pi extensions connect separately over
//! an owner-only local pipe, never a TCP listener.
use std::io;
use std::sync::LazyLock;

use anyhow::Result;
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;

use crate::engine::Engine;

pub(crate) static PIPE: LazyLock<String> =
    LazyLock::new(|| format!(r"\\.\pipe\piron-{}", uuid::Uuid::new_v4()));

fn listen(first: bool) -> io::Result<NamedPipeServer> {
    let mut security = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        ..Default::default()
    };
    // SAFETY: the descriptor string is NUL-terminated and the output pointer is valid.
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            windows_sys::w!("D:P(A;;GA;;;OW)"),
            SDDL_REVISION_1,
            &mut security.lpSecurityDescriptor,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: CreateNamedPipe copies the security descriptor before returning.
    unsafe {
        let pipe = ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(&*PIPE, (&raw mut security).cast());
        LocalFree(security.lpSecurityDescriptor);
        pipe
    }
}

pub async fn serve_stdio(engine: Engine) -> Result<()> {
    use tokio::io::AsyncWriteExt;

    let mut listener = listen(true)?;
    let mut output = tokio::io::stdout();
    output.write_all(b"\n").await?;
    output.flush().await?;
    let desktop = super::connection(engine.clone(), tokio::io::stdin(), output);
    tokio::pin!(desktop);
    loop {
        tokio::select! {
            () = &mut desktop => return Ok(()),
            result = listener.connect() => result?,
        }
        // Keep a listening instance open while serving the previous client.
        let connected = std::mem::replace(&mut listener, listen(false)?);
        let (read, write) = tokio::io::split(connected);
        tokio::spawn(super::connection(engine.clone(), read, write));
    }
}
