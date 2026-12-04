//! Draws the panel: a see-through card with a line of text and a bar for each thing.
//!
//! GDI knows nothing about transparency, so it only draws the shapes of letters. They're
//! colored and put together with the rest here.

use std::{mem::size_of, ptr::null_mut};

use windows_sys::{
    Win32::{
        Foundation::{HWND, POINT, RECT, SIZE},
        Graphics::Gdi::{
            AC_SRC_ALPHA, AC_SRC_OVER, ANTIALIASED_QUALITY, BITMAPINFO, BITMAPINFOHEADER,
            BLENDFUNCTION, CreateCompatibleDC, CreateDIBSection, CreateFontW, DIB_RGB_COLORS,
            DT_NOPREFIX, DT_RIGHT, DT_SINGLELINE, DT_VCENTER, DeleteDC, DeleteObject, DrawTextW,
            GdiFlush, HBITMAP, HDC, HFONT, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
        },
        UI::WindowsAndMessaging::{ULW_ALPHA, UpdateLayeredWindow},
    },
    w,
};

/// In units of the design, which are pixels at 100%.
pub const WIDTH: f32 = 236.0;
pub const HEIGHT: f32 = PADDING * 2.0 + LINE * 4.0 - GAP;
const PADDING: f32 = 14.0;
/// One thing: its text, its bar and the space below.
const LINE: f32 = 33.0;
const TEXT: f32 = 18.0;
const BAR: f32 = 4.0;
const GAP: f32 = LINE - TEXT - BAR;
const FONT: f32 = 13.0;
const CORNER: f32 = 12.0;

type Color = [f32; 3];
const CARD: Color = [11.0, 13.0, 26.0];
const CARD_ALPHA: f32 = 0.72;
const LABEL: Color = [168.0, 172.0, 198.0];
const VALUE: Color = [232.0, 234.0, 245.0];
const DATA: Color = [124.0, 220.0, 247.0];
const HIGH: Color = [255.0, 184.0, 107.0];
const FULL: Color = [255.0, 107.0, 94.0];

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    label: &'static str,
    pub share: f32,
    /// From which share it's high, and from which it's full.
    limits: (f32, f32),
    details: Option<String>,
}

impl Row {
    pub fn new(
        label: &'static str,
        share: f32,
        limits: (f32, f32),
        details: Option<String>,
    ) -> Self {
        Self { label, share: share.clamp(0.0, 1.0), limits, details }
    }

    fn color(&self) -> Color {
        match self.share {
            s if s >= self.limits.1 => FULL,
            s if s >= self.limits.0 => HIGH,
            _ => DATA,
        }
    }
}

/// What it's drawn with, for as long as the size stays the same.
#[derive(Default)]
pub struct Panel(Option<Surfaces>);

struct Surfaces {
    card: Surface,
    /// White letters on black, before they're colored.
    letters: Surface,
    font: HFONT,
    /// What stays the same: the card, the labels and the empty bars.
    base: Vec<u32>,
    /// The ones in `base`.
    labels: Vec<&'static str>,
}

impl Drop for Surfaces {
    fn drop(&mut self) {
        // SAFETY: the surface that used it goes after this, and it's deleted once. Until then
        // Windows keeps it.
        unsafe { DeleteObject(self.font) };
    }
}

impl Panel {
    pub fn draw(&mut self, window: HWND, place: RECT, scale: f32, rows: &[Row]) {
        let (width, height) = (place.right - place.left, place.bottom - place.top);
        if self.0.as_ref().is_none_or(|s| (s.card.width, s.card.height) != (width, height)) {
            self.0 = Surfaces::new(width, height, scale);
        }
        let Some(surfaces) = &mut self.0 else { return };
        surfaces.paint(scale, rows);
        let (at, size) = (POINT { x: place.left, y: place.top }, SIZE { cx: width, cy: height });
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let from = POINT::default();
        let (dc, screen) = (surfaces.card.dc, null_mut());
        // SAFETY: an open window, and valid pointers.
        unsafe { UpdateLayeredWindow(window, screen, &at, &size, dc, &from, 0, &blend, ULW_ALPHA) };
    }
}

impl Surfaces {
    fn new(width: i32, height: i32, scale: f32) -> Option<Self> {
        let card = Surface::new(width, height)?;
        let letters = Surface::new(width, height)?;
        // SAFETY: the name ends with a 0. The surface stays selected with the font.
        let font = unsafe {
            // Negative for the height of the letters, without the space above them.
            let size = -(FONT * scale).round() as i32;
            let quality = ANTIALIASED_QUALITY.into();
            let name = w!("Segoe UI");
            let font = CreateFontW(size, 0, 0, 0, 500, 0, 0, 0, 1, 0, 0, quality, 0, name);
            SelectObject(letters.dc, font);
            SetBkMode(letters.dc, TRANSPARENT as i32);
            SetTextColor(letters.dc, 0x00FF_FFFF);
            font
        };
        Some(Self { card, letters, font, base: Vec::new(), labels: Vec::new() })
    }

