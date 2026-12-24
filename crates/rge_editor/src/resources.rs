//! Meshes and materials in the text of a scene: in the `properties` of 3D nodes,
//! and by name in the `resources` of the root.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

use rge::rge_core::scene_file::PropertyValue;
use rge::rge_core::{
    Property3D, Property3DKind, ResourceKind3D, ResourceType3D, node_type_3d, node_types_3d,
    resource_type_3d,
};

use crate::document::free_names;
use crate::literal::{check_resource, outdent, quote, resource_type_name, unquote};
use crate::text::{NodeText, NodeUid, SceneText, map_entries, replace_ranges, single_value};

/// Fields that start with this are in one of the `resources` of the root.
pub(crate) const RESOURCES: &str = "resources/";

/// The line with the meshes and materials of copied nodes: a map in RON as a
/// text.
const RESOURCES_NOTE: &str = "// With resources ";

/// A field with the way to a value inside of it: `properties/mesh/size` is
/// `size` in the map that is `mesh` in the `properties`.
pub(crate) fn split_field(field: &str) -> Option<(&str, Vec<&str>)> {
    let (name, way) = field.split_once('/')?;
    let is_map = matches!(name, "properties" | "resources");
    is_map.then(|| (name, way.split('/').collect()))
}

/// The value of a field in the file, or of one inside of it.
pub(crate) fn field_value(scene: &SceneText, node: NodeUid, field: &str) -> Option<String> {
    let node = scene.node(node)?;
    match split_field(field) {
        Some((field, way)) => entry_at(node.field(field)?, &way),
        None => node.field(field).map(str::to_owned),
    }
}

/// The value that these keys lead to. The last one with a name counts.
pub(crate) fn entry_at(map: &str, way: &[&str]) -> Option<String> {
    let mut text = map;
    for key in way {
        let entries = map_entries(text).into_iter().rev();
        let (_, range) = entries.into_iter().find(|(name, _)| name == key)?;
        text = &text[range];
    }
    Some(text.to_owned())
}

/// The type of a map that is a mesh or a material.
pub(crate) fn type_in(value: &str) -> Option<&'static ResourceType3D> {
    resource_type_3d(&resource_type_name(value)?)
}

/// The name in `"#name"`.
pub(crate) fn name_in(value: &str) -> Option<String> {
    if !value.contains('#') || value.starts_with('{') {
        return None;
    }
    unquote(value)?.strip_prefix('#').map(str::to_owned)
}

/// Calls `f` for a value and those inside of it that belong to a property, with
/// where they are.
fn each_inside(
    text: &str,
    range: Range<usize>,
    kind: Property3DKind,
    f: &mut impl FnMut(Property3DKind, Range<usize>),
) {
    f(kind, range.clone());
    let value = &text[range.clone()];
    if !matches!(kind, Property3DKind::Resource(_)) || !value.starts_with('{') {
        return;
    }
    let Some(resource_type) = type_in(value) else {
        return;
    };
    for (name, inner) in map_entries(value) {
        if let Some(p) = resource_type.property(&name) {
            let inner = range.start + inner.start..range.start + inner.end;
            each_inside(text, inner, p.kind, f);
        }
    }
}

/// Calls `f` for all values in `properties` or `resources`, whatever the type of
/// the node is: an instance does not say it.
pub(crate) fn each_property(
    field: &str,
    text: &str,
    f: &mut impl FnMut(Property3DKind, Range<usize>),
) {
    for (name, range) in map_entries(text) {
        let kind = match field {
            "properties" => {
                let mut types = node_types_3d().iter();
                types.find_map(|t| t.property(&name)).map(|p| p.kind)
            }
            "resources" => type_in(&text[range.clone()]).map(|t| Property3DKind::Resource(t.of)),
            _ => None,
        };
        if let Some(kind) = kind {
            each_inside(text, range, kind, f);
        }
    }
}

/// The names that a field uses as `"#name"`, and where they are.
fn names_used(field: &str, text: &str) -> Vec<(ResourceKind3D, String, Range<usize>)> {
    let mut out = Vec::new();
    each_property(field, text, &mut |kind, range| {
        out.extend(name_at(kind, text, range));
    });
    out
}

/// The name that a value of a property is.
fn name_at(
    kind: Property3DKind,
    text: &str,
    range: Range<usize>,
) -> Option<(ResourceKind3D, String, Range<usize>)> {
    let Property3DKind::Resource(of) = kind else {
        return None;
    };
    Some((of, name_in(&text[range.clone()])?, range))
}

/// The names in the `resources` of a root, and what each one is, if that can be
/// told: read once for any number of nodes.
pub(crate) struct Entries(HashMap<String, Option<ResourceKind3D>>);

