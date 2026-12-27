//! Materials of 3D meshes: `StandardMaterial3D`, and the registry that keeps
//! them.

use glam::Vec3;

use crate::resources_3d::Registry;
use crate::{Color, TextureId};

/// Identifies a material in [`Materials3D`]. [`Material3DId::NONE`] is the
/// default material, white and lit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Material3DId(pub u32);

impl Material3DId {
    pub const NONE: Material3DId = Material3DId(0);
}

/// Whether light counts for a [`StandardMaterial3D`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ShadingMode {
    /// It has its color, whatever light there is.
    Unshaded,
    #[default]
    PerPixel,
}

/// What the alpha of a [`StandardMaterial3D`] does.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Transparency {
    /// Nothing.
    #[default]
    Disabled,
    /// What is behind shines through. These are drawn after all others, the
    /// farthest first: whole surfaces are sorted, by the middle of their box, so
    /// two that go through each other may look wrong.
    Alpha,
    /// What has less alpha than `alpha_scissor_threshold` is a hole, and the rest
    /// is solid: for leaves, fences and hair. It needs no sorting and throws
    /// shadows.
    AlphaScissor,
}

/// The part of a picture that has a number, such as how rough a surface is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TextureChannel {
    #[default]
    Red,
    Green,
    Blue,
    Alpha,
    /// The mean of red, green and blue.
    Grayscale,
}

/// What `emission_texture` does with `emission`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum EmissionOperator {
    #[default]
    Add,
    Multiply,
}

/// Which side of a triangle is not drawn. (`CullMode` is that of 2D shadows.)
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CullMode3D {
    /// The inside of a closed mesh.
    #[default]
    Back,
    Front,
    /// Both sides are drawn, and lit from the side that is seen.
    Disabled,
}

/// How a texture looks in 3D when its pixels are larger or smaller than those of
/// the screen. Names as in Godot.
///
/// Mipmaps are smaller copies of a texture. From afar they look calm where the
/// others flicker. Pictures of other scenes ([`crate::SceneTree::draw_scene`])
/// have none. The copies are made again whenever a texture changes, so for one
/// that changes in each frame a filter without mipmaps is better.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum TextureFilter3D {
    /// Crisp pixels.
    Nearest,
    Linear,
    NearestWithMipmaps,
    #[default]
    LinearWithMipmaps,
}

/// How the surface of a mesh looks. Defaults match Godot.
///
/// ```
/// use rge_core::prelude::*;
/// let mut tree = SceneTree::new();
/// let brick = tree.materials_3d.add(StandardMaterial3D {
///     albedo_color: Color::hex(0xaa5544),
///     ..Default::default()
/// });
/// let wall = tree.meshes.add(BoxMesh {
///     size: vec3(4.0, 3.0, 0.2),
///     material: brick,
///     ..Default::default()
/// });
/// # assert!(tree.meshes.get(wall).is_some());
/// ```
///
/// Later versions add fields: end with `..Default::default()`.
#[derive(Clone, Debug, PartialEq)]
pub struct StandardMaterial3D {
    /// Its alpha only counts with a `transparency`.
    pub albedo_color: Color,
    /// Multiplied with `albedo_color`. It repeats beyond its edges, as with
    /// Godot's `texture_repeat`.
    pub albedo_texture: TextureId,
    /// 0 for wood, stone or plastic, 1 for metal: it has no color but that of
    /// what it reflects.
    pub metallic: f32,
    /// Multiplied with `metallic`, from one channel of the picture. Its bytes are
    /// plain numbers, also in a picture that was loaded as colors.
    pub metallic_texture: TextureId,
    pub metallic_texture_channel: TextureChannel,
    /// How much a surface that is no metal reflects. 0.5 is right for most.
    pub metallic_specular: f32,
    /// 0 is a mirror for lights, 1 is dull.
    pub roughness: f32,
    /// Multiplied with `roughness`, like `metallic_texture`. Both may be the same
    /// picture with different channels.
    pub roughness_texture: TextureId,
    pub roughness_texture_channel: TextureChannel,
    /// Whether `emission` counts.
    pub emission_enabled: bool,
    /// Light that the surface gives by itself. It lights nothing else.
    pub emission: Color,
    pub emission_energy_multiplier: f32,
    pub emission_operator: EmissionOperator,
    /// Which places give light, and in which color. [`TextureId::WHITE`] is none.
    pub emission_texture: TextureId,
    /// Whether `normal_texture` counts.
    pub normal_enabled: bool,
    /// How strong its bumps are: 0 is flat, and less than 0 turns them inside out.
    pub normal_scale: f32,
    /// A normal map: bumps that only the light sees. Red is to the right, green
    /// up (as for OpenGL and Godot; one for DirectX has them upside down), and
    /// blue does not count. It uses the UV of the mesh, like `albedo_texture`, and
    /// [`TextureId::WHITE`] is none.
    pub normal_texture: TextureId,
    pub shading_mode: ShadingMode,
    pub transparency: Transparency,
    /// For [`Transparency::AlphaScissor`].
    pub alpha_scissor_threshold: f32,
    pub cull_mode: CullMode3D,
    /// Only this decides in 3D: whether the texture is `pixelated` counts in 2D.
    pub texture_filter: TextureFilter3D,
    /// The UV of the mesh is multiplied with this first. `z` does nothing yet.
    pub uv1_scale: Vec3,
    /// Then this is added.
    pub uv1_offset: Vec3,
    /// Multiplies with the colors of the vertices, too.
    pub vertex_color_use_as_albedo: bool,
}

