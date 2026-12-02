//! The small pixel icons in the sidebar. 8x8 grids, drawn as squares on whole
//! screen pixels. Edit the grids by hand.

use eframe::egui::{self, Color32, Rect, pos2, vec2};

pub type Glyph = [&'static str; 8];

pub const HOME: Glyph = [
    "...##...", "..####..", ".######.", "########", ".######.", ".##..##.", ".##..##.", "........",
];
pub const CHEST: Glyph = [
    "........", "########", "#......#", "########", "#..##..#", "#..##..#", "#......#", "########",
];
pub const CARD: Glyph = [
    ".######.", ".#....#.", ".#.##.#.", ".#.##.#.", ".#....#.", ".#.##.#.", ".#....#.", ".######.",
];
pub const BLOCKS: Glyph = [
    "###.###.", "###.###.", "###.###.", "........", "###.###.", "###.###.", "###.###.", "........",
];
pub const ALERT: Glyph = [
    "...##...", "...##...", "...##...", "...##...", "...##...", "........", "...##...", "...##...",
];
pub const UP: Glyph = [
    "...##...", "..####..", ".######.", "...##...", "...##...", "...##...", "...##...", "........",
];
pub const HEART: Glyph = [
    ".##..##.", "########", "########", "########", ".######.", "..####..", "...##...", "........",
];
pub const BOLT: Glyph = [
    "....##..", "...##...", "..##....", ".######.", "....##..", "...##...", "..##....", ".##.....",
];
pub const STAIRS: Glyph = [
    "......##", "......##", "....####", "....####", "..######", "..######", "########", "########",
];
pub const PLUS: Glyph = [
    "...##...", "...##...", "...##...", "########", "########", "...##...", "...##...", "...##...",
];
pub const SWAP: Glyph = [
    ".....#..", ".######.", ".....#..", "........", "..#.....", ".######.", "..#.....", "........",
];
pub const SERVER: Glyph = [
    "########", "#....#.#", "########", "........", "########", "#....#.#", "########", "........",
];
pub const TRAY: Glyph = [
    "...##...", "...##...", ".######.", "..####..", "...##...", "#......#", "#......#", "########",
];
pub const PAIR: Glyph = [
    "###..###", "#.#..#.#", "###..###", "#.#..#.#", "###..###", "#.#..#.#", "###..###", "........",
];
pub const CREEPER: Glyph = [
    "########", "########", "#..##..#", "#..##..#", "###..###", "##....##", "##....##", "##.##.##",
];
pub const LENS: Glyph = [
    ".####...", "#....#..", "#....#..", "#....#..", ".####...", "....##..", ".....##.", "......##",
];
pub const GEAR: Glyph = [
    "...##...", ".######.", ".##..##.", "##....##", "##....##", ".##..##.", ".######.", "...##...",
];

/// First and last used column and row. Not every shape fills its grid.
fn bounds(g: &Glyph) -> (usize, usize, usize, usize) {
    let (mut x0, mut x1, mut y0, mut y1) = (7, 0, 7, 0);
    for (y, row) in g.iter().enumerate() {
        for x in row.bytes().enumerate().filter(|b| b.1 == b'#').map(|b| b.0) {
            (x0, x1) = (x0.min(x), x1.max(x));
            (y0, y1) = (y0.min(y), y1.max(y));
        }
    }
    (x0, x1, y0, y1)
}

/// Draws a glyph about `size` points wide, with the middle of its shape (not
/// of its grid) in the middle of `rect`.
pub fn paint(ui: &egui::Ui, rect: Rect, size: f32, g: &Glyph, color: Color32) {
    let ppp = ui.ctx().pixels_per_point();
    let cell = (size * ppp / 8.0).round().max(1.0) / ppp;
    let snap = |v: f32| (v * ppp).round() / ppp;
    let (left, right, top, bottom) = bounds(g);
    let mid = |a: usize, b: usize| (a + b + 1) as f32 / 2.0;
    let x0 = snap(rect.center().x - cell * mid(left, right));
    let y0 = snap(rect.center().y - cell * mid(top, bottom));
    for (y, row) in g.iter().enumerate() {
        // One rectangle per run, so there are no seams between the squares.
        let row = row.as_bytes();
        let mut x = 0;
        while x < row.len() {
            if row[x] != b'#' {
                x += 1;
                continue;
            }
            let start = x;
            while x < row.len() && row[x] == b'#' {
                x += 1;
            }
            let min = pos2(x0 + start as f32 * cell, y0 + y as f32 * cell);
            ui.painter().rect_filled(
                Rect::from_min_size(min, vec2((x - start) as f32 * cell, cell)),
                0.0,
                color,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn grids_are_square() {
        for g in [
            super::HOME,
            super::CHEST,
            super::CARD,
            super::BLOCKS,
            super::ALERT,
            super::UP,
            super::HEART,
            super::BOLT,
            super::STAIRS,
            super::PLUS,
            super::SWAP,
            super::SERVER,
            super::TRAY,
            super::PAIR,
            super::CREEPER,
            super::LENS,
            super::GEAR,
        ] {
            assert!(g.iter().all(|r| r.len() == 8));
            let (x0, x1, y0, y1) = super::bounds(&g);
            assert!(x0 <= x1 && y0 <= y1);
        }
    }
}