    fn paint(&mut self, scale: f32, rows: &[Row]) {
        let labels = rows.iter().map(|row| row.label);
        if self.base.is_empty() || !labels.clone().eq(self.labels.iter().copied()) {
            self.labels = labels.collect();
            self.paint_base(scale);
        }
        self.card.pixels().copy_from_slice(&self.base);
        let (left, right) = self.sides(scale);
        for (n, row) in rows.iter().enumerate() {
            let top = line_top(n, scale);
            if row.share >= 0.005 {
                let end = left + ((right - left) * row.share).max(BAR * scale);
                let bar = [left, top + TEXT * scale, end, top + (TEXT + BAR) * scale];
                self.card.fill(bar, BAR * scale, row.color(), 1.0);
            }
            let percent = format!("{:.0}%", row.share * 100.0);
            let (from, to) = (left + 38.0 * scale, left + 76.0 * scale);
            self.text(&percent, text_area(from, to, top, scale), VALUE, true);
            if let Some(details) = &row.details {
                self.text(details, text_area(to, right, top, scale), LABEL, true);
            }
        }
    }

    fn paint_base(&mut self, scale: f32) {
        self.card.pixels().fill(0);
        let (width, height) = (self.card.width as f32, self.card.height as f32);
        self.card.fill([0.0, 0.0, width, height], CORNER * scale, CARD, CARD_ALPHA);
        let (left, right) = self.sides(scale);
        for (n, label) in self.labels.clone().into_iter().enumerate() {
            let top = line_top(n, scale);
            let bar = [left, top + TEXT * scale, right, top + (TEXT + BAR) * scale];
            self.card.fill(bar, BAR * scale, DATA, 0.18);
            self.text(label, text_area(left, right, top, scale), LABEL, false);
        }
        self.base = self.card.pixels().to_vec();
    }

    fn sides(&self, scale: f32) -> (f32, f32) {
        (PADDING * scale, self.card.width as f32 - PADDING * scale)
    }

    fn text(&mut self, text: &str, mut area: RECT, color: Color, to_right: bool) {
        // Nothing outside of it changes, so the rest can be left alone.
        let (top, bottom) = (area.top.max(0), area.bottom.min(self.card.height));
        let rows = (top * self.card.width) as usize..(bottom * self.card.width) as usize;
        self.letters.pixels()[rows.clone()].fill(0);
        let text: Vec<u16> = text.encode_utf16().collect();
        let side = if to_right { DT_RIGHT } else { 0 };
        // SAFETY: the text has as many characters as it says. GDI may draw later, until it's
        // asked to finish.
        unsafe {
            let how = DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | side;
            DrawTextW(self.letters.dc, text.as_ptr(), text.len() as i32, &mut area, how);
            GdiFlush();
        }
        let letters = &self.letters.pixels()[rows.clone()];
        for (pixel, letter) in self.card.pixels()[rows].iter_mut().zip(letters) {
            if letter & 0xFF != 0 {
                *pixel = over(*pixel, color, (letter & 0xFF) as f32 / 255.0);
            }
        }
    }
}

fn line_top(line: usize, scale: f32) -> f32 {
    (PADDING + LINE * line as f32) * scale
}

fn text_area(from: f32, to: f32, top: f32, scale: f32) -> RECT {
    let bottom = (top + (TEXT - 2.0) * scale) as i32;
    RECT { left: from as i32, top: top as i32, right: to as i32, bottom }
}

/// A bitmap in memory that GDI can draw on too.
struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    pixels: *mut u32,
    width: i32,
    height: i32,
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: both are freed once, the bitmap after what uses it.
        unsafe {
            DeleteDC(self.dc);
            DeleteObject(self.bitmap);
        }
    }
}

