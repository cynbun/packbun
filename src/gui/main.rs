//! The window. All the pack work happens in the library, the same functions
//! the command line uses.

// No console window on Windows release builds.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod dialogs;
#[cfg(feature = "drive")]
mod drive;
mod files;
mod fonts;
mod glyphs;
mod images;
mod jobs;
mod nav;
mod pages;
mod review;
mod store;
mod theme;
mod widgets;

use eframe::egui;
use packbun_core::brand;

fn main() {
    // A pack can be given on the command line (or dropped on the icon).
    let open = std::env::args_os().nth(1).map(std::path::PathBuf::from);
    let mut view = egui::ViewportBuilder::default()
        .with_title(brand::NAME)
        .with_app_id(brand::GUI_BIN)
        .with_inner_size([1180.0, 780.0])
        .with_min_inner_size([900.0, 560.0])
        .with_drag_and_drop(true);
    if let Ok(icon) =
        eframe::icon_data::from_png_bytes(include_bytes!("../../assets/icon.png").as_slice())
    {
        view = view.with_icon(icon);
    }
    #[cfg(feature = "drive")]
    {
        view = drive::window(view);
    }
    let options = eframe::NativeOptions {
        viewport: view,
        ..Default::default()
    };
    let r = eframe::run_native(
        brand::NAME,
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, open)))),
    );
    if let Err(e) = r {
        let text = format!(
            "{} couldn't open its window: {e}\n\nIt needs a graphics driver with OpenGL 2.1 or newer. The command line ({}) works without one.",
            brand::NAME,
            brand::BIN
        );
        eprintln!("{text}");
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(brand::NAME)
            .set_description(&text)
            .show();
        std::process::exit(1);
    }
}
