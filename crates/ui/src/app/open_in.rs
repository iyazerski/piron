use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;

use rune::{Image, ImageCache, Tx};
use tokio::process::Command;

use super::{ChatPage, Overlay, State};

pub struct ProjectApp {
    pub name: &'static str,
    pub icon: Option<Image>,
    executable: Option<PathBuf>,
}

impl ProjectApp {
    pub(super) fn files() -> Self {
        let name = if cfg!(target_os = "macos") {
            "Finder"
        } else if cfg!(windows) {
            "Explorer"
        } else {
            "File Manager"
        };
        Self {
            name,
            icon: None,
            executable: None,
        }
    }

    pub(super) fn editor(name: &'static str, path: PathBuf, icon: Option<Image>) -> Self {
        Self {
            name,
            icon,
            executable: Some(path),
        }
    }

    #[cfg(target_os = "macos")]
    fn installed(images: &ImageCache) -> Vec<Self> {
        use objc2_app_kit::NSWorkspace;
        use objc2_foundation::NSString;

        // Launch Services also finds apps outside /Applications and without a CLI.
        let workspace = NSWorkspace::sharedWorkspace();
        let locate = |bundle: &str| {
            workspace
                .URLForApplicationWithBundleIdentifier(&NSString::from_str(bundle))?
                .to_file_path()
        };
        let mut files = Self::files();
        files.icon = locate("com.apple.finder").and_then(|path| app_icon(images, &path));
        let mut apps = vec![files];
        for (name, bundle) in [("VS Code", "com.microsoft.VSCode"), ("Zed", "dev.zed.Zed")] {
            if let Some(path) = locate(bundle) {
                let icon = app_icon(images, &path);
                apps.push(Self::editor(name, path, icon));
            }
        }
        apps
    }

    #[cfg(windows)]
    fn installed(images: &ImageCache) -> Vec<Self> {
        use std::env::var_os;

        let mut files = Self::files();
        files.icon = var_os("SystemRoot")
            .and_then(|dir| app_icon(images, &PathBuf::from(dir).join("explorer.exe")));
        let mut apps = vec![files];
        apps.extend(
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
                let icon = app_icon(images, &executable);
                Some(Self::editor(name, executable, icon))
            }),
        );
        apps
    }

    #[cfg(target_os = "linux")]
    fn installed(images: &ImageCache) -> Vec<Self> {
        let theme = freedesktop_icons::default_theme_gtk();
        let icon = |names: &[&str]| {
            names
                .iter()
                .find_map(|name| {
                    freedesktop_icons::lookup(name)
                        .with_theme(theme.as_deref().unwrap_or("Adwaita"))
                        .with_size(48)
                        .find()
                })
                .map(|path| images.file(path, 24.0, 2.0))
        };
        let mut files = Self::files();
        files.icon = icon(&["system-file-manager", "folder"]);
        let mut apps = vec![files];
        let code = which::which_global("code").ok();
        let zed = which::which_global("zed")
            .or_else(|_| which::which_global("zeditor"))
            .ok()
            .or_else(|| which::which(std::env::home_dir()?.join(".local/bin/zed")).ok());
        if let Some(path) = code {
            apps.push(Self::editor(
                "VS Code",
                path,
                icon(&["code", "visual-studio-code"]),
            ));
        }
        if let Some(path) = zed {
            // Zed's installer uses an absolute icon path outside the desktop theme.
            let logo = icon(&["zed", "dev.zed.Zed"]).or_else(|| {
                let file = std::env::home_dir()?
                    .join(".local/zed.app/share/icons/hicolor/512x512/apps/zed.png");
                file.is_file()
                    .then(|| images.file_resized(file, [24.0; 2], 2.0, rune::SurfaceFit::Fit))
            });
            apps.push(Self::editor("Zed", path, logo));
        }
        apps
    }

    fn command(&self) -> Option<Command> {
        let path = self.executable.as_ref()?;
        #[cfg(target_os = "macos")]
        {
            let mut command = Command::new("/usr/bin/open");
            command.arg("-a").arg(path);
            Some(command)
        }
        #[cfg(not(target_os = "macos"))]
        Some(Command::new(path))
    }
}

#[cfg(target_os = "macos")]
fn app_icon(images: &ImageCache, path: &std::path::Path) -> Option<Image> {
    use objc2::AnyThread;
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSWorkspace};
    use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};

    let icon = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(path.to_str()?));
    let mut rect = NSRect::new(NSPoint::ZERO, NSSize::new(48.0, 48.0));
    // SAFETY: AppKit may update the local rect. No context or hints are supplied.
    let cg = unsafe { icon.CGImageForProposedRect_context_hints(&mut rect, None, None) }?;
    let bitmap = NSBitmapImageRep::initWithCGImage(NSBitmapImageRep::alloc(), &cg);
    // SAFETY: The empty dictionary requests default PNG settings and has no typed entries.
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(images.load(png.to_vec()))
}

#[cfg(windows)]
fn app_icon(images: &ImageCache, path: &std::path::Path) -> Option<Image> {
    use windows_icons::{IconSize, get_icon_by_path_with_size};
    let icon = get_icon_by_path_with_size(path, IconSize::Medium).ok()?;
    Some(images.rgba(icon.width(), icon.height(), icon.into_raw()))
}

impl State {
    pub fn setup_images(&mut self, images: ImageCache) {
        let images = Arc::new(images);
        self.images = Some(images.clone());
        self.api.run(
            move |_| {
                tokio::task::spawn_blocking(move || {
                    #[cfg(target_os = "macos")]
                    return objc2::rc::autoreleasepool(|_| ProjectApp::installed(&images));
                    #[cfg(not(target_os = "macos"))]
                    ProjectApp::installed(&images)
                })
            },
            |s, result, _| {
                if let Ok(apps) = result {
                    s.project_apps = apps;
                }
            },
        );
    }

    pub fn preferred_project_app(&self) -> &ProjectApp {
        let prefs = self.prefs.borrow();
        self.project_apps
            .iter()
            .find(|app| Some(app.name) == prefs.open_project_with.as_deref())
            .or_else(|| {
                self.project_apps
                    .iter()
                    .find(|app| app.executable.is_some())
            })
            .unwrap_or(&self.project_apps[0])
    }

    pub fn toggle_open_in(&mut self) {
        if let Some(page) = self.chat_mut() {
            page.overlay = match page.overlay {
                Overlay::OpenIn => Overlay::Closed,
                _ => Overlay::OpenIn,
            };
        }
    }

    pub fn open_project(&mut self, name: &str, _tx: &mut Tx) {
        let Some(app) = self.project_apps.iter().find(|app| app.name == name) else {
            return;
        };
        let Some(project) = self.chat().and_then(ChatPage::project) else {
            return;
        };
        if self.prefs.borrow().open_project_with.as_deref() != Some(name) {
            self.prefs.borrow_mut().open_project_with = Some(name.to_owned());
            self.save_prefs();
        }
        let command = app.command();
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
