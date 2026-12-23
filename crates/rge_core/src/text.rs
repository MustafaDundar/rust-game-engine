//! Text rendering support: font loading, a glyph atlas and simple layout.
//!
//! Glyphs are rasterized on the CPU with [fontdue] the first time they are
//! used, packed into a single atlas texture and drawn as textured quads.
//! Fonts from [`Fonts::msdf`] draw with distance fields instead, which stay
//! sharp when the camera zooms in.

use std::borrow::Cow;
use std::collections::HashMap;

use glam::Vec2;

use crate::msdf::{self, FieldKind};
use crate::{DrawShape, TextureId, Textures};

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
/// Distance field atlases to fill before those not in use are used again.
const MAX_MSDF_ATLASES: usize = 8;

#[derive(Clone, Copy, Debug)]
struct Glyph {
    uv: [f32; 4],
    size: Vec2,
    /// From the pen position on the baseline to the bitmap's top-left corner.
    offset: Vec2,
    advance: f32,
    atlas: u32,
}

/// A glyph placed relative to the label origin, ready to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedGlyph {
    /// Top-left corner of the glyph quad.
    pub position: Vec2,
    pub size: Vec2,
    pub uv: [f32; 4],
    /// Which atlas `uv` is about: 0 for ordinary glyphs, the others hold
    /// distance fields (see [`Fonts::glyph_source`]).
    pub atlas: u32,
}

/// Text of a size that is no number, or endless, takes no room.
fn drawable(size: f32) -> f32 {
    if size.is_finite() { size } else { 0.0 }
}

/// Simple shelf packer over an RGBA atlas.
struct Atlas {
    texture: Option<TextureId>,
    /// Holds distances rather than colors.
    linear: bool,
    pixels: Vec<u8>,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
    dirty: bool,
    /// The last frame that drew from it (distance fields).
    used: u64,
}

impl Atlas {
    fn new(linear: bool) -> Self {
        Self {
            texture: None,
            linear,
            pixels: vec![0; (ATLAS_SIZE * ATLAS_SIZE * 4) as usize],
            cursor_x: PADDING,
            cursor_y: PADDING,
            row_height: 0,
            dirty: false,
            used: 0,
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

    fn blit_rgba(&mut self, x: u32, y: u32, w: u32, h: u32, pixels: &[u8]) {
        let bytes = (w * 4) as usize;
        for (row, line) in pixels.chunks_exact(bytes).take(h as usize).enumerate() {
            let i = (((y + row as u32) * ATLAS_SIZE + x) * 4) as usize;
            self.pixels[i..i + bytes].copy_from_slice(line);
        }
        self.dirty = true;
    }

    /// Texture coordinates of a region.
    fn uv(x: u32, y: u32, w: u32, h: u32) -> [f32; 4] {
        let s = ATLAS_SIZE as f32;
        [
            x as f32 / s,
            y as f32 / s,
            (x + w) as f32 / s,
            (y + h) as f32 / s,
        ]
    }

    /// The atlas texture, created on first use.
    fn texture(&mut self, textures: &mut Textures) -> TextureId {
        *self.texture.get_or_insert_with(|| {
            let empty = vec![0; (ATLAS_SIZE * ATLAS_SIZE * 4) as usize];
            if self.linear {
                textures.create_linear(ATLAS_SIZE, ATLAS_SIZE, empty, false)
            } else {
                textures.create_rgba(ATLAS_SIZE, ATLAS_SIZE, empty, false)
            }
        })
    }

    /// Uploads the atlas if glyphs were added since the last time.
    fn flush(&mut self, textures: &mut Textures) {
        if self.dirty {
            let id = self.texture(textures);
            textures.update_rgba(id, ATLAS_SIZE, ATLAS_SIZE, self.pixels.clone(), false);
            self.dirty = false;
        }
    }

    fn clear(&mut self) {
        self.pixels.fill(0);
        self.cursor_x = PADDING;
        self.cursor_y = PADDING;
        self.row_height = 0;
        self.dirty = true;
    }
}

/// What a [`FontId`] stands for.
enum Entry {
    Font {
        /// `None` until first used (the default font is parsed lazily).
        font: Option<Box<fontdue::Font>>,
        /// The font file: distance fields are made from its outlines.
        bytes: Cow<'static, [u8]>,
    },
    /// Another font drawn with distance fields.
    Msdf(FontId),
}

/// Loaded fonts plus the shared glyph atlas. Lives in [`crate::SceneTree::fonts`].
pub struct Fonts {
    fonts: Vec<Entry>,
    paths: HashMap<std::path::PathBuf, FontId>,
    glyphs: HashMap<(FontId, char, u32), Glyph>,
    atlas: Atlas,
    /// Distance fields by font and glyph index, at [`FieldKind::size`].
    fields: HashMap<(FontId, u16, FieldKind), Glyph>,
    msdf_atlases: Vec<Atlas>,
    /// The one being filled.
    msdf_current: usize,
    /// Counts the frames drawn.
    frame: u64,
}

impl Default for Fonts {
    fn default() -> Self {
        Self {
            fonts: vec![Entry::Font {
                font: None,
                bytes: Cow::Borrowed(DEFAULT_FONT),
            }],
            paths: HashMap::new(),
            glyphs: HashMap::new(),
            atlas: Atlas::new(false),
            fields: HashMap::new(),
            msdf_atlases: Vec::new(),
            msdf_current: 0,
            frame: 0,
        }
    }
}

impl std::fmt::Debug for Fonts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fonts")
            .field("fonts", &self.fonts.len())
            .field("cached_glyphs", &self.glyphs.len())
            .field("cached_fields", &self.fields.len())
            .finish()
    }
}

