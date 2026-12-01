//! Text rendering support: font loading, a glyph atlas and simple layout.
//!
//! Glyphs are rasterized on the CPU with [fontdue] the first time they are
//! used, packed into a single atlas texture and drawn as textured quads.

use std::collections::HashMap;

use glam::Vec2;

use crate::{TextureId, Textures};

/// Handle to a loaded font. [`FontId::DEFAULT`] is the built-in Fira Sans.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct FontId(pub u32);

impl FontId {
    pub const DEFAULT: FontId = FontId(0);
}

/// Horizontal alignment of text around a label's origin.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum HAlign {
    /// Text starts at the origin.
    #[default]
    Left,
    /// Each line is centered on the origin.
    Center,
    /// Text ends at the origin.
    Right,
}

/// Fira Sans Regular (SIL Open Font License 1.1), covers Latin incl. Turkish, Greek and Cyrillic.
const DEFAULT_FONT: &[u8] = include_bytes!("../assets/fonts/FiraSans-Regular.ttf");
const ATLAS_SIZE: u32 = 1024;
const PADDING: u32 = 1;

#[derive(Clone, Copy, Debug)]
struct Glyph {
    uv: [f32; 4],
    size: Vec2,
    /// From the pen position on the baseline to the bitmap's top-left corner.
    offset: Vec2,
    advance: f32,
}

/// A glyph placed relative to the label origin, ready to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedGlyph {
    /// Top-left corner of the glyph quad.
    pub position: Vec2,
    pub size: Vec2,
    pub uv: [f32; 4],
}

/// Simple shelf packer over an RGBA atlas.
struct Atlas {
    texture: Option<TextureId>,
    pixels: Vec<u8>,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
    dirty: bool,
}

impl Atlas {
    fn new() -> Self {
        Self {
            texture: None,
            pixels: vec![0; (ATLAS_SIZE * ATLAS_SIZE * 4) as usize],
            cursor_x: PADDING,
            cursor_y: PADDING,
            row_height: 0,
            dirty: false,
        }
    }

    /// Reserves a `w`x`h` region, returning its top-left corner.
    fn allocate(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        if w + 2 * PADDING > ATLAS_SIZE || h + 2 * PADDING > ATLAS_SIZE {
            return None;
        }
        if self.cursor_x + w + PADDING > ATLAS_SIZE {
            self.cursor_x = PADDING;
            self.cursor_y += self.row_height + PADDING;
            self.row_height = 0;
        }
        if self.cursor_y + h + PADDING > ATLAS_SIZE {
            return None;
        }
        let pos = (self.cursor_x, self.cursor_y);
        self.cursor_x += w + PADDING;
        self.row_height = self.row_height.max(h);
        Some(pos)
    }

    fn blit_coverage(&mut self, x: u32, y: u32, w: u32, h: u32, coverage: &[u8]) {
        for row in 0..h {
            for col in 0..w {
                let a = coverage[(row * w + col) as usize];
                let i = (((y + row) * ATLAS_SIZE + x + col) * 4) as usize;
                self.pixels[i..i + 4].copy_from_slice(&[255, 255, 255, a]);
            }
        }
        self.dirty = true;
    }

    fn clear(&mut self) {
        self.pixels.fill(0);
        self.cursor_x = PADDING;
        self.cursor_y = PADDING;
        self.row_height = 0;
        self.dirty = true;
    }
}

/// Loaded fonts plus the shared glyph atlas. Lives in [`crate::SceneTree::fonts`].
pub struct Fonts {
    /// `None` until first used (the default font is parsed lazily).
    fonts: Vec<Option<fontdue::Font>>,
    paths: HashMap<std::path::PathBuf, FontId>,
    glyphs: HashMap<(FontId, char, u32), Glyph>,
    atlas: Atlas,
}

impl Default for Fonts {
    fn default() -> Self {
        Self {
            fonts: vec![None],
            paths: HashMap::new(),
            glyphs: HashMap::new(),
            atlas: Atlas::new(),
        }
    }
}

impl std::fmt::Debug for Fonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fonts")
            .field("fonts", &self.fonts.len())
            .field("cached_glyphs", &self.glyphs.len())
            .finish()
    }
}

