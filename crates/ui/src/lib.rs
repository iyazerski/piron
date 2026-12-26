mod api;
mod app;
mod client;
mod data;
mod dictation;
mod labels;
mod log;
mod markup;
mod mentions;
#[cfg(target_os = "macos")]
mod menu;
mod paths;
mod prefs;
mod setup;
mod update;
mod view;
#[cfg(windows)]
mod wsl;

#[cfg(windows)]
static ENVIRONMENT: std::sync::OnceLock<prefs::Environment> = std::sync::OnceLock::new();

#[cfg(windows)]
fn native_windows() -> bool {
    ENVIRONMENT.get().copied().unwrap_or_default() == prefs::Environment::Windows
}

fn supports_computer_use() -> bool {
    #[cfg(windows)]
    return native_windows();
    #[cfg(not(windows))]
    cfg!(target_os = "macos")
}

use std::cell::{Cell, OnceCell, RefCell};
#[cfg(not(windows))]
use std::fs::File;
use std::path::PathBuf;
use std::rc::Rc;

#[cfg(not(windows))]
use anyhow::bail;
use anyhow::{Context, Result};
use rune::{App, AppSpec, Chrome, ColorScheme, RunOptions, WindowOptions, WindowSpec};

use self::api::{Api, Shared};
use self::app::{State, Window};
use self::prefs::{Frame, Prefs};
use self::view::{CORNER, on_key, view};

/// NSWindow collection behavior: on every Space, and over full-screen apps.
const ALL_SPACES: usize = 1 << 0;
const FULL_SCREEN_AUXILIARY: usize = 1 << 8;
/// NSFloatingWindowLevel: above normal windows, under menus.
const FLOATING: isize = 3;
const SIZE: (f32, f32) = (420.0, 620.0);
const MIN_SIZE: (f32, f32) = (340.0, 420.0);
const MAIN_SIZE: (f32, f32) = (1120.0, 760.0);
const MAIN_MIN_SIZE: (f32, f32) = (720.0, 480.0);

fn bottom_right(displays: &[rune::Display]) -> Option<(i32, i32)> {
    let display = displays.iter().find(|d| d.primary).or(displays.first())?;
    let px = |points: f32| (f64::from(points) * display.scale).round() as i32;
    let (origin, size) = display.work_area();
    let right = origin.0 + i32::try_from(size.0).ok()?;
    let bottom = origin.1 + i32::try_from(size.1).ok()?;
    Some((right - px(SIZE.0), bottom - px(SIZE.1)))
}

fn saved_frame(prefs: &Prefs, displays: &[rune::Display]) -> Option<Frame> {
    let frame = prefs.main_frame?;
    let (x, y) = frame.position;
    let shown = displays.iter().any(|d| {
        let (w, h) = (i64::from(d.size.0), i64::from(d.size.1));
        let (left, top) = (i64::from(d.position.0), i64::from(d.position.1));
        (left..left + w).contains(&i64::from(x)) && (top..top + h).contains(&i64::from(y))
    });
    shown.then_some(frame)
}

pub use client::EngineStart;
#[cfg(target_os = "macos")]
pub use setup::is_ephemeral_bundle;