impl Fonts {
    /// Loads a TrueType/OpenType font from memory.
    pub fn load_bytes(&mut self, bytes: &[u8]) -> Result<FontId, String> {
        let font = fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default())
            .map_err(str::to_owned)?;
        self.fonts.push(Entry::Font {
            font: Some(Box::new(font)),
            bytes: Cow::Owned(bytes.to_vec()),
        });
        Ok(FontId((self.fonts.len() - 1) as u32))
    }

    /// A variant of a loaded font (or of [`FontId::DEFAULT`]) that draws with
    /// multichannel signed distance fields, like turning on Godot's
    /// `multichannel_signed_distance_field` font import option: its text
    /// stays sharp at any camera zoom, scale and font size. Use it for text
    /// in the world, and the font itself for a HUD. The same font always
    /// gives the same variant.
    pub fn msdf(&mut self, font: FontId) -> FontId {
        if self.is_msdf(font) {
            return font;
        }
        let base = self.base(font);
        let known = self
            .fonts
            .iter()
            .position(|e| matches!(e, Entry::Msdf(b) if *b == base));
        let index = known.unwrap_or_else(|| {
            self.fonts.push(Entry::Msdf(base));
            self.fonts.len() - 1
        });
        FontId(index as u32)
    }

    /// Whether a font draws with distance fields (see [`Self::msdf`]).
    pub fn is_msdf(&self, font: FontId) -> bool {
        matches!(self.fonts.get(font.0 as usize), Some(Entry::Msdf(_)))
    }

    /// The font an MSDF variant was made from; other fonts are their own.
    fn base(&self, font: FontId) -> FontId {
        match self.fonts.get(font.0 as usize) {
            Some(Entry::Msdf(base)) => *base,
            Some(Entry::Font { .. }) => font,
            None => {
                log::warn!("unknown {font:?}, using the default font");
                FontId::DEFAULT
            }
        }
    }

    /// The size glyphs are laid out at: whole pixels for ordinary fonts,
    /// which are rasterized at it, any size with distance fields.
    fn layout_size(&self, font: FontId, size: f32) -> f32 {
        if self.is_msdf(font) {
            size.max(1.0)
        } else {
            size.round().max(1.0)
        }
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

    /// The file a font (or the font of an MSDF variant) was loaded from.
    pub fn path_of(&self, id: FontId) -> Option<&std::path::Path> {
        let id = match self.fonts.get(id.0 as usize) {
            Some(Entry::Msdf(base)) => *base,
            _ => id,
        };
        self.paths
            .iter()
            .find(|(_, f)| **f == id)
            .map(|(p, _)| p.as_path())
    }

    fn font(&mut self, id: FontId) -> &fontdue::Font {
        let base = self.base(id);
        let Entry::Font { font, bytes } = &mut self.fonts[base.0 as usize] else {
            unreachable!("variants are made of fonts")
        };
        font.get_or_insert_with(|| {
            let font = fontdue::Font::from_bytes(&bytes[..], fontdue::FontSettings::default())
                .expect("only the bundled font is parsed late, and it is valid");
            Box::new(font)
        })
    }

    /// Distance between two baselines.
    pub fn line_height(&mut self, font: FontId, size: f32) -> f32 {
        let size = drawable(size);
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
        if !size.is_finite() {
            return (0.0, None);
        }
        let (px, k) = self.raster_size(font, size, oversample);
        let g = self.glyph(font, ch, px);
        let quad = (g.size != Vec2::ZERO).then(|| PlacedGlyph {
            position: g.offset / k,
            size: g.size / k,
            uv: g.uv,
            atlas: g.atlas,
        });
        (g.advance / k, quad)
    }

    /// Kerning between two characters at `size`.
    pub fn kerning(&mut self, font: FontId, a: char, b: char, size: f32) -> f32 {
        let size = self.layout_size(font, size);
        self.kern(font, a, b, size)
    }

    /// Distance from the top of a line to its baseline.
    pub fn ascent(&mut self, font: FontId, size: f32) -> f32 {
        let size = drawable(size);
        self.font(font)
            .horizontal_line_metrics(size)
            .map(|m| m.ascent)
            .unwrap_or(size * 0.8)
    }

    /// Pixels per em to get glyphs at, and how many times larger than `size`
    /// that is. Distance fields have no use for oversampling.
    fn raster_size(&self, font: FontId, size: f32, oversample: f32) -> (f32, f32) {
        if self.is_msdf(font) {
            return (self.layout_size(font, size), 1.0);
        }
        let k = oversample.clamp(0.25, 8.0);
        ((size.round() * k).round().max(1.0), k)
    }

    fn glyph(&mut self, font: FontId, ch: char, px: f32) -> Glyph {
        if self.is_msdf(font) {
            self.msdf_glyph(font, ch, px)
        } else {
            self.raster_glyph(font, ch, px as u32)
        }
    }

    fn advance(&mut self, font: FontId, ch: char, px: f32) -> f32 {
        if self.is_msdf(font) {
            // Measuring doesn't need the distance field.
            self.font(font).metrics(ch, px).advance_width
        } else {
            self.glyph(font, ch, px).advance
        }
    }

    /// A glyph of an MSDF font at any size: its distance field, scaled.
    fn msdf_glyph(&mut self, font: FontId, ch: char, px: f32) -> Glyph {
        let base = self.base(font);
        let f = self.font(base);
        let index = f.lookup_glyph_index(ch);
        let advance = f.metrics_indexed(index, px).advance_width;
        Glyph {
            advance,
            ..self.field(base, index, px, FieldKind::Glyph)
        }
    }

    /// A glyph's distance field scaled to `px`, made on first use.
    fn field(&mut self, base: FontId, index: u16, px: f32, kind: FieldKind) -> Glyph {
        let key = (base, index, kind);
        let field = match self.fields.get(&key) {
            Some(g) => *g,
            None => {
                let g = self.make_field(base, index, kind);
                self.fields.insert(key, g);
                g
            }
        };
        if let Some(i) = field.atlas.checked_sub(1) {
            self.msdf_atlases[i as usize].used = self.frame;
        }
        let k = px / kind.size();
        Glyph {
            size: field.size * k,
            offset: field.offset * k,
            ..field
        }
    }

    /// The outline of a character of an MSDF font, `width` wide on each side:
    /// one quad like that of [`Self::char_glyph`] to draw below the character.
    /// It gets at most 0.6 times as wide as the text is tall.
    pub(crate) fn char_outline(
        &mut self,
        font: FontId,
        ch: char,
        size: f32,
        width: f32,
    ) -> Option<(PlacedGlyph, DrawShape)> {
        if !size.is_finite() {
            return None;
        }
        let base = self.base(font);
        let px = self.layout_size(font, size);
        let index = self.font(base).lookup_glyph_index(ch);
        // Within the range, less a texel to fade out in.
        let reach = |kind: FieldKind| kind.range() * 0.5 - 1.0;
        let grow = |kind: FieldKind| width * kind.size() / px;
        let kind = if grow(FieldKind::Glyph) <= reach(FieldKind::Glyph) {
            FieldKind::Glyph
        } else {
            FieldKind::Outline
        };
        let g = self.field(base, index, px, kind);
        let quad = PlacedGlyph {
            position: g.offset,
            size: g.size,
            uv: g.uv,
            atlas: g.atlas,
        };
        let shape = DrawShape::MsdfOutline {
            range: kind.range() as u8,
            grow: (grow(kind).min(reach(kind)) * 100.0).round() as u16,
        };
        (g.size != Vec2::ZERO).then_some((quad, shape))
    }

    /// Makes a glyph's distance field and puts it into an atlas.
    fn make_field(&mut self, base: FontId, index: u16, kind: FieldKind) -> Glyph {
        let empty = Glyph {
            uv: [0.0; 4],
            size: Vec2::ZERO,
            offset: Vec2::ZERO,
            advance: 0.0,
            atlas: 0,
        };
        let Some(Entry::Font { bytes, .. }) = self.fonts.get(base.0 as usize) else {
            return empty;
        };
        let Some(field) = msdf::generate(bytes, index, kind) else {
            return empty;
        };
        let (w, h) = (field.width, field.height);
        if self.msdf_atlases.is_empty() {
            self.msdf_atlases.push(Atlas::new(true));
        }
        let mut slot = self.msdf_atlases[self.msdf_current].allocate(w, h);
        if slot.is_none() {
            // On to another atlas: a new one, or when there are many the one
            // not drawn from for longest. Never one of this frame's, whose
            // glyphs are already placed.
            let old = (0..self.msdf_atlases.len())
                .filter(|&i| self.msdf_atlases[i].used < self.frame)
                .min_by_key(|&i| self.msdf_atlases[i].used)
                .filter(|_| self.msdf_atlases.len() >= MAX_MSDF_ATLASES);
            self.msdf_current = match old {
                Some(i) => {
                    log::debug!("distance field atlas {i} is used again");
                    self.msdf_atlases[i].clear();
                    self.fields.retain(|_, g| g.atlas != i as u32 + 1);
                    i
                }
                None => {
                    self.msdf_atlases.push(Atlas::new(true));
                    self.msdf_atlases.len() - 1
                }
            };
            slot = self.msdf_atlases[self.msdf_current].allocate(w, h);
        }
        let Some((x, y)) = slot else {
            log::warn!("glyph {index} is too large for the distance field atlas");
            return empty;
        };
        let atlas = &mut self.msdf_atlases[self.msdf_current];
        atlas.used = self.frame;
        atlas.blit_rgba(x, y, w, h, &field.pixels);
        Glyph {
            uv: Atlas::uv(x, y, w, h),
            size: Vec2::new(w as f32, h as f32),
            offset: Vec2::new(field.left as f32, field.top as f32),
            advance: 0.0,
            atlas: self.msdf_current as u32 + 1,
        }
    }

    fn raster_glyph(&mut self, font: FontId, ch: char, px: u32) -> Glyph {
        if let Some(g) = self.glyphs.get(&(font, ch, px)) {
            return *g;
        }
        // A picture that can't fit the atlas is not made: it could need more
        // memory than there is.
        let f = self.font(font);
        let mut metrics = f.metrics(ch, px as f32);
        let fits = metrics.width.max(metrics.height) <= (ATLAS_SIZE - 2 * PADDING) as usize;
        let mut coverage = Vec::new();
        if fits {
            (metrics, coverage) = f.rasterize(ch, px as f32);
        }
        let (w, h) = (metrics.width as u32, metrics.height as u32);
        let mut glyph = Glyph {
            uv: [0.0; 4],
            size: Vec2::new(w as f32, h as f32),
            offset: Vec2::new(metrics.xmin as f32, -(metrics.ymin as f32) - h as f32),
            advance: metrics.advance_width,
            atlas: 0,
        };
        if !fits {
            log::warn!("glyph '{ch}' at {px}px is too large for the atlas");
            glyph.size = Vec2::ZERO;
        } else if w > 0 && h > 0 {
            let slot = self.atlas.allocate(w, h).or_else(|| {
                // Atlas full: start over. Glyphs still in use are re-rasterized on demand.
                log::debug!("glyph atlas full, clearing");
                self.atlas.clear();
                self.glyphs.clear();
                self.atlas.allocate(w, h)
            });
            if let Some((x, y)) = slot {
                self.atlas.blit_coverage(x, y, w, h, &coverage);
                glyph.uv = Atlas::uv(x, y, w, h);
            }
        }
        self.glyphs.insert((font, ch, px), glyph);
        glyph
    }

    fn kern(&mut self, font: FontId, a: char, b: char, size: f32) -> f32 {
        self.font(font).horizontal_kern(a, b, size).unwrap_or(0.0)
    }

    fn line_width(&mut self, font: FontId, line: &str, px: f32) -> f32 {
        let mut width = 0.0;
        let mut prev = None;
        for ch in line.chars() {
            if let Some(p) = prev {
                width += self.kern(font, p, ch, px);
            }
            width += self.advance(font, ch, px);
            prev = Some(ch);
        }
        width
    }

    /// Size of the text block in pixels (width of the widest line × number of lines).
    pub fn measure(&mut self, font: FontId, text: &str, size: f32) -> Vec2 {
        if !size.is_finite() {
            return Vec2::ZERO;
        }
        let px = self.layout_size(font, size);
        let mut width: f32 = 0.0;
        let mut lines = 0;
        for line in text.split('\n') {
            width = width.max(self.line_width(font, line, px));
            lines += 1;
        }
        Vec2::new(width, lines as f32 * self.line_height(font, px))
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
    /// sizes are still in game units. MSDF fonts are laid out at `size`
    /// without rounding positions, so text can move and zoom smoothly.
    pub fn layout_scaled(
        &mut self,
        font: FontId,
        text: &str,
        size: f32,
        align: HAlign,
        oversample: f32,
    ) -> Vec<PlacedGlyph> {
        if !size.is_finite() {
            return Vec::new();
        }
        let (px, k) = self.raster_size(font, size, oversample);
        let snap = !self.is_msdf(font);
        let ascent = self.ascent(font, px);
        let line_height = self.line_height(font, px);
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
                    x += self.kern(font, p, ch, px);
                }
                let g = self.glyph(font, ch, px);
                if g.size != Vec2::ZERO {
                    let mut at = Vec2::new(x, baseline) + g.offset;
                    if snap {
                        // Snap to whole (screen) pixels so text stays crisp.
                        at = at.round();
                    }
                    out.push(PlacedGlyph {
                        position: at / k,
                        size: g.size / k,
                        uv: g.uv,
                        atlas: g.atlas,
                    });
                }
                x += g.advance;
                prev = Some(ch);
            }
        }
        out
    }

    /// The atlas texture of ordinary glyphs, created on first use.
    pub(crate) fn atlas_texture(&mut self, textures: &mut Textures) -> TextureId {
        self.atlas.texture(textures)
    }

    /// The texture and the shape to draw a placed glyph with.
    pub fn glyph_source(
        &mut self,
        glyph: &PlacedGlyph,
        textures: &mut Textures,
    ) -> (TextureId, DrawShape) {
        let field = (glyph.atlas as usize).checked_sub(1);
        match field.and_then(|i| self.msdf_atlases.get_mut(i)) {
            Some(atlas) => (atlas.texture(textures), DrawShape::Msdf),
            None => (self.atlas.texture(textures), DrawShape::Rect),
        }
    }

    /// Tells that glyphs placed so far have been drawn.
    pub(crate) fn begin_frame(&mut self) {
        self.frame += 1;
    }

    /// Uploads the atlases if glyphs were added since the last frame.
    pub(crate) fn flush(&mut self, textures: &mut Textures) {
        self.atlas.flush(textures);
        for atlas in &mut self.msdf_atlases {
            atlas.flush(textures);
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

    /// With thousands of glyphs, distance field atlases are used again, but
    /// none that the current frame draws from.
    #[test]
    fn a_frame_never_loses_its_distance_fields() {
        let mut fonts = Fonts::default();
        let font = fonts.msdf(FontId::DEFAULT);
        // Stands in for many other glyphs.
        let fill = |fonts: &mut Fonts| {
            let atlas = &mut fonts.msdf_atlases[fonts.msdf_current];
            while atlas.allocate(40, 40).is_some() {}
        };
        let picture = |fonts: &Fonts, g: &PlacedGlyph| {
            let [x0, y0, x1, y1] = g.uv.map(|v| (v * ATLAS_SIZE as f32).round() as usize);
            let row = ATLAS_SIZE as usize;
            let pixels = &fonts.msdf_atlases[g.atlas as usize - 1].pixels;
            (y0..y1)
                .flat_map(|y| pixels[(y * row + x0) * 4..(y * row + x1) * 4].to_vec())
                .collect::<Vec<u8>>()
        };
        // 'a' is on the screen all the time, the others in one frame each.
        let place = |fonts: &mut Fonts, ch: char| fonts.char_glyph(font, ch, 20.0, 1.0).1.unwrap();
        let a = place(&mut fonts, 'a');
        let a_picture = picture(&fonts, &a);
        for ch in 'b'..='z' {
            fonts.begin_frame();
            assert_eq!(place(&mut fonts, 'a'), a, "it stays where it is");
            fill(&mut fonts);
            let other = place(&mut fonts, ch);
            assert_ne!(other.atlas, a.atlas);
            assert!(picture(&fonts, &other).iter().any(|v| *v > 128));
            assert!(picture(&fonts, &a) == a_picture, "lost while drawing {ch}");
            assert!(fonts.msdf_atlases.len() <= MAX_MSDF_ATLASES);
        }
        // One frame with more than fits: every glyph is there at its end, and
        // the next frame has nothing to make.
        fonts.begin_frame();
        let all: Vec<_> = ('A'..='P')
            .map(|ch| {
                let g = place(&mut fonts, ch);
                fill(&mut fonts);
                (ch, picture(&fonts, &g), g)
            })
            .collect();
        for (ch, pixels, g) in &all {
            assert!(picture(&fonts, g) == *pixels, "lost {ch}");
        }
        fonts.begin_frame();
        for (ch, _, g) in &all {
            assert_eq!(place(&mut fonts, *ch), *g);
        }
    }
}
