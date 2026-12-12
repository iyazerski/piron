//! The macOS menu bar and Dock menu. Every item lets the window take its keys first, so
//! `on_key`, fields, and pickers keep their shortcuts, and the menu adds a place to find them.

use rune::{MenuItem, Shortcut, Tx};

use crate::app::{Section, State, Window};

const WEBSITE: &str = "https://iyazerski.github.io/piron/";
const PI_DOCS: &str = "https://docs.pi.dev/";

/// `quick` is the quick window's global shortcut, shown on its item. It works anywhere, so the
/// item never sees that key itself.
pub fn items(window: Window, quick: Option<Shortcut>) -> Vec<MenuItem<State>> {
    let mut items: Vec<MenuItem<State>> = vec![
        MenuItem::about("About Piron", |s, _| {
            s.open_settings_section(Section::About)
        }),
        item("Check for Updates…", |s, _| {
            s.open_settings_section(Section::About);
            s.check_updates();
        }),
        MenuItem::separator(),
        keyed("Settings…", "cmd+comma", |s, _| s.open_settings()),
        keyed("New Chat", "cmd+n", |s, _| s.new_chat()).menu("File"),
        keyed("Open Folder…", "cmd+o", |s, tx| {
            s.new_chat();
            s.new_project(tx);
        })
        .menu("File"),
    ];
    if window == Window::Main {
        items.extend([
            MenuItem::separator().menu("Edit").after("selectAll:"),
            keyed("Search Chats", "cmd+f", |s, _| s.search_chats())
                .menu("Edit")
                .after("selectAll:"),
            keyed("Toggle Sidebar", "cmd+shift+b", |s, _| s.sidebar.toggle()).menu("View"),
            keyed("Back", "cmd+bracketleft", go_back).menu("View"),
            MenuItem::separator().menu("View"),
        ]);
    }
    items.extend([
        keyed("Bigger Text", "cmd+plus", |s, _| s.step_text_size(1)).menu("View"),
        keyed("Smaller Text", "cmd+minus", |s, _| s.step_text_size(-1)).menu("View"),
        keyed("Actual Size", "cmd+0", |s, _| {
            s.set_text_size(Default::default())
        })
        .menu("View"),
        MenuItem::separator()
            .menu("Window")
            .after("arrangeInFront:"),
    ]);
    let other = match window {
        Window::Main => {
            let open = item("Quick Window", open_peer);
            match quick {
                Some(keys) => open.key_equivalent(keys).keys_first(),
                None => open,
            }
        }
        Window::Quick => item("Main Window", open_peer),
    };
    items.extend([
        other.menu("Window").after("arrangeInFront:"),
        item("Report a Bug…", State::report_bug).menu("Help"),
        item("Release Notes", |s, tx| {
            s.open_release_notes(crate::VERSION, tx);
        })
        .menu("Help"),
        item("pi Documentation", |s, tx| s.open_link(PI_DOCS, tx)).menu("Help"),
        item("Piron Website", |s, tx| s.open_link(WEBSITE, tx)).menu("Help"),
    ]);
    if window == Window::Main {
        items.extend([
            item("New Chat", |s, _| {
                s.open();
                s.new_chat();
            })
            .id("dock-new-chat")
            .dock(),
            item("Quick Window", open_peer)
                .id("dock-quick-window")
                .dock(),
        ]);
    }
    items
}

fn go_back(s: &mut State, _: &mut Tx) {
    if s.settings_page().is_some() {
        s.close_settings();
    } else if s.chat().is_some() {
        s.back();
    }
}

fn open_peer(s: &mut State, _: &mut Tx) {
    s.api.peer().update(|s, _| s.open());
}

fn item(title: &str, action: fn(&mut State, &mut Tx)) -> MenuItem<State> {
    MenuItem::new(title, action)
}

fn keyed(title: &str, keys: &str, action: fn(&mut State, &mut Tx)) -> MenuItem<State> {
    let keys = keys
        .parse()
        .unwrap_or_else(|e| panic!("menu shortcut {keys}: {e}"));
    item(title, action).key_equivalent(keys).keys_first()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_shortcuts_defer_to_the_window() {
        let shortcut: Shortcut = "ctrl+alt+space".parse().unwrap();
        let main = items(Window::Main, Some(shortcut.clone()));
        assert!(
            main.iter()
                .any(|item| item.key_equivalent_shortcut() == Some(&shortcut))
        );
        for menu in [main, items(Window::Main, None), items(Window::Quick, None)] {
            assert!(!menu.is_empty());
            for item in menu {
                if item.key_equivalent_shortcut().is_some() {
                    assert!(item.is_keys_first(), "{} takes the shortcut", item.title());
                }
            }
        }
    }
}