impl Fonts {
    /// Loads a TrueType/OpenType font from memory.
    pub fn load_bytes(&mut self, bytes: &[u8]) -> Result<FontId, String> {
        let font = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default())
            .map_err(str::to_owned)?;
        self.fonts.push(Some(font));
        Ok(FontId((self.fonts.len() - 1) as u32))
    }

    /// Loads a `.ttf` / `.otf` file.
    pub fn load_file(&mut self, path: impl AsRef<std::path::Path>) -> Result<FontId, String> {
        let path = path.as_ref().to_path_buf();
        if let Some(id) = self.paths.get(&path) {
            return Ok(*id);
        }
        let bytes = crate::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let id = self.load_bytes(&bytes)?;
        self.paths.insert(path, id);
        Ok(id)
    }

    /// The file a font was loaded from.
    pub fn path_of(&self, id: FontId) -> Option<&std::path::Path> {
        self.paths
            .iter()
            .find(|(_, f)| **f == id)
            .map(|(p, _)| p.as_path())
    }

    fn font(&mut self, id: FontId) -> &fontdue::Font {
        let index = if (id.0 as usize) < self.fonts.len() {
            id.0 as usize
        } else {
            log::warn!("unknown {id:?}, using the default font");
            0
        };
        if index == 0 && self.fonts[0].is_none() {
            let font = fontdue::Font::from_bytes(DEFAULT_FONT, fontdue::FontSettings::default())
                .expect("bundled font is valid");
            self.fonts[0] = Some(font);
        }
        self.fonts[index]
            .as_ref()
            .expect("fonts other than the default are loaded eagerly")
    }

    /// Distance between two baselines.
    pub fn line_height(&mut self, font: FontId, size: f32) -> f32 {
        self.font(font)
            .horizontal_line_metrics(size)
            .map(|m| m.new_line_size)
            .unwrap_or(size * 1.2)
    }

    /// One character at `size` (rasterized `oversample` times larger): its
    /// advance and its quad relative to the pen on the baseline, in game
    /// units (no quad for spaces).
    pub fn char_glyph(
        &mut self,
        font: FontId,
        ch: char,
        size: f32,
        oversample: f32,
    ) -> (f32, Option<PlacedGlyph>) {
        let k = oversample.clamp(0.25, 8.0);
        let px = (size.round() * k).round().max(1.0) as u32;
        let g = self.glyph(font, ch, px);
        let quad = (g.size != Vec2::ZERO).then(|| PlacedGlyph {
            position: g.offset / k,
            size: g.size / k,
            uv: g.uv,
        });
        (g.advance / k, quad)
    }

    /// Kerning between two characters at `size`.
    pub fn kerning(&mut self, font: FontId, a: char, b: char, size: f32) -> f32 {
        self.kern(font, a, b, size.round().max(1.0))
    }

    /// Distance from the top of a line to its baseline.
    pub fn ascent(&mut self, font: FontId, size: f32) -> f32 {
        self.font(font)
            .horizontal_line_metrics(size)
            .map(|m| m.ascent)
            .unwrap_or(size * 0.8)
    }

    fn glyph(&mut self, font: FontId, ch: char, px: u32) -> Glyph {
        if let Some(g) = self.glyphs.get(&(font, ch, px)) {
            return *g;
        }
        let (metrics, coverage) = self.font(font).rasterize(ch, px as f32);
        let (w, h) = (metrics.width as u32, metrics.height as u32);
        let mut glyph = Glyph {
            uv: [0.0; 4],
            size: Vec2::new(w as f32, h as f32),
            offset: Vec2::new(metrics.xmin as f32, -(metrics.ymin as f32) - h as f32),
            advance: metrics.advance_width,
        };
        if w > 0 && h > 0 {
            let slot = self.atlas.allocate(w, h).or_else(|| {
                // Atlas full: start over. Glyphs still in use are re-rasterized on demand.
                log::debug!("glyph atlas full, clearing");
                self.atlas.clear();
                self.glyphs.clear();
                self.atlas.allocate(w, h)
            });
            match slot {
                Some((x, y)) => {
                    self.atlas.blit_coverage(x, y, w, h, &coverage);
                    let s = ATLAS_SIZE as f32;
                    glyph.uv = [
                        x as f32 / s,
                        y as f32 / s,
                        (x + w) as f32 / s,
                        (y + h) as f32 / s,
                    ];
                }
                None => {
                    log::warn!("glyph '{ch}' at {px}px is too large for the atlas");
                    glyph.size = Vec2::ZERO;
                }
            }
        }
        self.glyphs.insert((font, ch, px), glyph);
        glyph
    }

    fn kern(&mut self, font: FontId, a: char, b: char, size: f32) -> f32 {
        self.font(font).horizontal_kern(a, b, size).unwrap_or(0.0)
    }

    fn line_width(&mut self, font: FontId, line: &str, px: u32) -> f32 {
        let mut width = 0.0;
        let mut prev = None;
        for ch in line.chars() {
            if let Some(p) = prev {
                width += self.kern(font, p, ch, px as f32);
            }
            width += self.glyph(font, ch, px).advance;
            prev = Some(ch);
        }
        width
    }

    /// Size of the text block in pixels (width of the widest line × number of lines).
    pub fn measure(&mut self, font: FontId, text: &str, size: f32) -> Vec2 {
        let px = size.round().max(1.0) as u32;
        let mut width: f32 = 0.0;
        let mut lines = 0;
        for line in text.split('\n') {
            width = width.max(self.line_width(font, line, px));
            lines += 1;
        }
        Vec2::new(width, lines as f32 * self.line_height(font, px as f32))
    }

    /// Lays out `text` with the top of the first line at y = 0.
    pub fn layout(
        &mut self,
        font: FontId,
        text: &str,
        size: f32,
        align: HAlign,
    ) -> Vec<PlacedGlyph> {
        self.layout_scaled(font, text, size, align, 1.0)
    }

    /// Like [`Self::layout`], but rasterizes the glyphs `oversample` times
    /// larger. Used when the game is stretched (or on HiDPI screens) so text
    /// stays sharp instead of being scaled up from small glyphs. Positions and
    /// sizes are still in game units.
    pub fn layout_scaled(
        &mut self,
        font: FontId,
        text: &str,
        size: f32,
        align: HAlign,
        oversample: f32,
    ) -> Vec<PlacedGlyph> {
        let k = oversample.clamp(0.25, 8.0);
        let px = (size.round() * k).round().max(1.0) as u32;
        let ascent = self.ascent(font, px as f32);
        let line_height = self.line_height(font, px as f32);
        let mut out = Vec::with_capacity(text.len());
        for (i, line) in text.split('\n').enumerate() {
            let width = self.line_width(font, line, px);
            let mut x = match align {
                HAlign::Left => 0.0,
                HAlign::Center => -width * 0.5,
                HAlign::Right => -width,
            };
            let baseline = ascent + i as f32 * line_height;
            let mut prev = None;
            for ch in line.chars() {
                if let Some(p) = prev {
                    x += self.kern(font, p, ch, px as f32);
                }
                let g = self.glyph(font, ch, px);
                if g.size != Vec2::ZERO {
                    out.push(PlacedGlyph {
                        // Snap to whole (screen) pixels so text stays crisp.
                        position: (Vec2::new(x, baseline) + g.offset).round() / k,
                        size: g.size / k,
                        uv: g.uv,
                    });
                }
                x += g.advance;
                prev = Some(ch);
            }
        }
        out
    }

    /// The atlas texture, created on first use.
    pub(crate) fn atlas_texture(&mut self, textures: &mut Textures) -> TextureId {
        *self.atlas.texture.get_or_insert_with(|| {
            textures.create_rgba(
                ATLAS_SIZE,
                ATLAS_SIZE,
                vec![0; (ATLAS_SIZE * ATLAS_SIZE * 4) as usize],
                false,
            )
        })
    }

    /// Uploads the atlas if glyphs were added since the last frame.
    pub(crate) fn flush(&mut self, textures: &mut Textures) {
        if self.atlas.dirty {
            let id = self.atlas_texture(textures);
            textures.update_rgba(id, ATLAS_SIZE, ATLAS_SIZE, self.atlas.pixels.clone(), false);
            self.atlas.dirty = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_font_has_turkish_glyphs() {
        let mut fonts = Fonts::default();
        let glyphs = fonts.layout(FontId::DEFAULT, "ğüşıöç ĞÜŞİÖÇ", 24.0, HAlign::Left);
        // 12 letters, the space has no bitmap.
        assert_eq!(glyphs.len(), 12);
        assert!(glyphs.iter().all(|g| g.size.x > 0.0 && g.uv[2] > g.uv[0]));
    }

    #[test]
    fn alignment_and_lines() {
        let mut fonts = Fonts::default();
        let size = fonts.measure(FontId::DEFAULT, "Hello\nHi", 20.0);
        let lh = fonts.line_height(FontId::DEFAULT, 20.0);
        assert!((size.y - 2.0 * lh).abs() < 1e-3);

        let left = fonts.layout(FontId::DEFAULT, "Hello", 20.0, HAlign::Left);
        let center = fonts.layout(FontId::DEFAULT, "Hello", 20.0, HAlign::Center);
        let right = fonts.layout(FontId::DEFAULT, "Hello", 20.0, HAlign::Right);
        assert!(left[0].position.x >= 0.0);
        assert!(center[0].position.x < 0.0 && center.last().unwrap().position.x > 0.0);
        assert!(right.last().unwrap().position.x < 0.0);
    }

    #[test]
    fn oversampled_text_keeps_its_size_with_sharper_glyphs() {
        let mut fonts = Fonts::default();
        let one = fonts.layout(FontId::DEFAULT, "Ag", 20.0, HAlign::Left);
        let two = fonts.layout_scaled(FontId::DEFAULT, "Ag", 20.0, HAlign::Left, 2.0);
        assert_eq!(one.len(), two.len());
        for (a, b) in one.iter().zip(&two) {
            assert!((a.size - b.size).abs().max_element() <= 1.0, "{a:?} {b:?}");
            assert!((a.position - b.position).abs().max_element() <= 1.0);
            // Twice the texels in the atlas.
            let texels = |g: &PlacedGlyph| (g.uv[2] - g.uv[0]) * ATLAS_SIZE as f32;
            assert!((texels(b) - 2.0 * texels(a)).abs() <= 2.0);
        }
    }

    #[test]
    fn glyphs_are_cached_and_atlas_flushes_once() {
        let mut fonts = Fonts::default();
        let mut textures = Textures::default();
        fonts.atlas_texture(&mut textures);
        fonts.layout(FontId::DEFAULT, "abcabc", 16.0, HAlign::Left);
        assert_eq!(fonts.glyphs.len(), 3);
        fonts.flush(&mut textures);
        assert_eq!(textures.take_pending().len(), 1);
        fonts.flush(&mut textures);
        assert!(textures.take_pending().is_empty());
    }
}
