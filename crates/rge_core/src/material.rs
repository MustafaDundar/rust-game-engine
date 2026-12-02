//! Materials for canvas items, like Godot's `CanvasItemMaterial` (blend and
//! light modes) and `ShaderMaterial` (a custom fragment shader with uniforms).
//!
//! Shaders are written in WGSL, the shading language of WebGPU, as a
//! `fragment` function in place of Godot's `fragment()`:
//!
//! ```wgsl
//! uniform flash: f32 = 0.0;
//! uniform tint: vec4<f32> = vec4(1.0, 1.0, 1.0, 1.0);
//!
//! fn fragment(f: Fragment) -> vec4<f32> {
//!     let c = f.color * u.tint;                       // COLOR (texture × modulate)
//!     return vec4(mix(c.rgb, vec3(1.0), u.flash), c.a);
//! }
//! ```
//!
//! `uniform name: type = default;` lines declare parameters (`f32`, `vec2<f32>`,
//! `vec3<f32>` or `vec4<f32>`), read as `u.name` and set with
//! [`Materials::set_shader_parameter`]. `f` holds Godot's built-ins: `uv`
//! (UV), `color` (COLOR), `modulate` (the vertex color), `time` (TIME),
//! `screen_uv` (SCREEN_UV), `texture_pixel_size` (TEXTURE_PIXEL_SIZE) and
//! `frag_coord` (FRAGCOORD). The item's texture is `tex` with sampler `samp`
//! (Godot's TEXTURE): `textureSample(tex, samp, f.uv)`.

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::{Vec2, Vec3, Vec4};

use crate::Color;

/// How an item's pixels combine with what is behind them (Godot's
/// `CanvasItemMaterial.BlendMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum BlendMode {
    /// Normal alpha blending.
    #[default]
    Mix,
    /// Adds its color: glows, fire, lasers.
    Add,
    /// Subtracts its color.
    Sub,
    /// Multiplies what is behind by its color.
    Mul,
    /// For colors already multiplied by alpha.
    PremultAlpha,
}

/// Whether an item is lit by 2D lights (Godot's `CanvasItemMaterial.LightMode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "scene", derive(serde::Serialize, serde::Deserialize))]
pub enum LightMode {
    /// Lit by `CanvasModulate` and lights.
    #[default]
    Normal,
    /// Always at full brightness: glowing eyes, fire, UI-like items in the world.
    Unshaded,
    /// Only where lights reach (darkness elsewhere).
    LightOnly,
}

/// The type of a shader uniform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UniformType {
    F32,
    Vec2,
    Vec3,
    Vec4,
}

impl UniformType {
    pub fn wgsl(self) -> &'static str {
        match self {
            UniformType::F32 => "f32",
            UniformType::Vec2 => "vec2<f32>",
            UniformType::Vec3 => "vec3<f32>",
            UniformType::Vec4 => "vec4<f32>",
        }
    }
}

/// A uniform declared by a shader.
#[derive(Clone, Debug, PartialEq)]
pub struct ShaderUniform {
    pub name: String,
    pub ty: UniformType,
    pub default: [f32; 4],
}

/// Most uniforms a shader can declare (each takes 16 bytes of a 256-byte block).
pub const MAX_UNIFORMS: usize = 16;

/// A custom fragment shader (Godot's `Shader` with `shader_type canvas_item`).
#[derive(Clone, Debug, PartialEq)]
pub struct Shader {
    /// The WGSL code with the `uniform` lines taken out.
    pub code: String,
    pub uniforms: Vec<ShaderUniform>,
    /// Where it was loaded from, for scene files.
    pub path: Option<std::path::PathBuf>,
}