impl Default for StandardMaterial3D {
    fn default() -> Self {
        Self {
            albedo_color: Color::WHITE,
            albedo_texture: TextureId::WHITE,
            metallic: 0.0,
            metallic_texture: TextureId::WHITE,
            metallic_texture_channel: TextureChannel::Red,
            metallic_specular: 0.5,
            roughness: 1.0,
            roughness_texture: TextureId::WHITE,
            roughness_texture_channel: TextureChannel::Red,
            emission_enabled: false,
            emission: Color::BLACK,
            emission_energy_multiplier: 1.0,
            emission_operator: EmissionOperator::Add,
            emission_texture: TextureId::WHITE,
            normal_enabled: false,
            normal_scale: 1.0,
            normal_texture: TextureId::WHITE,
            shading_mode: ShadingMode::PerPixel,
            transparency: Transparency::Disabled,
            alpha_scissor_threshold: 0.5,
            cull_mode: CullMode3D::Back,
            texture_filter: TextureFilter3D::LinearWithMipmaps,
            uv1_scale: Vec3::ONE,
            uv1_offset: Vec3::ZERO,
            vertex_color_use_as_albedo: false,
        }
    }
}

/// The 3D materials of a scene tree ([`SceneTree::materials_3d`]).
///
/// Whoever has the id of a material uses the same one: a change shows on all
/// meshes with it. Nothing counts who does, so one that is no longer needed
/// stays until it is removed.
///
/// [`SceneTree::materials_3d`]: crate::SceneTree::materials_3d
#[derive(Debug, Default)]
pub struct Materials3D {
    pub(crate) all: Registry<StandardMaterial3D>,
}

impl Materials3D {
    /// Ids are never given twice.
    pub fn add(&mut self, material: StandardMaterial3D) -> Material3DId {
        Material3DId(self.all.add(material))
    }

    pub fn get(&self, id: Material3DId) -> Option<&StandardMaterial3D> {
        self.all.get(id.0).map(|e| &e.value)
    }

    /// To change it, for all that use it.
    pub fn get_mut(&mut self, id: Material3DId) -> Option<&mut StandardMaterial3D> {
        self.all.get_mut(id.0)
    }

    /// A copy with its own id, to change it for one node only. Of
    /// [`Material3DId::NONE`] it is a copy of the default material, and of one
    /// that was removed there is none: it returns [`Material3DId::NONE`].
    ///
    /// [`SceneTree::active_material_3d`] tells which one a node has. Whoever makes
    /// a copy for each node removes it with the node:
    ///
    /// [`SceneTree::active_material_3d`]: crate::SceneTree::active_material_3d
    ///
    /// ```
    /// use rge_core::prelude::*;
    /// /// Flashes when it is hit.
    /// #[derive(Default)]
    /// struct Enemy { material: Material3DId }
    /// impl Script for Enemy {
    ///     fn ready(&mut self, ctx: &mut Ctx) {
    ///         let shared = ctx.tree.active_material_3d(ctx.id, 0);
    ///         self.material = ctx.tree.materials_3d.duplicate(shared);
    ///         let shown = ctx.tree.mesh_instance_3d_mut(ctx.id).unwrap();
    ///         shown.material_override = self.material;
    ///     }
    ///     fn on_signal(&mut self, ctx: &mut Ctx, method: &str, _args: &[Variant]) {
    ///         match method {
    ///             "on_hit" => {
    ///                 let material = ctx.tree.materials_3d.get_mut(self.material).unwrap();
    ///                 material.albedo_color = Color::WHITE;
    ///             }
    ///             "on_defeated" => {
    ///                 ctx.tree.materials_3d.remove(self.material);
    ///                 ctx.queue_free();
    ///             }
    ///             _ => {}
    ///         }
    ///     }
    /// }
    /// # let mut tree = SceneTree::new();
    /// # let red = StandardMaterial3D { albedo_color: Color::RED, ..Default::default() };
    /// # let material = tree.materials_3d.add(red);
    /// # let mesh = tree.meshes.add(CapsuleMesh { material, ..Default::default() });
    /// # let root = tree.root();
    /// # let new = |tree: &mut SceneTree| {
    /// #     let node = Node::mesh_instance_3d("Enemy", mesh);
    /// #     tree.add_child(root, node.with_script(Enemy::default()))
    /// # };
    /// # let (a, b) = (new(&mut tree), new(&mut tree));
    /// # tree.process_step(0.1);
    /// # let color = |tree: &SceneTree, id| {
    /// #     let material = tree.mesh_instance_3d(id).unwrap().material_override;
    /// #     tree.materials_3d.get(material).map(|m| m.albedo_color)
    /// # };
    /// # tree.call_deferred(a, "on_hit", vec![]);
    /// # tree.process_step(0.1);
    /// # assert_eq!((color(&tree, a), color(&tree, b)), (Some(Color::WHITE), Some(Color::RED)));
    /// ```
    pub fn duplicate(&mut self, id: Material3DId) -> Material3DId {
        match self.get(id).cloned() {
            Some(material) => self.add(material),
            None if id == Material3DId::NONE => self.add(StandardMaterial3D::default()),
            None => Material3DId::NONE,
        }
    }

    /// What uses it shows its next material: that of the mesh, or the default
    /// one. Returns whether there was one.
    pub fn remove(&mut self, id: Material3DId) -> bool {
        self.all.remove(id.0)
    }
}
