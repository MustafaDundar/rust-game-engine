/// Handle to a GPU texture. `TextureId::WHITE` is a built-in 1x1 white texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextureId(pub u32);

impl TextureId {
    pub const WHITE: TextureId = TextureId(0);
}

/// Pixel data waiting to be uploaded to the GPU by the renderer.
#[derive(Clone, Debug)]
pub struct TextureUpload {
    pub id: TextureId,
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGBA8 (sRGB) pixels, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
    /// Use nearest-neighbour filtering (crisp pixel art) instead of linear.
    pub pixelated: bool,
}

/// Texture registry. Game code creates textures here; the renderer uploads them.
#[derive(Debug)]
pub struct Textures {
    next_id: u32,
    pending: Vec<TextureUpload>,
    sizes: Vec<(u32, u32)>,
    paths: std::collections::HashMap<std::path::PathBuf, TextureId>,
}

impl Default for Textures {
    fn default() -> Self {
        Self {
            next_id: 1,
            pending: Vec::new(),
            sizes: vec![(1, 1)],
            paths: std::collections::HashMap::new(),
        }
    }
}

impl Textures {
    /// Registers RGBA8 pixel data and returns its handle. Upload happens on the next frame.
    ///
    /// # Panics
    /// Panics if `rgba.len() != width * height * 4` or a dimension is zero.
    pub fn create_rgba(
        &mut self,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        pixelated: bool,
    ) -> TextureId {
        assert!(
            width > 0 && height > 0,
            "texture dimensions must be non-zero"
        );
        assert_eq!(
            rgba.len(),
            (width * height * 4) as usize,
            "RGBA buffer size does not match {width}x{height}"
        );
        let id = TextureId(self.next_id);
        self.next_id += 1;
        self.sizes.push((width, height));
        self.pending.push(TextureUpload {
            id,
            width,
            height,
            rgba,
            pixelated,
        });
        id
    }

    /// Replaces the pixels of an existing texture (e.g. a font atlas that gained glyphs).
    ///
    /// # Panics
    /// Panics if `rgba.len() != width * height * 4`.
    pub fn update_rgba(
        &mut self,
        id: TextureId,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        pixelated: bool,
    ) {
        assert_eq!(
            rgba.len(),
            (width * height * 4) as usize,
            "RGBA buffer size mismatch"
        );
        // A newer upload for the same texture supersedes any that is still pending.
        self.pending.retain(|u| u.id != id);
        if let Some(size) = self.sizes.get_mut(id.0 as usize) {
            *size = (width, height);
        }
        self.pending.push(TextureUpload {
            id,
            width,
            height,
            rgba,
            pixelated,
        });
    }

    /// Loads a PNG or JPEG file (or an embedded one, see [`crate::fs`]).
    #[cfg(feature = "image")]
    pub fn load(
        &mut self,
        path: impl AsRef<std::path::Path>,
        pixelated: bool,
    ) -> Result<TextureId, image::ImageError> {
        let bytes = crate::fs::read(path).map_err(image::ImageError::IoError)?;
        let img = image::ImageReader::new(std::io::Cursor::new(bytes))
            .with_guessed_format()
            .map_err(image::ImageError::IoError)?
            .decode()?
            .to_rgba8();
        let (w, h) = img.dimensions();
        Ok(self.create_rgba(w, h, img.into_raw(), pixelated))
    }

    /// Loads a file once; later calls with the same path return the same texture.
    #[cfg(feature = "image")]
    pub fn load_cached(
        &mut self,
        path: impl AsRef<std::path::Path>,
        pixelated: bool,
    ) -> Result<TextureId, image::ImageError> {
        let path = path.as_ref().to_path_buf();
        if let Some(id) = self.paths.get(&path) {
            return Ok(*id);
        }
        let id = self.load(&path, pixelated)?;
        self.paths.insert(path, id);
        Ok(id)
    }

    /// The file a texture was loaded from with `load_cached`.
    pub fn path_of(&self, id: TextureId) -> Option<&std::path::Path> {
        self.paths
            .iter()
            .find(|(_, t)| **t == id)
            .map(|(p, _)| p.as_path())
    }

    /// Decodes a PNG or JPEG from memory, e.g. from `include_bytes!`.
    #[cfg(feature = "image")]
    pub fn load_from_memory(
        &mut self,
        bytes: &[u8],
        pixelated: bool,
    ) -> Result<TextureId, image::ImageError> {
        let img = image::load_from_memory(bytes)?.to_rgba8();
        let (w, h) = img.dimensions();
        Ok(self.create_rgba(w, h, img.into_raw(), pixelated))
    }

    /// Creates a two-color checkerboard, handy as a placeholder texture.
    pub fn checkerboard(&mut self, size: u32, cell: u32, a: [u8; 4], b: [u8; 4]) -> TextureId {
        let cell = cell.max(1);
        let mut rgba = Vec::with_capacity((size * size * 4) as usize);
        for y in 0..size {
            for x in 0..size {
                let px = if ((x / cell) + (y / cell)).is_multiple_of(2) {
                    a
                } else {
                    b
                };
                rgba.extend_from_slice(&px);
            }
        }
        self.create_rgba(size, size, rgba, true)
    }

    /// Size in pixels of a registered texture.
    pub fn size(&self, id: TextureId) -> Option<(u32, u32)> {
        self.sizes.get(id.0 as usize).copied()
    }

    /// Hands pending uploads to the renderer.
    pub fn take_pending(&mut self) -> Vec<TextureUpload> {
        std::mem::take(&mut self.pending)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn update_replaces_pending_upload() {
        let mut t = Textures::default();
        let id = t.create_rgba(1, 1, vec![0; 4], false);
        t.update_rgba(id, 2, 1, vec![255; 8], false);
        let pending = t.take_pending();
        assert_eq!(pending.len(), 1);
        assert_eq!((pending[0].width, pending[0].height), (2, 1));
        assert_eq!(t.size(id), Some((2, 1)));
    }

    #[cfg(feature = "image")]
    #[test]
    fn loads_png_from_memory() {
        // Encode a 2x1 PNG with the image crate, then load it back.
        let mut png = Vec::new();
        let img = image::RgbaImage::from_raw(2, 1, vec![255, 0, 0, 255, 0, 0, 255, 255]).unwrap();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let mut t = Textures::default();
        let id = t.load_from_memory(&png, true).unwrap();
        assert_eq!(t.size(id), Some((2, 1)));
        assert_eq!(t.take_pending()[0].rgba[..4], [255, 0, 0, 255]);
    }
}
