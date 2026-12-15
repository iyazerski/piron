use std::path::{Path, PathBuf};

pub fn pi(dir: &Path) -> PathBuf {
    let extensions = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../extensions");
    assert!(
        extensions.join("node_modules/.bin/pi").is_file(),
        "run make extensions first"
    );
    let program = dir.join("pi");
    if !program.exists() {
        std::os::unix::fs::symlink(extensions.join("tests/pi.sh"), &program).unwrap();
        // Pi selects the initial model before async provider discovery can finish.
        std::fs::write(
            dir.join("auth.json"),
            r#"{"faux":{"type":"api_key","key":"offline"}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("settings.json"),
            r#"{"defaultProvider":"faux","defaultModel":"deep","defaultThinkingLevel":"medium"}"#,
        )
        .unwrap();
    }
    program
}
