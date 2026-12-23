#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod curves;
mod geometry;
mod paint;
#[cfg(test)]
mod tests;
mod view;
mod workspace;

use gpui_kit::*;
use openetap_core::{catalog, db};
use workspace::*;

/// Otvara bazu na uobičajenom mestu. Bez nje program radi sa početnim sadržajem.
fn open_database() -> Result<(), String> {
    let path = db::default_path().ok_or("Folder za bazu nije poznat.")?;
    catalog::install(db::load(&path)?);
    Ok(())
}

fn main() {
    let database_error = open_database().err();
    gpui_kit::application().with_assets(gpui_kit::assets::AllAssets).run(move |cx| {
        gpui_kit::init(cx);
        bind_keys(cx);
        set_menus(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(None, size(px(1360.0), px(860.0)), cx)),
            window_min_size: Some(size(px(960.0), px(600.0))),
            titlebar: Some(TitlebarOptions {
                title: Some("OpenETAP".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                let mut workspace = Workspace::new(window, cx);
                workspace.database_error = database_error;
                workspace
            })
        })
        .detach_and_log_err(cx);
        cx.activate(true);
    });
}

pub fn bind_keys(cx: &mut App) {
    /// `secondary` je cmd na macOS-u, a ctrl drugde.
    fn bind(keys: &str, action: impl Action, context: Option<&str>, cx: &App) -> KeyBinding {
        let context = context.map(|c| KeyBindingContextPredicate::parse(c).unwrap().into());
        KeyBinding::load(keys, Box::new(action), context, false, None, cx).unwrap()
    }
    let canvas = Some("Canvas");
    let bindings = [
        bind("secondary-n", New, None, cx),
        bind("secondary-o", Open, None, cx),
        bind("secondary-s", Save, None, cx),
        bind("secondary-shift-s", SaveAs, None, cx),
        bind("secondary-e", ExportReport, None, cx),
        bind("secondary-q", Quit, None, cx),
        bind("secondary-0", ZoomToFit, None, cx),
        bind("secondary-=", ZoomIn, None, cx),
        bind("secondary--", ZoomOut, None, cx),
        bind("f5", RunLoadFlow, None, cx),
        bind("f6", RunShortCircuit, None, cx),
        bind("f7", RunCableCheck, None, cx),
        bind("f8", RunMotorStart, None, cx),
        // U poljima za unos ove tastere obrađuje samo polje.
        bind("secondary-z", Undo, canvas, cx),
        bind("secondary-shift-z", Redo, canvas, cx),
        bind("backspace", Delete, canvas, cx),
        bind("delete", Delete, canvas, cx),
        bind("escape", Cancel, canvas, cx),
    ];
    cx.bind_keys(bindings);
}

fn set_menus(cx: &mut App) {
    cx.set_menus([
        Menu::new("OpenETAP").items([MenuItem::action("Zatvori OpenETAP", Quit)]),
        Menu::new("Fajl").items([
            MenuItem::action("Nova mreža", New),
            MenuItem::action("Otvori…", Open),
            MenuItem::separator(),
            MenuItem::action("Sačuvaj", Save),
            MenuItem::action("Sačuvaj kao…", SaveAs),
            MenuItem::separator(),
            MenuItem::action("Izvezi izveštaj…", ExportReport),
        ]),
        Menu::new("Izmena").items([
            MenuItem::action("Poništi", Undo),
            MenuItem::action("Ponovi", Redo),
            MenuItem::separator(),
            MenuItem::action("Obriši", Delete),
        ]),
        Menu::new("Proračun").items([
            MenuItem::action("Tokovi snaga", RunLoadFlow),
            MenuItem::action("Kratak spoj", RunShortCircuit),
            MenuItem::action("Provera kablova", RunCableCheck),
            MenuItem::action("Pokretanje motora", RunMotorStart),
        ]),
        Menu::new("Prikaz").items([
            MenuItem::action("Cela mreža", ZoomToFit),
            MenuItem::action("Uvećaj", ZoomIn),
            MenuItem::action("Umanji", ZoomOut),
        ]),
    ]);
}