pub const VERSION: &str = match option_env!("PIRON_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

/// Distinguishes Store-packaged launches from unpackaged Windows dev builds
/// so notifications adopt the manifest identity instead of registering one.
#[cfg(windows)]
fn is_msix() -> bool {
    use windows_sys::Win32::Foundation::APPMODEL_ERROR_NO_PACKAGE;
    use windows_sys::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;

    static PACKAGED: std::sync::LazyLock<bool> = std::sync::LazyLock::new(|| {
        let mut len = 0;
        // SAFETY: A zero-length query takes a writable length and a null buffer.
        let status = unsafe { GetCurrentPackageFullName(&mut len, std::ptr::null_mut()) };
        status != APPMODEL_ERROR_NO_PACKAGE
    });
    *PACKAGED
}

pub struct Opts {
    pub state_dir: PathBuf,
    pub hidden: bool,
    pub start_engine: Option<EngineStart>,
}

pub fn run(opts: Opts) -> Result<()> {
    std::fs::create_dir_all(&opts.state_dir)
        .with_context(|| format!("creating {}", opts.state_dir.display()))?;
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let folder = opts
            .state_dir
            .canonicalize()
            .context("resolving the state folder")?;
        let bytes: Vec<u8> = folder
            .as_os_str()
            .encode_wide()
            .flat_map(u16::to_le_bytes)
            .collect();
        let hash = ring::digest::digest(&ring::digest::SHA256, &bytes);
        let suffix: String = hash
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        // Separate state folders must keep separate instances, including development builds.
        if !rune::single_instance(&format!("dev.iyazerski.piron.{suffix}")) {
            return Ok(());
        }
    }
    // macOS forwards launches through LaunchServices; Windows forwards them above.
    #[cfg(not(windows))]
    let lock = {
        let path = opts.state_dir.join("app.lock");
        let lock = File::create(&path).with_context(|| format!("opening {}", path.display()))?;
        match lock.try_lock() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => bail!("Piron is already running"),
            Err(std::fs::TryLockError::Error(e)) => {
                return Err(e).with_context(|| format!("locking {}", path.display()));
            }
        }
        lock
    };
    // After the instance check, so a forwarded launch doesn't rotate the running app's log.
    log::start(&opts.state_dir);
    #[cfg(target_os = "linux")]
    {
        rune::set_app_id("dev.iyazerski.piron");
        if let Err(error) = rune_notify::register(
            &rune_notify::Identity::new("dev.iyazerski.piron", "Piron")
                .icon_name("dev.iyazerski.piron"),
        ) {
            eprintln!("registering notifications: {error}");
        }
    }
    #[cfg(windows)]
    {
        rune::set_app_icon_resource(1);
        // MSIX registers the package family name and manifest Application Id.
        let result = if is_msix() {
            rune_notify::adopt(&rune_notify::Identity::new(
                "IharYazerski.Piron_h496h4mcj25rc!Piron",
                "Piron",
            ))
        } else {
            rune_notify::register(&rune_notify::Identity::new("dev.iyazerski.piron", "Piron"))
        };
        if let Err(error) = result {
            eprintln!("registering notifications: {error}");
        }
    }
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .context("starting the runtime")?;
    let link = client::Link::new(&opts.state_dir).context("finding the engine")?;
    let prefs_path = opts.state_dir.join("ui.json");
    let (mut prefs, existed) = Prefs::load(&prefs_path);
    let previous_version = prefs.last_version.clone();
    let updated_notice = prefs
        .note_launch_version(VERSION, existed)
        .then(|| VERSION.to_owned());
    let onboarding_changed = prefs.note_onboarding_default(existed);
    #[cfg(windows)]
    let onboarding_changed = {
        let migrated =
            prefs.migrate_environment(existed, opts.state_dir.join("native/index.json").is_file());
        if let Some(environment) = prefs.environment {
            let _ = ENVIRONMENT.set(environment);
        }
        onboarding_changed || migrated
    };
    if (prefs.last_version != previous_version || onboarding_changed)
        && let Err(e) = piron_json_file::save_compact(&prefs_path, &prefs)
    {
        eprintln!("{e:#}");
    }
    let prefs = Rc::new(RefCell::new(prefs));
    let shared = Shared::start(
        rt.handle().clone(),
        link,
        prefs_path,
        opts.start_engine,
        cfg!(not(target_os = "macos")),
    );
    let hotkey = Rc::new(Cell::new(None));
    let expand_tools = Rc::new(Cell::new(true));
    let main_window = Rc::new(OnceCell::new());
    let last_prefs = prefs.clone();

    let app = |size, min_size| {
        App::new(AppSpec {
            min_size: Some(min_size),
            fonts: rune_theme_opencode::FONTS,
            families: rune_theme_opencode::FAMILIES,
            on_key: Some(on_key),
            poll: Some(State::poll_reveal),
            setup: Some(|s, waker| s.setup_images(rune::ImageCache::new(waker))),
            ..AppSpec::new(
                "Piron",
                size,
                || unreachable!("init() below builds the state"),
                view,
            )
        })
        .windowless()
        .color_scheme(ColorScheme::Dark)
        // Pace streaming and tool transitions together, but let user input run at display rate.
        .ambient_fps(30.0)
        .reveal_fps(30.0)
        .on_focus(|s, focused, _| {
            if !focused {
                s.popup_menu = None;
            }
            #[cfg(windows)]
            if focused && s.settings_page().is_some_and(|page| page.startup.is_some()) {
                s.refresh_startup();
            }
        })
        .on_popup_menu(|s, req, _| s.popup_menu = Some(req))
    };
    // Keep the quick window out of screenshots and screen sharing during calls.
    let quick = app(SIZE, MIN_SIZE).exclude_from_capture(true);
    let main = app(MAIN_SIZE, MAIN_MIN_SIZE);
    // The menu bar shows the items of the app whose window last took focus.
    #[cfg(target_os = "macos")]
    let (quick, main) = {
        let shortcut = prefs
            .borrow()
            .shortcut
            .as_deref()
            .and_then(|s| s.parse().ok());
        (
            menu::items(Window::Quick, None)
                .into_iter()
                .fold(quick.standard_menus(), App::menu_item),
            menu::items(Window::Main, shortcut)
                .into_iter()
                .fold(main.standard_menus(), App::menu_item),
        )
    };
    let (quick_handle, main_handle) = (quick.handle(), main.handle());
    // Piron has only a dark look; setting it app-wide also themes native surfaces, menus,
    // dialogs, and Windows/Linux chrome under a light system.
    main_handle.set_color_scheme(ColorScheme::Dark);
    let _job_notices = shared.job_notices(&main_handle);
    let dock = main_handle.clone();
    quick_handle.update(|s, _| s.register_saved_shortcut());
    if !opts.hidden {
        main_handle.update(|s, _| s.open());
    }
    #[cfg(windows)]
    if opts.hidden && !native_windows() {
        // The WSL bridge needs a selected distribution even before a window is shown.
        main_handle.update(|s, _| s.check_setup_on_open());
    }
    let quick = {
        let (shared, prefs, hotkey) = (shared.clone(), prefs.clone(), hotkey.clone());
        let expand_tools = expand_tools.clone();
        let updated_notice = updated_notice.clone();
        let (me, peer) = (quick_handle, main_handle.clone());
        quick
            .init(move || {
                let api = Api::start(&shared, me, peer);
                let mut state = State::new(
                    api,
                    Window::Quick,
                    prefs,
                    hotkey,
                    expand_tools,
                    Rc::default(),
                );
                state.updated_notice = updated_notice;
                state
            })
            .on_visibility(|s, shown, _| s.visibility_changed(shown))
    };
    let main = {
        let (peer, handle, prefs) = (quick.handle(), main_window.clone(), prefs.clone());
        main.init(move || {
            let api = Api::start(&shared, main_handle, peer);
            let mut state = State::new(api, Window::Main, prefs, hotkey, expand_tools, handle);
            state.updated_notice = updated_notice;
            state
        })
        .chrome(Chrome {
            full_size_content: true,
            traffic_lights: Some((16.0, 17.0)),
            drag_regions: true,
        })
        .on_visibility(|s, shown, _| {
            // Each later open; `on_ready` below covers the first, which this misses.
            if shown {
                s.api.app().set_dock_icon(true);
            }
            s.visibility_changed(shown)
        })
        .on_close(State::closed)
        .on_quit(|s, _| s.keep_frame())
        .on_reopen(|s, _, _| {
            s.open();
            true
        })
    };
    rune::run_windows_with_args(RunOptions { accessory: true }, [], move |displays| {
        let mut options = WindowOptions::default()
            .transparent(true)
            .borderless(true)
            .always_on_top(true)
            .resizable(true)
            .visible(false)
            .min_size(MIN_SIZE)
            // Keep a normal floating window so clicking the composer activates it.
            .macos(|m| {
                m.level(FLOATING)
                    .collection_behavior(ALL_SPACES | FULL_SCREEN_AUXILIARY)
                    .corner_radius(CORNER)
            });
        options.position = bottom_right(displays);
        let mut saved = saved_frame(&prefs.borrow(), displays);
        let mut main_options = WindowOptions::default()
            .resizable(true)
            .visible(false)
            .min_size(MAIN_MIN_SIZE);
        if let Some(frame) = saved {
            main_options = main_options
                .position(frame.position)
                .physical_size(frame.size);
        }
        vec![
            WindowSpec::from_app("quick", quick).options(options),
            WindowSpec::from_app("main", main)
                .centered()
                .options(main_options)
                .on_ready(move |handle| {
                    // Not before its first frame: an app that becomes regular while its
                    // window orders in gets the window back at a stray, tiny frame.
                    dock.set_dock_icon(true);
                    // AppKit centres a window first shown during launch, wherever it was made.
                    if let Some(frame) = saved.take()
                        && handle
                            .placement()
                            .is_some_and(|at| at.position != frame.position)
                    {
                        handle.set_position(frame.position);
                    }
                    drop(main_window.set(handle.clone()));
                }),
        ]
    });
    // Let pending writes finish so an older snapshot can't replace the final save.
    drop(rt);
    let prefs_path = opts.state_dir.join("ui.json");
    if let Err(e) = piron_json_file::save_compact(&prefs_path, &*last_prefs.borrow()) {
        eprintln!("{e:#}");
    }
    #[cfg(not(windows))]
    drop(lock);
    #[cfg(windows)]
    rune::release_instance();
    Ok(())
}