impl Shader {
    /// Reads `uniform` lines out of a shader's source.
    pub fn parse(source: &str) -> Result<Self, String> {
        let mut code = String::with_capacity(source.len());
        let mut uniforms: Vec<ShaderUniform> = Vec::new();
        for (n, line) in source.lines().enumerate() {
            let t = line.trim_start();
            let Some(rest) = t.strip_prefix("uniform ") else {
                code.push_str(line);
                code.push('\n');
                continue;
            };
            let err = |m: &str| format!("line {}: {m}: `{}`", n + 1, line.trim());
            let rest = rest.trim().trim_end_matches(';').trim();
            let (decl, default) = match rest.split_once('=') {
                Some((d, v)) => (d.trim(), Some(v.trim())),
                None => (rest, None),
            };
            let (name, ty) = decl
                .split_once(':')
                .ok_or_else(|| err("expected `uniform name: type = default;`"))?;
            let name = name.trim();
            if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                return Err(err("bad uniform name"));
            }
            let ty = match ty.trim().replace(' ', "").as_str() {
                "f32" => UniformType::F32,
                "vec2<f32>" | "vec2f" => UniformType::Vec2,
                "vec3<f32>" | "vec3f" => UniformType::Vec3,
                "vec4<f32>" | "vec4f" => UniformType::Vec4,
                other => return Err(err(&format!("unsupported uniform type `{other}`"))),
            };
            let mut value = [0.0; 4];
            if let Some(d) = default {
                // `1.0`, `vec2(1.0, 2.0)`, `vec4<f32>(...)`: take the numbers.
                let inner = d.find('(').map_or(d, |i| d[i + 1..].trim_end_matches(')'));
                for (i, part) in inner
                    .split(',')
                    .map(str::trim)
                    .filter(|p| !p.is_empty())
                    .enumerate()
                {
                    let v: f32 = part
                        .trim_end_matches('f')
                        .parse()
                        .map_err(|_| err("bad default value"))?;
                    if i < 4 {
                        value[i] = v;
                    }
                }
            }
            if uniforms.iter().any(|u| u.name == name) {
                return Err(err("uniform declared twice"));
            }
            uniforms.push(ShaderUniform {
                name: name.to_owned(),
                ty,
                default: value,
            });
            code.push('\n'); // keep line numbers
        }
        if uniforms.len() > MAX_UNIFORMS {
            return Err(format!("at most {MAX_UNIFORMS} uniforms"));
        }
        if !code.contains("fn fragment") {
            return Err("a shader needs `fn fragment(f: Fragment) -> vec4<f32>`".into());
        }
        Ok(Self {
            code,
            uniforms,
            path: None,
        })
    }
}

/// A value for a shader uniform.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShaderValue(pub [f32; 4]);

impl From<f32> for ShaderValue {
    fn from(v: f32) -> Self {
        Self([v, 0.0, 0.0, 0.0])
    }
}
impl From<Vec2> for ShaderValue {
    fn from(v: Vec2) -> Self {
        Self([v.x, v.y, 0.0, 0.0])
    }
}
impl From<Vec3> for ShaderValue {
    fn from(v: Vec3) -> Self {
        Self([v.x, v.y, v.z, 0.0])
    }
}
impl From<Vec4> for ShaderValue {
    fn from(v: Vec4) -> Self {
        Self(v.to_array())
    }
}
impl From<Color> for ShaderValue {
    fn from(c: Color) -> Self {
        Self([c.r, c.g, c.b, c.a])
    }
}
impl From<[f32; 4]> for ShaderValue {
    fn from(v: [f32; 4]) -> Self {
        Self(v)
    }
}

/// Identifies a shader in [`Materials`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ShaderId(pub u32);

/// Identifies a material in [`Materials`]; [`MaterialId::NONE`] draws normally.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MaterialId(pub u32);

impl MaterialId {
    pub const NONE: MaterialId = MaterialId(0);
}

/// A material: Godot's `CanvasItemMaterial` (blend and light mode), plus a
/// shader and its parameters for a `ShaderMaterial`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Material {
    pub blend_mode: BlendMode,
    pub light_mode: LightMode,
    pub shader: Option<ShaderId>,
    /// Parameter values by name (uniforms without one use their default).
    pub params: BTreeMap<String, [f32; 4]>,
}

impl Material {
    pub fn canvas_item(blend_mode: BlendMode, light_mode: LightMode) -> Self {
        Self {
            blend_mode,
            light_mode,
            ..Self::default()
        }
    }

    pub fn shader(shader: ShaderId) -> Self {
        Self {
            shader: Some(shader),
            ..Self::default()
        }
    }
}

/// Every shader and material of a scene tree ([`crate::SceneTree::materials`]).
#[derive(Debug, Default)]
pub struct Materials {
    shaders: Vec<Arc<Shader>>,
    /// Index 0 is unused: [`MaterialId::NONE`].
    materials: Vec<Material>,
    by_path: BTreeMap<std::path::PathBuf, ShaderId>,
}

impl Materials {
    /// Adds a shader from WGSL source (see the module docs).
    pub fn add_shader(&mut self, source: &str) -> Result<ShaderId, String> {
        let shader = Shader::parse(source)?;
        self.shaders.push(Arc::new(shader));
        Ok(ShaderId(self.shaders.len() as u32 - 1))
    }

    /// Loads a `.wgsl` shader file once (embedded files work, see [`crate::fs`]).
    pub fn load_shader(&mut self, path: impl AsRef<std::path::Path>) -> Result<ShaderId, String> {
        let path = path.as_ref();
        let key = crate::fs::normalize(path);
        if let Some(&id) = self.by_path.get(&key) {
            return Ok(id);
        }
        let source =
            crate::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut shader = Shader::parse(&source).map_err(|e| format!("{}: {e}", path.display()))?;
        shader.path = Some(path.to_path_buf());
        self.shaders.push(Arc::new(shader));
        let id = ShaderId(self.shaders.len() as u32 - 1);
        self.by_path.insert(key, id);
        Ok(id)
    }

