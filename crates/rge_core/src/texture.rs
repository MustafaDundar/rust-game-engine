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
}

impl Default for Textures {
    fn default() -> Self {
        Self {
            next_id: 1,
            pending: Vec::new(),
            sizes: vec![(1, 1)],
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
