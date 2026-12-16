use std::path::PathBuf;
use std::process::Stdio;

use rune::Tx;
use tokio::process::Command;

use super::{ChatPage, Overlay, State};

#[derive(Clone, PartialEq, Eq)]
pub struct Editor {
    pub name: &'static str,
    #[cfg(target_os = "macos")]
    bundle: &'static str,
    #[cfg(not(target_os = "macos"))]
    executable: PathBuf,
}

impl Editor {
    #[cfg(target_os = "macos")]
    fn installed() -> Vec<Self> {
        use objc2_app_kit::NSWorkspace;
        use objc2_foundation::NSString;

        // GUI installs don't need a command-line launcher on PATH.
        let workspace = NSWorkspace::sharedWorkspace();
        [("VS Code", "com.microsoft.VSCode"), ("Zed", "dev.zed.Zed")]
            .into_iter()
            .filter_map(|(name, bundle)| {
                workspace.URLForApplicationWithBundleIdentifier(&NSString::from_str(bundle))?;
                Some(Self { name, bundle })
            })
            .collect()
    }

    #[cfg(windows)]
    fn installed() -> Vec<Self> {
        use std::env::var_os;

        [
            ("VS Code", "Microsoft VS Code", "Code.exe"),
            ("Zed", "Zed", "Zed.exe"),
        ]
        .into_iter()
        .filter_map(|(name, dir, exe)| {
            let executable = [
                var_os("LOCALAPPDATA").map(|p| PathBuf::from(p).join("Programs")),
                var_os("ProgramFiles").map(PathBuf::from),
                var_os("ProgramFiles(x86)").map(PathBuf::from),
            ]
            .into_iter()
            .flatten()
            .map(|root| root.join(dir).join(exe))
            .find(|path| path.is_file())
            .or_else(|| which::which_global(exe).ok())
            .or_else(|| {
                // VS Code puts bin/code.cmd on PATH. Launch the exe, not a shell.
                let launcher =
                    which::which_global(PathBuf::from(exe).with_extension("cmd")).ok()?;
                let program = launcher.parent()?.parent()?.join(exe);
                program.is_file().then_some(program)
            })?;
            Some(Self { name, executable })
        })
        .collect()
    }

    #[cfg(not(any(windows, target_os = "macos")))]
    fn installed() -> Vec<Self> {
        let code = which::which_global("code").ok();
        let zed = which::which_global("zed")
            .or_else(|_| which::which_global("zeditor"))
            .ok()
            .or_else(|| which::which(std::env::home_dir()?.join(".local/bin/zed")).ok());
        [("VS Code", code), ("Zed", zed)]
            .into_iter()
            .filter_map(|(name, path)| {
                Some(Self {
                    name,
                    executable: path?,
                })
            })
            .collect()
    }

    fn command(&self) -> Command {
        #[cfg(target_os = "macos")]
        {
            let mut command = Command::new("/usr/bin/open");
            command.args(["-b", self.bundle]);
            command
        }
        #[cfg(not(target_os = "macos"))]
        Command::new(&self.executable)
    }
}

impl State {
    pub fn toggle_open_in(&mut self) {
        if let Some(page) = self.chat_mut() {
            page.overlay = match page.overlay {
                Overlay::OpenIn(_) => Overlay::Closed,
                _ => Overlay::OpenIn(Editor::installed()),
            };
        }
    }

    pub fn open_project(&mut self, editor: Option<&Editor>, _tx: &mut Tx) {
        let Some(project) = self.chat().and_then(ChatPage::project) else {
            return;
        };
        let command = editor.map(Editor::command);
        #[cfg(not(windows))]
        self.open_folder(PathBuf::from(&project.path), command, _tx);
        #[cfg(windows)]
        {
            let path = project.path.clone();
            self.api.run(
                move |_| async move { crate::wsl::windows_folder(&path).await },
                move |s, result, tx| match result {
                    Ok(path) => s.open_folder(path, command, tx),
                    Err(e) => s.fail("Couldn't open the project", e.to_string()),
                },
            );
        }
    }

    fn open_folder(&mut self, path: PathBuf, command: Option<Command>, tx: &mut Tx) {
        #[cfg(not(windows))]
        if !path.is_absolute() || !path.is_dir() {
            self.fail(
                "Couldn't open the project",
                format!("Folder not found: {}", path.display()),
            );
            return;
        }
        let Some(mut command) = command else {
            self.open_path(path, tx);
            return;
        };
        command
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        self.api.run(
            move |_| async move { command.status().await },
            |s, result, _| match result {
                Ok(status) if status.success() => {}
                Ok(status) => s.fail("Couldn't open the project", status.to_string()),
                Err(e) => s.fail("Couldn't open the project", e.to_string()),
            },
        );
    }
}