    pub fn shader(&self, id: ShaderId) -> Option<&Shader> {
        self.shaders.get(id.0 as usize).map(|s| &**s)
    }

    /// Adds a material.
    pub fn add(&mut self, material: Material) -> MaterialId {
        if self.materials.is_empty() {
            self.materials.push(Material::default());
        }
        self.materials.push(material);
        MaterialId(self.materials.len() as u32 - 1)
    }

    pub fn get(&self, id: MaterialId) -> Option<&Material> {
        (id != MaterialId::NONE).then(|| self.materials.get(id.0 as usize))?
    }

    pub fn get_mut(&mut self, id: MaterialId) -> Option<&mut Material> {
        if id == MaterialId::NONE {
            return None;
        }
        self.materials.get_mut(id.0 as usize)
    }

    /// Sets a shader parameter (Godot's `set_shader_parameter`).
    pub fn set_shader_parameter(
        &mut self,
        id: MaterialId,
        name: &str,
        value: impl Into<ShaderValue>,
    ) {
        if let Some(m) = self.get_mut(id) {
            m.params.insert(name.to_owned(), value.into().0);
        }
    }

    /// A parameter's value, or the uniform's default (Godot's `get_shader_parameter`).
    pub fn get_shader_parameter(&self, id: MaterialId, name: &str) -> Option<[f32; 4]> {
        let m = self.get(id)?;
        if let Some(v) = m.params.get(name) {
            return Some(*v);
        }
        let shader = self.shader(m.shader?)?;
        shader
            .uniforms
            .iter()
            .find(|u| u.name == name)
            .map(|u| u.default)
    }

    /// What the renderer needs this frame.
    pub(crate) fn snapshot(&self) -> RenderMaterials {
        RenderMaterials {
            shaders: self.shaders.clone(),
            materials: self.materials.clone(),
        }
    }
}

/// Shaders and materials as the renderer sees them (part of a [`crate::DrawList`]).
#[derive(Clone, Debug, Default)]
pub struct RenderMaterials {
    pub shaders: Vec<Arc<Shader>>,
    /// Indexed by [`MaterialId`]; index 0 is "no material".
    pub materials: Vec<Material>,
}

impl RenderMaterials {
    pub fn get(&self, id: MaterialId) -> Option<&Material> {
        (id != MaterialId::NONE).then(|| self.materials.get(id.0 as usize))?
    }

    /// A material's uniform block: 16 bytes per uniform, in declaration order.
    pub fn uniform_block(&self, id: MaterialId) -> [[f32; 4]; MAX_UNIFORMS] {
        let mut out = [[0.0; 4]; MAX_UNIFORMS];
        let Some(m) = self.get(id) else { return out };
        let Some(shader) = m.shader.and_then(|s| self.shaders.get(s.0 as usize)) else {
            return out;
        };
        for (slot, u) in out.iter_mut().zip(&shader.uniforms) {
            *slot = m.params.get(&u.name).copied().unwrap_or(u.default);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_uniforms() {
        let s = Shader::parse(
            "uniform speed: f32 = 2.5;\n  uniform tint: vec4<f32> = vec4(1.0, 0.5, 0.0, 1.0);\n\
             uniform dir: vec2f;\nfn fragment(f: Fragment) -> vec4<f32> { return f.color; }\n",
        )
        .unwrap();
        assert_eq!(s.uniforms.len(), 3);
        assert_eq!(s.uniforms[0].default, [2.5, 0.0, 0.0, 0.0]);
        assert_eq!(s.uniforms[1].default, [1.0, 0.5, 0.0, 1.0]);
        assert_eq!(s.uniforms[2].ty, UniformType::Vec2);
        assert_eq!(s.code.lines().count(), 4, "line numbers kept");
        assert!(
            Shader::parse("uniform x: mat4x4<f32>;\nfn fragment(f: Fragment) -> vec4<f32> {}")
                .is_err()
        );
        assert!(Shader::parse("fn main() {}").is_err());

        let mut m = Materials::default();
        let sh = m.add_shader("uniform a: f32 = 1.0;\nuniform b: vec3<f32>;\nfn fragment(f: Fragment) -> vec4<f32> { return f.color; }").unwrap();
        let id = m.add(Material::shader(sh));
        m.set_shader_parameter(id, "b", Vec3::new(1.0, 2.0, 3.0));
        let block = m.snapshot().uniform_block(id);
        assert_eq!(
            (block[0], block[1]),
            ([1.0, 0.0, 0.0, 0.0], [1.0, 2.0, 3.0, 0.0])
        );
        assert_eq!(m.get_shader_parameter(id, "a"), Some([1.0, 0.0, 0.0, 0.0]));
    }
}