impl Surface {
    fn new(width: i32, height: i32) -> Option<Self> {
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // from the top down
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let info = BITMAPINFO { bmiHeader: header, ..Default::default() };
        let mut pixels = null_mut();
        // SAFETY: valid pointers. What was made is freed if something is missing.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
            let surface = Self { dc, bitmap, pixels: pixels.cast(), width, height };
            if dc.is_null() || bitmap.is_null() {
                return None;
            }
            SelectObject(dc, bitmap);
            Some(surface)
        }
    }

    /// Each is `0xAARRGGBB`, with the colors already multiplied by the first.
    fn pixels(&mut self) -> &mut [u32] {
        let len = (self.width * self.height) as usize;
        // SAFETY: the bitmap has that many pixels, and lives as long as this.
        unsafe { std::slice::from_raw_parts_mut(self.pixels, len) }
    }

    /// Fills a box with round corners: left, top, right and bottom.
    fn fill(&mut self, area: [f32; 4], corner: f32, color: Color, alpha: f32) {
        let width = self.width;
        let [left, top, right, bottom] = area;
        for y in (top as i32).max(0)..(bottom.ceil() as i32).min(self.height) {
            for x in (left as i32).max(0)..(right.ceil() as i32).min(width) {
                let cover = cover([x as f32 + 0.5, y as f32 + 0.5], area, corner) * alpha;
                if cover > 0.0 {
                    let pixel = &mut self.pixels()[(y * width + x) as usize];
                    *pixel = over(*pixel, color, cover);
                }
            }
        }
    }
}

/// How much of a pixel a box with round corners covers, from its distance to the edge.
fn cover([x, y]: [f32; 2], [left, top, right, bottom]: [f32; 4], corner: f32) -> f32 {
    let corner = corner.min((right - left) / 2.0).min((bottom - top) / 2.0);
    // From the middle of the box to the middle of its corners' circles.
    let dx = (x - (left + right) / 2.0).abs() - ((right - left) / 2.0 - corner);
    let dy = (y - (top + bottom) / 2.0).abs() - ((bottom - top) / 2.0 - corner);
    let outside = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - corner;
    (0.5 - outside).clamp(0.0, 1.0)
}

/// Puts a color on top of a pixel.
fn over(below: u32, color: Color, alpha: f32) -> u32 {
    let part = |shift: u32, new: f32| {
        let old = (below >> shift & 0xFF) as f32;
        ((new * alpha + old * (1.0 - alpha)).round() as u32).min(255) << shift
    };
    part(24, 255.0) | part(16, color[0]) | part(8, color[1]) | part(0, color[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_on_top_of_each_other() {
        let white = [255.0; 3];
        assert_eq!(over(0, white, 1.0), 0xFFFF_FFFF);
        assert_eq!(over(0, white, 0.0), 0);
        // Colors never go over the alpha, or Windows would show them too bright.
        assert_eq!(over(0, white, 0.5), 0x8080_8080);
        assert_eq!(over(0xFF00_0000, [255.0, 0.0, 0.0], 0.5), 0xFF80_0000);
    }

    #[test]
    fn round_corners() {
        let area = [0.0, 0.0, 100.0, 40.0];
        assert_eq!(cover([50.0, 20.0], area, 10.0), 1.0);
        assert_eq!(cover([0.5, 0.5], area, 10.0), 0.0);
        assert_eq!(cover([0.5, 20.0], area, 10.0), 1.0);
        // Without corners, all of it.
        assert_eq!(cover([0.5, 0.5], area, 0.0), 1.0);
    }

    #[test]
    fn the_panel_is_drawn() {
        let (width, height) = (WIDTH as i32, HEIGHT as i32);
        let mut surfaces = Surfaces::new(width, height, 1.0).unwrap();
        surfaces.paint(1.0, &[Row::new("CPU", 0.5, (0.75, 0.9), Some("4.41 GHz".into()))]);
        let pixels = surfaces.card.pixels();
        let at = |x: f32, y: f32| pixels[(y as i32 * width + x as i32) as usize];
        assert_eq!(at(0.0, 0.0), 0, "the corner is round");
        assert_eq!(at(WIDTH / 2.0, HEIGHT - 5.0) >> 24, (CARD_ALPHA * 255.0).round() as u32);
        // The first half of the bar is full, and the rest isn't.
        let bar = PADDING + TEXT + BAR / 2.0;
        assert_eq!(at(PADDING + 20.0, bar), 0xFF7C_DCF7);
        assert_ne!(at(WIDTH - PADDING - 20.0, bar), 0xFF7C_DCF7);
        let letters = (0..TEXT as i32).any(|y| at(PADDING + 3.0, PADDING + y as f32) >> 24 > 230);
        assert!(letters, "there's text");
        // Drawn again, nothing of before is left.
        surfaces.paint(1.0, &[Row::new("CPU", 0.0, (0.75, 0.9), None)]);
        let bar = ((PADDING + TEXT + BAR / 2.0) as i32 * width + PADDING as i32 + 20) as usize;
        assert_ne!(surfaces.card.pixels()[bar], 0xFF7C_DCF7);
    }

    #[test]
    fn high_and_full_have_their_own_colors() {
        let color = |share| Row::new("A", share, (0.75, 0.9), None).color();
        assert_eq!([color(0.5), color(0.8), color(1.5)], [DATA, HIGH, FULL]);
    }
}
