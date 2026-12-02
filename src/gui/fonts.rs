//! Uses the system's UI font, with egui's bundled fonts as a fallback for
//! missing glyphs: Segoe UI on Windows, the desktop's sans font on Linux.

use eframe::egui::{FontData, FontDefinitions, FontFamily};
use eframe::epaint::text::VariationCoords;
use std::path::Path;
use std::sync::Arc;

const BOLD: &str = "bold";

/// For headings and buttons.
pub fn bold() -> FontFamily {
    FontFamily::Name(BOLD.into())
}

struct Face {
    bytes: Arc<Vec<u8>>,
    weight: Option<f32>,
}

impl Face {
    fn read(p: &Path) -> Option<Face> {
        Some(Face {
            bytes: Arc::new(std::fs::read(p).ok()?),
            weight: None,
        })
    }
    fn at(&self, weight: f32) -> Face {
        Face {
            bytes: self.bytes.clone(),
            weight: Some(weight),
        }
    }
    fn variable(&self) -> bool {
        FontData::from_blob(self.bytes.clone(), 0)
            .variation_axes()
            .iter()
            .any(|a| a.tag == *b"wght")
    }
    fn data(&self) -> FontData {
        let mut d = FontData::from_blob(self.bytes.clone(), 0);
        if let Some(w) = self.weight {
            d.tweak.coords = VariationCoords::new([(b"wght", w)]);
        }
        d
    }
}

#[cfg(windows)]
fn find() -> (Option<Face>, Option<Face>) {
    let dir = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_default()
        .join("Fonts");
    if let Some(f) = Face::read(&dir.join("SegUIVar.ttf")).filter(Face::variable) {
        return (Some(f.at(400.0)), Some(f.at(600.0)));
    }
    (
        Face::read(&dir.join("segoeui.ttf")),
        Face::read(&dir.join("seguisb.ttf")).or_else(|| Face::read(&dir.join("segoeuib.ttf"))),
    )
}

#[cfg(not(windows))]
fn find() -> (Option<Face>, Option<Face>) {
    let ask = |pattern: &str| -> Option<Face> {
        let out = std::process::Command::new("fc-match")
            .args(["-f", "%{file}", pattern])
            .output()
            .ok()?;
        let file = String::from_utf8_lossy(&out.stdout).trim().to_string();
        // .ttc collections would need the right index; skip them.
        if !file.ends_with(".ttf") && !file.ends_with(".otf") {
            return None;
        }
        Face::read(Path::new(&file))
    };
    let regular = ask("sans-serif:weight=regular");
    if let Some(f) = regular.as_ref().filter(|f| f.variable()) {
        return (Some(f.at(400.0)), Some(f.at(600.0)));
    }
    let bold = ask("sans-serif:weight=semibold").or_else(|| ask("sans-serif:weight=bold"));
    (regular, bold)
}

pub fn definitions() -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    let (regular, semibold) = find();
    let fallback = defs
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    let mut normal = fallback.clone();
    if let Some(f) = regular {
        defs.font_data.insert("system".into(), Arc::new(f.data()));
        normal.insert(0, "system".into());
    }
    let mut heavy = normal.clone();
    if let Some(f) = semibold {
        defs.font_data
            .insert("system-bold".into(), Arc::new(f.data()));
        heavy.insert(0, "system-bold".into());
    }
    defs.families.insert(FontFamily::Proportional, normal);
    defs.families.insert(bold(), heavy);
    defs
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_font_in_a_family_is_loaded() {
        let d = definitions();
        for f in [FontFamily::Proportional, bold()] {
            assert!(!d.families[&f].is_empty());
            assert!(d.families[&f].iter().all(|n| d.font_data.contains_key(n)));
        }
    }
}
