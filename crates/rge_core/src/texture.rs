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
    /// Tightly packed RGBA8 pixels, `width * height * 4` bytes.
    pub rgba: Vec<u8>,
    /// Use nearest-neighbour filtering (crisp pixel art) instead of linear.
    pub pixelated: bool,
    /// The pixels are plain numbers (distances, directions), not sRGB colors.
    pub linear: bool,
}

/// An RGBA8 picture in memory, like Godot's `Image`: what a screenshot gives.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGBA8 (sRGB) pixels, row by row from the top.
    pub rgba: Vec<u8>,
}

impl Image {
    /// The color of pixel (`x`, `y`), or `None` outside the image.
    pub fn get_pixel(&self, x: u32, y: u32) -> Option<crate::Color> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = ((y * self.width + x) * 4) as usize;
        let p = &self.rgba[i..i + 4];
        Some(crate::Color::rgba(
            p[0] as f32 / 255.0,
            p[1] as f32 / 255.0,
            p[2] as f32 / 255.0,
            p[3] as f32 / 255.0,
        ))
    }

    /// Turns a height map (its red channel, white is high) into a normal map
    /// in place, like Godot's `Image.bump_map_to_normal_map`: steeper with a
    /// larger `bump_scale`. The edges wrap around, so tiling textures stay
    /// seamless.
    pub fn bump_map_to_normal_map(&mut self, bump_scale: f32) {
        let (w, h) = (self.width as usize, self.height as usize);
        if w == 0 || h == 0 {
            return;
        }
        let height = |x: usize, y: usize| self.rgba[(y * w + x) * 4] as f32 / 255.0;
        let mut out = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            let below = (y + 1) % h;
            for x in 0..w {
                let right = (x + 1) % w;
                let here = height(x, y);
                // Godot: across (1, 0, dx) × up (0, 1, dy).
                let dx = (height(right, y) - here) * bump_scale;
                let dy = (here - height(x, below)) * bump_scale;
                let n = glam::Vec3::new(-dx, -dy, 1.0).normalize();
                out.extend_from_slice(&[
                    (127.5 + n.x * 127.5) as u8,
                    (127.5 + n.y * 127.5) as u8,
                    (127.5 + n.z * 127.5) as u8,
                    255,
                ]);
            }
        }
        self.rgba = out;
    }

    /// Encodes the image as PNG.
    #[cfg(feature = "image")]
    pub fn to_png(&self) -> Result<Vec<u8>, image::ImageError> {
        let img = image::RgbaImage::from_raw(self.width, self.height, self.rgba.clone())
            .ok_or_else(|| {
                image::ImageError::Parameter(image::error::ParameterError::from_kind(
                    image::error::ParameterErrorKind::DimensionMismatch,
                ))
            })?;
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)?;
        Ok(png)
    }

    /// Saves the image as a PNG file (`user://` paths work), like Godot's
    /// `Image.save_png`.
    #[cfg(feature = "image")]
    pub fn save_png(&self, path: impl AsRef<std::path::Path>) -> std::io::Result<()> {
        let png = self.to_png().map_err(std::io::Error::other)?;
        crate::fs::write(path, png)
    }
}

/// Texture registry. Game code creates textures here; the renderer uploads them.
#[derive(Debug)]
pub struct Textures {
    next_id: u32,
    pending: Vec<TextureUpload>,
    sizes: Vec<(u32, u32)>,
    paths: std::collections::HashMap<std::path::PathBuf, TextureId>,
    /// Normal maps of textures (Godot's `CanvasTexture.normal_texture`).
    normal_maps: std::collections::HashMap<TextureId, TextureId>,
    /// Textures of plain numbers (see [`Self::create_linear`]).
    linear: std::collections::HashSet<TextureId>,
}

impl Default for Textures {
    fn default() -> Self {
        Self {
            next_id: 1,
            pending: Vec::new(),
            sizes: vec![(1, 1)],
            paths: std::collections::HashMap::new(),
            normal_maps: std::collections::HashMap::new(),
            linear: std::collections::HashSet::new(),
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
            linear: false,
        });
        id
    }

    /// Like [`Self::create_rgba`] for data that isn't colors, such as
    /// distances: shaders get byte / 255, without the sRGB conversion.
    ///
    /// # Panics
    /// Panics if `data.len() != width * height * 4` or a dimension is zero.
    pub fn create_linear(
        &mut self,
        width: u32,
        height: u32,
        data: Vec<u8>,
        pixelated: bool,
    ) -> TextureId {
        let id = self.create_rgba(width, height, data, pixelated);
        self.linear.insert(id);
        if let Some(upload) = self.pending.last_mut() {
            upload.linear = true;
        }
        id
    }

    /// Replaces the pixels of an existing texture (e.g. a font atlas that gained glyphs).
    /// It stays a texture of colors or of plain numbers, as it was created.
    ///
    /// For one that a 3D material shows and that changes in each frame, choose
    /// [`TextureFilter3D::Linear`](crate::TextureFilter3D::Linear) or `Nearest`
    /// there: else its mipmaps are made again each time.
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
            linear: self.linear.contains(&id),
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

    /// Gives `texture` a normal map, like Godot's `CanvasTexture`: wherever the
    /// texture is drawn and lit, 2D lights shade it by the normal map's
    /// bumps. The normal map uses the same layout (and so the same sprite
    /// sheet cells) as the texture, in OpenGL convention (green points up),
    /// as Godot expects. `None` removes it.
    pub fn set_normal_map(&mut self, texture: TextureId, normal_map: Option<TextureId>) {
        match normal_map {
            Some(n) => {
                self.normal_maps.insert(texture, n);
            }
            None => {
                self.normal_maps.remove(&texture);
            }
        }
    }

    /// The normal map of `texture`, if it has one.
    pub fn normal_map(&self, texture: TextureId) -> Option<TextureId> {
        self.normal_maps.get(&texture).copied()
    }

    /// Every texture that has a normal map, with it.
    pub fn normal_maps(&self) -> impl Iterator<Item = (TextureId, TextureId)> + '_ {
        self.normal_maps.iter().map(|(k, v)| (*k, *v))
    }

    /// Size in pixels of a registered texture.
    pub fn size(&self, id: TextureId) -> Option<(u32, u32)> {
        self.sizes.get(id.0 as usize).copied()
    }

    /// Notes the size of a texture that something else than an upload fills.
    pub(crate) fn set_size(&mut self, id: TextureId, width: u32, height: u32) {
        if let Some(size) = self.sizes.get_mut(id.0 as usize) {
            *size = (width, height);
        }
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
