//! The menu bar: the usual Mac menus, with Settings where Mac apps keep it.

use clipkit_engine::brand;
use tauri::menu::{
    AboutMetadataBuilder, Menu, MenuEvent, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder,
};
use tauri::{AppHandle, Emitter, Runtime};

const SETTINGS: &str = "open-settings";
const LIBRARY: &str = "open-library";
const HOME: &str = "open-home";
const POSTED: &str = "open-posted";

pub fn install<R: Runtime>(app: &AppHandle<R>) -> tauri::Result<()> {
    let name = brand::name();
    let about = AboutMetadataBuilder::new()
        .name(Some(name))
        .version(Some(&app.package_info().version.to_string()))
        .build();
    let settings = MenuItemBuilder::with_id(SETTINGS, "Settings…")
        .accelerator("CmdOrCtrl+,")
        .build(app)?;
    let home = MenuItemBuilder::with_id(HOME, "Home")
        .accelerator("CmdOrCtrl+1")
        .build(app)?;
    let library = MenuItemBuilder::with_id(LIBRARY, "Library")
        .accelerator("CmdOrCtrl+2")
        .build(app)?;

    let posted = MenuItemBuilder::with_id(POSTED, "Posted")
        .accelerator("CmdOrCtrl+3")
        .build(app)?;

    let app_menu = SubmenuBuilder::new(app, name)
        .item(&PredefinedMenuItem::about(
            app,
            Some(&format!("About {name}")),
            Some(about),
        )?)
        .separator()
        .item(&settings)
        .separator()
        .services()
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        .quit()
        .build()?;
    // Without an Edit menu the Mac's copy and paste do not work in the app's text fields.
    let edit = SubmenuBuilder::new(app, "Edit")
        .undo()
        .redo()
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;
    let view = SubmenuBuilder::new(app, "View")
        .item(&home)
        .item(&library)
        .item(&posted)
        .separator()
        .fullscreen()
        .build()?;
    let window = SubmenuBuilder::new(app, "Window")
        .minimize()
        .maximize()
        .separator()
        .close_window()
        .build()?;
    let menu = Menu::with_items(app, &[&app_menu, &edit, &view, &window])?;
    app.set_menu(menu)?;
    Ok(())
}

/// A menu item that opens a screen tells the window which one.
pub fn on_event<R: Runtime>(app: &AppHandle<R>, event: MenuEvent) {
    let screen = match event.id().as_ref() {
        SETTINGS => "settings",
        LIBRARY => "library",
        HOME => "home",
        POSTED => "posted",
        _ => return,
    };
    let _ = app.emit("navigate", screen);
}
