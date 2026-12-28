mod support;

use std::os::unix::process::ExitStatusExt;
use std::sync::Arc;
use std::time::Duration;

use piron_pi::{Options, Pi, Session};

#[tokio::test]
async fn stop_can_terminate_a_suspended_pi_even_during_a_large_write() {
    let dir = tempfile::tempdir().unwrap();
    let options = Options {
        program: support::pi(dir.path()),
        cwd: dir.path().to_owned(),
        session: Session::None,
        extensions: Vec::new(),
        extension_config: Default::default(),
        no_mcp: true,
    };
    let (pi, _events) = Pi::start(&options).unwrap();
    let pi = Arc::new(pi);
    assert_eq!(
        pi.composer().await.unwrap().model.as_deref(),
        Some("faux/deep")
    );
    assert!(
        std::process::Command::new("kill")
            .arg("-STOP")
            .arg(pi.pid().to_string())
            .status()
            .unwrap()
            .success()
    );
    let (writing, started) = tokio::sync::oneshot::channel();
    let writer = {
        let pi = pi.clone();
        tokio::spawn(async move {
            pi.prompt(&"x".repeat(1 << 20), vec![], || {
                writing.send(()).unwrap();
                Ok(())
            })
            .await
        })
    };
    started.await.unwrap();
    let status = tokio::time::timeout(Duration::from_secs(3), pi.stop(Duration::from_millis(150)))
        .await
        .expect("stop hung on blocked stdin")
        .unwrap();
    assert_eq!(
        status.signal(),
        Some(nix::sys::signal::Signal::SIGKILL as i32)
    );
    assert!(writer.await.unwrap().is_err());
}