impl Entries {
    pub(crate) fn of(scene: &SceneText) -> Self {
        Self::read(scene.root().field("resources").unwrap_or_default())
    }

    fn read(resources: &str) -> Self {
        let entries = map_entries(resources).into_iter();
        // The last one with a name counts.
        Self(
            entries
                .map(|(name, range)| (name, type_in(&resources[range]).map(|t| t.of)))
                .collect(),
        )
    }

    /// Whether the names in all of `properties` or `resources` are those of
    /// fitting ones.
    pub(crate) fn check_names(&self, field: &str, text: &str) -> Result<(), String> {
        self.check_all(names_used(field, text))
    }

    fn check_all(&self, names: Vec<(ResourceKind3D, String, Range<usize>)>) -> Result<(), String> {
        for (of, name, _) in names {
            let what = match of {
                ResourceKind3D::Mesh => "mesh",
                _ => "material",
            };
            let Some(is) = self.0.get(&name) else {
                return Err(format!(
                    "there is no \"{name}\" in the \"resources\" of the root"
                ));
            };
            if is.is_some_and(|is| is != of) {
                return Err(format!("\"#{name}\" is no {what}"));
            }
        }
        Ok(())
    }
}

/// The same as [`Entries::check_names`] for the value of a property.
pub(crate) fn check_value(
    scene: &SceneText,
    kind: Property3DKind,
    value: &str,
) -> Result<(), String> {
    let mut names = Vec::new();
    each_inside(value, 0..value.len(), kind, &mut |kind, range| {
        names.extend(name_at(kind, value, range));
    });
    match names.is_empty() {
        true => Ok(()),
        false => Entries::of(scene).check_all(names),
    }
}

/// Whether `#name` can stand for it.
pub(crate) fn check_name(name: &str) -> Result<(), String> {
    match name.is_empty() || name.contains(['/', '#', ':']) {
        true => Err(format!(
            "\"{name}\" cannot be a name: it is empty, or has a \"/\", \"#\" or \":\""
        )),
        false => Ok(()),
    }
}

/// Checks the whole `resources`. Returns another text to use if a number is out
/// of range.
pub(crate) fn check_resources(text: &str) -> Result<Option<String>, String> {
    let mut changes = Vec::new();
    for (name, range) in map_entries(text) {
        check_name(&name)?;
        let value = &text[range.clone()];
        let of = type_in(value).map_or(ResourceKind3D::Mesh, |t| t.of);
        let other = check_resource(of, value).map_err(|e| format!("{name}: {e}"))?;
        changes.extend(other.map(|other| (range, other)));
    }
    Entries::read(text).check_names("resources", text)?;
    Ok((!changes.is_empty()).then(|| replace_ranges(text, &changes)))
}

/// The property that is changed, and why it cannot be.
pub(crate) fn property_at(
    type_name: Option<&str>,
    field: &str,
    text: Option<&str>,
    way: &[&str],
) -> Result<&'static Property3D, String> {
    let [first, inside @ ..] = way else {
        return Err("a name is missing".to_owned());
    };
    let value = |depth: usize| text.and_then(|t| entry_at(t, &way[..depth]));
    let mut found = match field {
        "properties" => {
            let type_name = type_name.unwrap_or_default();
            let property = node_type_3d(type_name).and_then(|t| t.property(first));
            let property = property.filter(|p| p.in_files);
            Some(property.ok_or_else(|| format!("a {type_name} does not have it"))?)
        }
        _ => None,
    };
    for (i, name) in inside.iter().enumerate() {
        let above = way[i];
        let map = value(i + 1).ok_or_else(|| format!("there is no {above} to change"))?;
        if let Some(shared) = name_in(&map) {
            return Err(format!("\"#{shared}\" is changed in the \"resources\""));
        }
        let is_resource = found.is_none_or(|p| matches!(p.kind, Property3DKind::Resource(_)));
        let above_type = type_in(&map).filter(|_| is_resource);
        let above_type = above_type.ok_or_else(|| format!("{above} is no mesh or material"))?;
        let property = above_type.property(name);
        found = Some(property.ok_or_else(|| format!("a {} does not have it", above_type.name))?);
    }
    found.ok_or_else(|| "is not changed this way".to_owned())
}

// ---------------------------------------------------------------------------
// Copies
// ---------------------------------------------------------------------------

