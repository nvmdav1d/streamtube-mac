//! The macOS menu bar and `streamtube:` links (delivered as Apple Events, not
//! command-line arguments, so they need their own route into the app).
use crate::{media_session, ui};
use futures::{StreamExt, channel::mpsc};
use gpui_kit::{App, KeyBinding, Menu, MenuItem, SystemMenuType, actions};

actions!(
    streamtube,
    [About, Settings, Hide, HideOthers, ShowAll, Quit, Minimize, Zoom, Fullscreen, Website, CloseWindow, PlayPause, NextVideo, PreviousVideo]
);

/// Runs `f` on the main (non-picture-in-picture) window.
fn with_main_window(cx: &mut App, f: impl FnOnce(&mut gpui_kit::Window, &mut App) + 'static) {
    let pip = ui::pip::handle(cx);
    let Some(main) = cx.windows().into_iter().find(|w| Some(*w) != pip) else { return };
    let _ = main.update(cx, |_, window, cx| f(window, cx));
}

/// Fits the standard Mac shortcuts: ⌘, ⌘H ⌥⌘H ⌘Q ⌘M ⌃⌘F.
pub fn init(cx: &mut App, links: mpsc::UnboundedReceiver<String>) {
    cx.bind_keys([
        KeyBinding::new("cmd-,", Settings, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("ctrl-cmd-f", Fullscreen, None),
    ]);

    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    cx.on_action(|_: &Minimize, cx| {
        if let Some(w) = cx.active_window() {
            let _ = w.update(cx, |_, window, _| window.minimize_window());
        }
    });
    cx.on_action(|_: &Zoom, cx| {
        if let Some(w) = cx.active_window() {
            let _ = w.update(cx, |_, window, _| window.zoom_window());
        }
    });
    cx.on_action(|_: &Fullscreen, cx| {
        if let Some(w) = cx.active_window() {
            let _ = w.update(cx, |_, window, _| window.toggle_fullscreen());
        }
    });
    cx.on_action(|_: &Settings, cx| {
        with_main_window(cx, |window, cx| {
            ui::app::restore_window(window);
            window.activate_window();
            ui::app::navigate(ui::app::Route::Settings, window, cx);
        });
    });
    cx.on_action(|_: &About, _| {
        if let Some(mtm) = objc2::MainThreadMarker::new() {
            objc2_app_kit::NSApplication::sharedApplication(mtm).orderFrontStandardAboutPanel(None);
        }
    });
    // closing the main window quits the app, as the red button does; the
    // picture-in-picture window closes alone
    cx.on_action(|_: &CloseWindow, cx| {
        if let Some(w) = cx.active_window() {
            let _ = w.update(cx, |_, window, cx| {
                if Some(window.window_handle()) == ui::pip::handle(cx) {
                    ui::pip::close(window, cx);
                } else {
                    window.remove_window();
                }
            });
        }
    });
    cx.on_action(|_: &PlayPause, cx| media_session::apply(media_session::Command::Toggle, cx));
    cx.on_action(|_: &NextVideo, cx| media_session::apply(media_session::Command::Next, cx));
    cx.on_action(|_: &PreviousVideo, cx| media_session::apply(media_session::Command::Previous, cx));
    cx.on_action(|_: &Website, _| {
        let _ = open::that("https://github.com/Avaneesh-Inamdar/Stream-Tube-Desktop");
    });

    use gpui_kit::component::input::{Copy, Cut, Paste, Redo, SelectAll, Undo};
    use gpui_kit::OsAction;
    cx.set_menus([
        Menu::new("Stream Tube").items([
            MenuItem::action("About Stream Tube", About),
            MenuItem::separator(),
            MenuItem::action("Settings…", Settings),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Hide Stream Tube", Hide),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            MenuItem::separator(),
            MenuItem::action("Quit Stream Tube", Quit),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Close Window", CloseWindow),
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", Zoom),
            MenuItem::action("Enter Full Screen", Fullscreen),
        ]),
        Menu::new("Help").items([MenuItem::action("Stream Tube on GitHub", Website)]),
    ]);

    // the Dock icon's menu
    cx.set_dock_menu(vec![
        MenuItem::action("Play / Pause", PlayPause),
        MenuItem::action("Next Video", NextVideo),
        MenuItem::action("Previous Video", PreviousVideo),
    ]);

    let mut rx = links;
    cx.spawn(async move |cx| {
        while let Some(arg) = rx.next().await {
            cx.update(|cx| crate::open_link(&arg, cx));
        }
    })
    .detach();
}

/// Hooks the platform's open-URLs event (a clicked `streamtube:` link). The hook
/// has no `App` to work with, so the links go over a channel that `init` drains.
pub fn open_urls(app: &gpui_kit::Application) -> mpsc::UnboundedReceiver<String> {
    // a click on the Dock icon with no window showing brings the window back
    app.on_reopen(|cx| {
        with_main_window(cx, |window, _| {
            ui::app::restore_window(window);
            window.activate_window();
        })
    });
    let (tx, rx) = mpsc::unbounded();
    app.on_open_urls(move |urls| {
        for url in urls {
            let _ = tx.unbounded_send(url);
        }
    });
    rx
}