/// The line for the clipboard with the `resources` that nodes use, also through
/// others. Empty without any.
pub(crate) fn copy_line(scene: &SceneText, nodes: &[NodeUid]) -> String {
    let resources = scene.root().field("resources").unwrap_or_default();
    let mut found: BTreeMap<String, String> = BTreeMap::new();
    let mut next: Vec<String> = Vec::new();
    let mut stack: Vec<&NodeText> = nodes
        .iter()
        .filter_map(|&n| Some(&**scene.node(n)?))
        .collect();
    while let Some(node) = stack.pop() {
        let text = node.field("properties").unwrap_or_default();
        next.extend(names_used("properties", text).into_iter().map(|u| u.1));
        stack.extend(node.children().map(|c| &**c));
    }
    while let Some(name) = next.pop() {
        if found.contains_key(&name) {
            continue;
        }
        if let Some(value) = entry_at(resources, &[&name]) {
            let map = format!("{{{}: {value}}}", quote(&name));
            next.extend(names_used("resources", &map).into_iter().map(|u| u.1));
            found.insert(name, outdent(&value).0);
        }
    }
    match found.is_empty() {
        true => String::new(),
        false => line(&map_of(&found)),
    }
}

fn map_of(entries: &BTreeMap<String, String>) -> String {
    let entries = entries.iter();
    let entries = entries.map(|(name, value)| format!("{}: {value}", quote(name)));
    format!("{{{}}}", entries.collect::<Vec<_>>().join(", "))
}

pub(crate) fn line(resources: &str) -> String {
    format!("{RESOURCES_NOTE}{}\n", quote(resources))
}

/// Takes the line of [`copy_line`] away from copied nodes.
pub(crate) fn split_line(text: &str) -> (Option<String>, &str) {
    let split = || {
        let (line, nodes) = text.split_once('\n')?;
        let map = unquote(line.trim_end().strip_prefix(RESOURCES_NOTE)?)?;
        let is_map = single_value(&map).is_ok_and(|m| m.starts_with('{'));
        is_map.then_some((map, nodes))
    };
    match split() {
        Some((map, nodes)) => (Some(map), nodes),
        None => (None, text),
    }
}

/// How copied `resources` come into those of a scene.
#[derive(Default)]
pub(crate) struct Merge {
    /// Those to add.
    pub(crate) add: Vec<(String, String)>,
    /// New names for those whose name means something else in the scene.
    pub(crate) names: HashMap<String, String>,
}

impl Merge {
    pub(crate) fn new(resources: Option<&str>, copied: &str) -> Result<Self, String> {
        let read = |text: &str| ron::from_str::<PropertyValue>(text).ok();
        let mut there: Vec<(String, Option<PropertyValue>)> = Vec::new();
        let resources = resources.unwrap_or_default();
        for (name, range) in map_entries(resources) {
            there.push((name, read(&resources[range])));
        }
        let mut merge = Self::default();
        let mut entries = map_entries(copied);
        // Materials first: meshes name them.
        entries.sort_by_key(|(_, range)| {
            let of = type_in(&copied[range.clone()]).map(|t| t.of);
            of != Some(ResourceKind3D::Material)
        });
        for (name, range) in entries {
            check_name(&name)?;
            let value = &copied[range];
            let of = type_in(value).map_or(ResourceKind3D::Mesh, |t| t.of);
            let other = check_resource(of, value).map_err(|e| format!("{name}: {e}"))?;
            let value = other.unwrap_or_else(|| value.to_owned());
            let value = merge.renamed(Property3DKind::Resource(of), &value);
            let new = read(&value);
            let taken: HashSet<String> = there.iter().map(|(name, _)| name.clone()).collect();
            // One that was pasted before under another name is found again.
            let known = |free: &String| there.iter().any(|(n, v)| n == free && *v == new);
            let mut names = free_names(&name);
            let free = names.find(|n| known(n) || !taken.contains(n));
            let free = free.ok_or("there is no free name")?;
            if !known(&free) {
                merge.add.push((free.clone(), value));
                there.push((free.clone(), new));
            }
            if free != name {
                merge.names.insert(name.clone(), free);
            }
        }
        Ok(merge)
    }

    /// A value with the new names in it.
    fn renamed(&self, kind: Property3DKind, value: &str) -> String {
        let mut changes = Vec::new();
        each_inside(value, 0..value.len(), kind, &mut |_, range| {
            changes.extend(self.change(value, range));
        });
        replace_ranges(value, &changes)
    }

    fn change(&self, text: &str, range: Range<usize>) -> Option<(Range<usize>, String)> {
        let new = self.names.get(&name_in(&text[range.clone()])?)?;
        Some((range, quote(&format!("#{new}"))))
    }

    /// The `properties` of a node with the new names, if there are any.
    pub(crate) fn renamed_properties(&self, text: &str) -> Option<String> {
        let used = names_used("properties", text).into_iter();
        let changes: Vec<_> = used
            .filter_map(|(_, _, range)| self.change(text, range))
            .collect();
        (!changes.is_empty()).then(|| replace_ranges(text, &changes))
    }
}
