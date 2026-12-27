//! The properties of the selected node at the right.
//!
//! A row shows a field of the scene file in fields to type in, a check box or
//! a list. What is typed is taken over when a field is left or with Enter;
//! what cannot be used stays in its field, marked red, and the scene is as it
//! was.

use std::borrow::Cow;
use std::collections::HashSet;
use std::path::Path;

use rge::rge_core::{
    INSTANCE_OVERRIDES, NodeType3D, Property3D, Property3DKind, PropertyInfo, PropertyKind,
    ResourceKind3D, resource_type_3d, resource_types_3d,
};
use rge::rge_core::{TextEvent, node_type_3d, node_types};
use rge::{Ctx, HAlign, Key, MouseButton, Node, NodeId, NodeKind, Rect2, SceneTree};
use rge::{Variant, Vec2};

use crate::dialogs::{Kind, Purpose, SCENES, Typed};
use crate::document::{Edit, FieldChange, PROPERTIES};
use crate::editor::{Command, Editor};
use crate::layout::HEADER;
use crate::literal::{check_3d, indent, numbers, outdent, quote, to_color, unquote};
use crate::refs::{Instances, type_name};
use crate::resources::{RESOURCES, check_name, entry_at, field_value, name_in, type_in};
use crate::scene_panel::shown_name;
use crate::text::{NodeText, NodeUid, SceneText, map_entries};
use crate::ui::{self, FIELD, button, label, place, set_text, show};
use crate::view::has_field;

const ROW: f32 = 30.0;
/// Room for the button that resets a field.
const RESET: f32 = 26.0;

/// What a row shows its value in.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Widget {
    /// The name of the node, which is no field like the others.
    Name,
    Check,
    Options {
        names: &'static [&'static str],
        quoted: bool,
    },
    /// Numbers with these names before them.
    Numbers {
        parts: &'static [&'static str],
        whole: bool,
    },
    Color,
    File(&'static [&'static str]),
    Text,
    LongText,
    Ron,
    /// The type of a mesh or material, or the name of a shared one. The choices
    /// are in the [`Spec`].
    Resource(ResourceKind3D),
}

/// A row as the scene has it.
#[derive(Clone, Debug, PartialEq)]
struct Spec {
    section: String,
    name: String,
    widget: Widget,
    /// The text in the file.
    value: Option<String>,
    /// What it is without the field, if that is known.
    default: Option<Cow<'static, str>>,
    /// Writes values that are the default, too: an instance has others.
    explicit: bool,
    /// What a [`Widget::Resource`] offers. The first is to have no value.
    choices: Vec<String>,
    /// How far inside of others it is.
    depth: usize,
}

/// A row in the window.
struct Row {
    spec: Spec,
    /// What the fields show if nothing was typed.
    texts: Vec<String>,
    label: NodeId,
    /// The controls with the value.
    parts: Vec<NodeId>,
    /// The names of the parts.
    names: Vec<NodeId>,
    /// The swatch of a color, the button of a file, or the one that applies a
    /// text.
    extra: Option<NodeId>,
    reset: NodeId,
    message: NodeId,
    error: Option<String>,
}

/// What was typed for a node that is not shown now, and cannot be used.
struct Draft {
    node: NodeUid,
    field: String,
    /// The value it was typed for.
    value: Option<String>,
    typed: Vec<String>,
    error: String,
}

/// The panel.
pub struct Inspector {
    icon: NodeId,
    title: NodeId,
    subtitle: NodeId,
    scroll: NodeId,
    content: NodeId,
    problems: NodeId,
    open: NodeId,
    rect: Rect2,
    node: Option<NodeUid>,
    /// Titles with their buttons and the texts on them.
    sections: Vec<(String, NodeId, NodeId)>,
    folded: HashSet<String>,
    rows: Vec<Row>,
    drafts: Vec<Draft>,
    /// Goes up when the rows are made anew: signals of older ones mean nothing.
    generation: u32,
    /// The row and part with the text cursor.
    editing: Option<(usize, usize)>,
    popup: bool,
    popup_before: bool,
    /// Escape ended the typing in this frame, and does nothing else.
    pub(crate) escaped: bool,
}

// ---------------------------------------------------------------------------
// Values and texts
// ---------------------------------------------------------------------------

/// How to show a property with this value.
fn widget(kind: PropertyKind, value: Option<&str>) -> Widget {
    let numbered = |parts, whole| Widget::Numbers { parts, whole };
    let widget = match kind {
        PropertyKind::Bool => Widget::Check,
        PropertyKind::Int { .. } | PropertyKind::Layers => numbered(&[""], true),
        PropertyKind::Float { .. } => numbered(&[""], false),
        PropertyKind::Vec2 => numbered(&["x", "y"], false),
        PropertyKind::Range => numbered(&["min", "max"], false),
        PropertyKind::Sides => numbered(&["l", "t", "r", "b"], false),
        PropertyKind::Color => Widget::Color,
        PropertyKind::Enum(names) => Widget::Options {
            names,
            quoted: false,
        },
        PropertyKind::Choice(names) => Widget::Options {
            names,
            quoted: true,
        },
        PropertyKind::Text | PropertyKind::NodePath => Widget::Text,
        PropertyKind::MultilineText => Widget::LongText,
        PropertyKind::File(extensions) => Widget::File(extensions),
        PropertyKind::Ron => Widget::Ron,
    };
    able(widget, value)
}

/// The same for a property of a 3D node.
fn widget_3d(kind: Property3DKind, value: Option<&str>) -> Widget {
    let numbered = |parts, whole| Widget::Numbers { parts, whole };
    let widget = match kind {
        Property3DKind::Bool => Widget::Check,
        Property3DKind::Int { .. } => numbered(&[""], true),
        Property3DKind::Float { .. } => numbered(&[""], false),
        Property3DKind::Vec2 { .. } => numbered(&["x", "y"], false),
        Property3DKind::Vec3 { .. } => numbered(&["x", "y", "z"], false),
        Property3DKind::Quat => numbered(&["x", "y", "z", "w"], false),
        Property3DKind::Color => Widget::Color,
        // The same files as for a sprite.
        Property3DKind::Texture => match override_info("texture").map(|p| p.kind) {
            Some(PropertyKind::File(extensions)) => Widget::File(extensions),
            _ => Widget::Text,
        },
        Property3DKind::Resource(of) => Widget::Resource(of),
        Property3DKind::Enum(names) => Widget::Options {
            names,
            quoted: true,
        },
        _ => Widget::Ron,
    };
    able(widget, value)
}

/// This widget if it can show the value, else its text.
fn able(widget: Widget, value: Option<&str>) -> Widget {
    match value {
        Some(value) if texts(&widget, Some(value)).is_none() => Widget::Ron,
        _ => widget,
    }
}

/// What the fields of a widget show for a value in RON. `None` if it cannot
/// show it.
fn texts(widget: &Widget, value: Option<&str>) -> Option<Vec<String>> {
    let Some(value) = value else {
        let parts = match widget {
            Widget::Numbers { parts, .. } => parts.len(),
            _ => 1,
        };
        return Some(vec![String::new(); parts]);
    };
    let one = |text: String| Some(vec![text]);
    match widget {
        Widget::Name => one(value.to_owned()),
        Widget::Check => matches!(value, "true" | "false").then(|| vec![value.to_owned()]),
        Widget::Options { names, quoted } => {
            let name = match quoted {
                true => unquote(value)?,
                false => value.to_owned(),
            };
            names.contains(&&*name).then(|| vec![name])
        }
        Widget::Numbers { parts, .. } => {
            let numbers = numbers(value)?;
            let fits = numbers.len() == parts.len() && numbers.iter().all(|n| n.is_finite());
            fits.then(|| numbers.iter().map(|n| (n + 0.0).to_string()).collect())
        }
        Widget::Color => {
            to_color(value)?;
            one(unquote(value).unwrap_or_else(|| value.to_owned()))
        }
        Widget::File(_) | Widget::Text => {
            let text = unquote(value)?;
            // Fields have one line.
            (!text.contains(['\n', '\r'])).then_some(vec![text])
        }
        Widget::LongText => one(unquote(value)?),
        Widget::Ron => one(outdent(value).0),
        // Whether there is one with this name, the scene knows.
        Widget::Resource(of) => match name_in(value) {
            Some(name) => one(format!("#{name}")),
            None => one(type_in(value).filter(|t| t.of == *of)?.name.to_owned()),
        },
    }
}

/// A number the way people type it.
fn read_number(text: &str, whole: bool) -> Result<String, String> {
    let mut text = text.trim().to_owned();
    if !text.contains('.') && text.matches(',').count() == 1 {
        text = text.replace(',', ".");
    }
    let number = match numbers(&text).as_deref() {
        Some([n]) => Some(*n),
        _ => text.parse().ok(),
    };
    match number.filter(|n| n.is_finite()) {
        Some(n) if whole && n.fract() != 0.0 => Err(format!("{text} is not a whole number")),
        Some(n) => Ok((n + 0.0).to_string()),
        None => Err(format!("\"{text}\" is not a number")),
    }
}

/// Whether a value in RON goes on: a bracket or text is not closed.
fn is_open(text: &str) -> bool {
    let mut depth = 0;
    let mut quoted = false;
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' if quoted => drop(chars.next()),
            '"' => quoted = !quoted,
            '(' | '[' | '{' if !quoted => depth += 1,
            ')' | ']' | '}' if !quoted => depth -= 1,
            _ => {}
        }
    }
    quoted || depth > 0
}

/// Text with the line breaks that the old value has.
fn with_line_breaks(text: String, old: &str) -> String {
    match old.contains("\r\n") {
        true => text.replace('\n', "\r\n"),
        false => text,
    }
}

/// The value in RON for what was typed. `None` takes the field out of the file.
fn read(spec: &Spec, typed: &[String]) -> Result<Option<String>, String> {
    let first = typed.first().map_or("", |t| &**t);
    let empty = typed.iter().all(|t| t.trim().is_empty());
    match &spec.widget {
        Widget::Name => Ok(Some(first.to_owned())),
        Widget::Check => Ok(Some(first.to_owned())),
        Widget::Options { quoted: true, .. } => Ok(Some(quote(first))),
        Widget::Options { .. } => Ok(Some(first.to_owned())),
        Widget::Numbers { .. } | Widget::Color | Widget::File(_) | Widget::Ron if empty => Ok(None),
        Widget::Numbers { parts, whole } => {
            // Parts that were not given are as they are without the field.
            let default = spec.default.as_deref().and_then(numbers);
            let default = default.unwrap_or_default();
            let mut all = Vec::new();
            for (i, text) in typed.iter().enumerate() {
                all.push(match text.trim().is_empty() {
                    true => default.get(i).copied().unwrap_or(0.0).to_string(),
                    false => read_number(text, *whole)?,
                });
            }
            Ok(Some(match parts.len() {
                1 => all.remove(0),
                _ => format!("({})", all.join(", ")),
            }))
        }
        Widget::Color => {
            let text = first.trim();
            let value = match text.starts_with('(') {
                true => text.to_owned(),
                false => quote(&format!("#{}", text.trim_start_matches('#'))),
            };
            match to_color(&value) {
                Some(_) => Ok(Some(value)),
                None => Err("A color looks like #ff8800, or #ff880080 if it is clear".to_owned()),
            }
        }
        Widget::File(_) => Ok(Some(quote(first.trim()))),
        Widget::Text | Widget::LongText => {
            let plain = matches!(spec.default.as_deref(), None | Some("\"\""));
            let old = spec.value.as_deref().and_then(unquote);
            let text = with_line_breaks(first.to_owned(), &old.unwrap_or_default());
            Ok((!(text.is_empty() && plain)).then(|| quote(&text)))
        }
        Widget::Ron => {
            let old = spec.value.as_deref().unwrap_or_default();
            let (_, by) = outdent(old);
            let by = if old.contains('\n') { &*by } else { "        " };
            Ok(Some(with_line_breaks(indent(first.trim(), by), old)))
        }
        // It is chosen, not typed.
        Widget::Resource(_) => Ok(spec.value.clone()),
    }
}

/// A property that instances can have, as the type that has it knows it.
fn override_info(name: &str) -> Option<&'static PropertyInfo> {
    node_types().iter().find_map(|t| t.property(name))
}

/// The value of a row as [`specs`] has it.
fn value(scene: &SceneText, node: &NodeText, field: &str) -> Option<String> {
    match field {
        "name" => Some(shown_name(node)),
        _ => field_value(scene, owner(scene, node.uid(), field), field),
    }
}

/// The node that has the field of a row: shared ones are in the root.
fn owner(scene: &SceneText, node: NodeUid, field: &str) -> NodeUid {
    match field.starts_with(RESOURCES) {
        true => scene.root().uid(),
        false => node,
    }
}

/// Makes the rows of properties that may be meshes or materials.
struct Rows<'a> {
    /// The `resources` of the root.
    resources: &'a str,
    out: Vec<Spec>,
    /// The names of the shared ones that are used.
    shared: Vec<String>,
}

impl Rows<'_> {
    /// Adds the row of a property, and one for each value in a mesh or material.
    /// `unset` is what the first choice for one is called.
    fn add(&mut self, mut row: Spec, unset: &str) {
        let Widget::Resource(of) = row.widget else {
            self.out.push(row);
            return;
        };
        let types = resource_types_3d().iter().filter(|t| t.of == of);
        let types = types.map(|t| t.name.to_owned());
        let names = map_entries(self.resources).into_iter();
        let names = names.filter(|(_, r)| {
            let entry = type_in(&self.resources[r.clone()]);
            entry.is_some_and(|t| t.of == of)
        });
        let names = names.map(|(name, _)| format!("#{name}"));
        let all = std::iter::once(unset.to_owned()).chain(types).chain(names);
        row.choices = all.collect();
        let choice = texts(&row.widget, row.value.as_deref()).and_then(|mut t| t.pop());
        let is_there = choice.is_some_and(|c| c.is_empty() || row.choices.contains(&c));
        if !is_there {
            // A name of nothing.
            row.widget = Widget::Ron;
        }
        let (name, section, depth) = (row.name.clone(), row.section.clone(), row.depth);
        let value = row.value.clone().filter(|_| is_there);
        self.out.push(row);
        let Some(value) = value else {
            return;
        };
        match name_in(&value) {
            Some(name) if !self.shared.contains(&name) => self.shared.push(name),
            Some(_) => {}
            None => self.inside(&value, &name, &section, depth + 1),
        }
    }

    /// The values in a mesh or material.
    fn inside(&mut self, map: &str, above: &str, section: &str, depth: usize) {
        let Some(resource_type) = type_in(map) else {
            return;
        };
        let row = |name: &str| Spec {
            section: section.to_owned(),
            name: format!("{above}/{name}"),
            widget: Widget::Ron,
            value: entry_at(map, &[name]),
            default: None,
            explicit: false,
            choices: Vec::new(),
            depth,
        };
        for p in resource_type.properties {
            let mut row = row(p.name);
            row.widget = widget_3d(p.kind, row.value.as_deref());
            row.default = Some(Cow::Borrowed(p.default));
            self.add(row, NONE);
        }
        // So that nothing is hidden.
        for (name, _) in map_entries(map) {
            if name != "type" && resource_type.property(&name).is_none() {
                self.out.push(row(&name));
            }
        }
    }

    /// The rows of the shared ones that were used up to now, and of those that
    /// they use themselves.
    fn add_shared(&mut self) {
        let mut next = 0;
        while let Some(name) = self.shared.get(next).cloned() {
            next += 1;
            if check_name(&name).is_err() {
                continue; // no field can lead to it
            }
            let above = format!("{RESOURCES}{name}");
            if self
                .out
                .iter()
                .any(|s| s.name.starts_with(&format!("{above}/")))
            {
                continue;
            }
            if let Some(map) = entry_at(self.resources, &[&name]) {
                self.inside(&map, &above, &format!("Shared: {name}"), 0);
            }
        }
    }
}

/// What a list says for no mesh and no material.
const NONE: &str = "(none)";

/// The rows for the `properties` of a 3D node.
///
/// What an instance has without them is in its own file.
fn specs_3d(
    scene: &SceneText,
    node: &NodeText,
    node_type: &NodeType3D,
    instances: &Instances,
) -> Vec<Spec> {
    let explicit = node.desc().instance.is_some();
    let of_file = |name: &str| instances.property(node, name).filter(|_| explicit);
    let has = |name: &str| node.entry("properties", name).is_some();
    let in_files = node_type.properties.iter().filter(|p| p.in_files);
    let row = |p: &Property3D| {
        let value = node.entry("properties", p.name).map(str::to_owned);
        // The angles are not the default if there is a quaternion.
        let turned = match p.name {
            "quaternion" => has("rotation_degrees") || of_file("rotation_degrees").is_some(),
            "rotation_degrees" => has("quaternion") || of_file("quaternion").is_some(),
            _ => false,
        };
        let widget = widget_3d(p.kind, value.as_deref());
        let of_file = match widget {
            Widget::Resource(_) => None,
            _ => of_file(p.name),
        };
        let default = of_file.map_or(Cow::Borrowed(p.default), Cow::Owned);
        Spec {
            section: match explicit {
                true => CHANGES.to_owned(),
                false => p.section.to_owned(),
            },
            name: format!("{PROPERTIES}{}", p.name),
            widget,
            value,
            default: (!turned).then_some(default),
            explicit,
            choices: Vec::new(),
            depth: 0,
        }
    };
    let mut rows = Rows {
        resources: scene.root().field("resources").unwrap_or_default(),
        out: Vec::new(),
        shared: Vec::new(),
    };
    let mut section = "";
    for p in in_files {
        if p.section != section && !explicit {
            rows.add_shared();
        }
        section = p.section;
        // Its names and paths mean nothing here, so only the type is shown.
        let unset = instances.resource_type(node, p.name).filter(|_| explicit);
        let unset = unset.map(|t| format!("({t})"));
        rows.add(row(p), unset.as_deref().unwrap_or(NONE));
    }
    rows.add_shared();
    rows.out
}

/// Whether the root shows its `resources`, also to make the first one.
fn has_resources(scene: &SceneText, node: &NodeText) -> bool {
    let shows_meshes = |n: &NodeText| type_name(n) == "MeshInstance3D";
    node.uid() == scene.root().uid()
        && (node.field("resources").is_some() || scene.nodes().any(|n| shows_meshes(n)))
}

/// The section for what an instance has in place of what its file says.
const CHANGES: &str = "Changes to the instance";

/// The rows for a node.
fn specs(scene: &SceneText, node: &NodeText, instances: &Instances) -> Vec<Spec> {
    let desc = node.desc();
    let own = |name: &str| node.field(name).map(str::to_owned);
    let mut out = vec![Spec {
        section: String::new(),
        name: "name".to_owned(),
        widget: Widget::Name,
        value: Some(shown_name(node)),
        default: None,
        explicit: true,
        choices: Vec::new(),
        depth: 0,
    }];
    let explicit = desc.instance.is_some();
    let type_3d = instances.type_of(node).and_then(|t| node_type_3d(&t));
    let mut rows_3d = type_3d.map_or(Vec::new(), |t| specs_3d(scene, node, t, instances));
    if !explicit {
        out.append(&mut rows_3d);
    }
    let row = |section: &str, info: &PropertyInfo| {
        let value = own(info.name);
        let flag = matches!(info.kind, PropertyKind::Bool);
        Spec {
            section: section.to_owned(),
            name: info.name.to_owned(),
            widget: widget(info.kind, value.as_deref()),
            value,
            // What an instance has without the field is in its own file.
            default: info
                .default
                .filter(|_| !explicit || flag)
                .map(Cow::Borrowed),
            explicit,
            choices: Vec::new(),
            depth: 0,
        }
    };
    if explicit {
        let file = PropertyInfo {
            name: "instance",
            kind: PropertyKind::File(SCENES),
            default: None,
        };
        out.push(row("Instance", &file));
        let shared = rows_3d.iter().position(|s| s.name.starts_with(RESOURCES));
        let mut shared = rows_3d.split_off(shared.unwrap_or(rows_3d.len()));
        out.append(&mut rows_3d);
        for name in INSTANCE_OVERRIDES {
            if let Some(info) = override_info(name).filter(|_| has_field(node, name, instances)) {
                out.push(row(CHANGES, info));
            }
        }
        out.append(&mut shared);
    } else if let Some(info) = rge::rge_core::node_type(type_name(node)) {
        for section in info.sections {
            for property in section.properties {
                out.push(row(section.title, property));
            }
        }
    }
    let ron = |section: &str, name: String| Spec {
        section: section.to_owned(),
        widget: Widget::Ron,
        value: value(scene, node, &name),
        name,
        default: None,
        explicit: true,
        choices: Vec::new(),
        depth: 0,
    };
    if has_resources(scene, node) {
        out.push(ron("Shared meshes and materials", "resources".to_owned()));
    }
    // Everything else in the file, so that nothing is hidden.
    let known: HashSet<String> = out.iter().map(|s| s.name.clone()).collect();
    let entries = node.entries("properties").into_iter();
    let entries: Vec<String> = entries.map(|(k, _)| format!("{PROPERTIES}{k}")).collect();
    let fields = node.field_names().map(str::to_owned);
    let fields = fields.filter(|name| match &**name {
        // The version comes by itself.
        "type" | "children" | "instance" | "format" => false,
        "properties" => entries.is_empty(),
        _ => true,
    });
    let others: Vec<String> = fields.chain(entries.iter().cloned()).collect();
    for name in others.into_iter().filter(|name| !known.contains(name)) {
        out.push(ron("Other fields in the file", name));
    }
    out
}

// ---------------------------------------------------------------------------
// The panel
// ---------------------------------------------------------------------------

impl Spec {
    /// What the row is called.
    fn title(&self) -> &str {
        let after = self.name.rfind('/').map_or(0, |i| i + 1);
        &self.name[after..]
    }

    /// Its value after one of the choices for a mesh or a material was made.
    fn chosen(&self, scene: &SceneText, choice: &str) -> Result<Option<String>, String> {
        if choice.starts_with('#') {
            return Ok(Some(quote(choice)));
        }
        let Some(new) = resource_type_3d(choice) else {
            return Ok(None);
        };
        let old = self.value.as_deref().filter(|v| v.starts_with('{'));
        // What both types have stays.
        let keeps = |name: &str, value: &str| {
            let property = new.property(name);
            property.is_some_and(|p| check_3d(p, value).is_ok())
        };
        scene
            .with_type(old.unwrap_or("{}"), choice, keeps)
            .map(Some)
    }
}

impl Inspector {
    pub fn new(tree: &mut SceneTree, me: NodeId) -> Self {
        let texture = tree.textures.create_rgba(1, 1, vec![0; 4], false);
        let icon = Node::sprite("TypeIcon", texture, Vec2::splat(16.0));
        let icon = tree.add_child(me, icon);
        ui::from_corner(tree, icon);
        let title = tree.add_child(me, label("NodeType", "", "TitleLabel"));
        let subtitle = label("Selected", "", "DimLabel").with_align(HAlign::Right);
        let subtitle = tree.add_child(me, subtitle);
        let scroll = Node::scroll_container("Properties", Vec2::ONE).with_follow_focus(true);
        let scroll = tree.add_child(me, scroll);
        let content = Node::rect("Rows", Vec2::ONE, ui::NOTHING);
        let content = tree.add_child(scroll, content);
        let problems = tree.add_child(content, label("NodeProblems", "", "ErrorLabel"));
        let open = tree.add_child(content, button("OpenInstance", "Open scene", ""));
        tree.connect(open, "pressed", me, "field/open");
        Self {
            icon,
            title,
            subtitle,
            scroll,
            content,
            problems,
            open,
            rect: Rect2::default(),
            node: None,
            sections: Vec::new(),
            folded: HashSet::new(),
            rows: Vec::new(),
            drafts: Vec::new(),
            generation: 0,
            editing: None,
            popup: false,
            popup_before: false,
            escaped: false,
        }
    }

    /// Whether a list is open: the mouse is for it.
    pub(crate) fn has_popup(&self) -> bool {
        self.popup
    }

    /// The controls of a property, for tests.
    pub fn field(&self, name: &str) -> Option<&[NodeId]> {
        let row = self.rows.iter().find(|r| r.spec.name == name)?;
        Some(&row.parts)
    }

    /// Why what was typed for a property cannot be used.
    pub fn field_error(&self, name: &str) -> Option<&str> {
        let row = self.rows.iter().find(|r| r.spec.name == name)?;
        row.error.as_deref()
    }

    /// The button that resets a property.
    pub fn reset_button(&self, name: &str) -> Option<NodeId> {
        Some(self.rows.iter().find(|r| r.spec.name == name)?.reset)
    }

    fn current(&self, tree: &SceneTree) -> Option<(usize, usize)> {
        let id = tree.focused()?;
        let editing = tree.line_edit(id).is_some_and(|e| e.is_editing())
            || tree.text_edit(id).is_some_and(|e| e.is_editing());
        let mut rows = self.rows.iter().enumerate().filter(|_| editing);
        rows.find_map(|(i, r)| Some((i, r.parts.iter().position(|&p| p == id)?)))
    }

    /// Something typed that cannot be used, and why.
    pub(crate) fn unfinished(
        &self,
        tree: &SceneTree,
        scene: &SceneText,
    ) -> Option<(Typed, String)> {
        let row = self.rows.iter().find_map(|r| {
            let error = r.error.as_ref().filter(|_| r.typed(tree) != r.texts)?;
            Some((self.node?, &r.spec.name, error))
        });
        let mut drafts = self.drafts.iter().filter(|d| {
            let node = scene.node(d.node);
            node.is_some_and(|n| value(scene, n, &d.field) == d.value)
        });
        let draft = || drafts.next().map(|d| (d.node, &d.field, &d.error));
        let (node, field, error) = row.or_else(draft)?;
        Some((
            Typed::Field(node, field.clone()),
            format!("{field}: {error}"),
        ))
    }

    /// Another scene comes: nothing of this one is remembered.
    pub(crate) fn forget(&mut self) {
        self.drafts.clear();
        self.rows.iter_mut().for_each(|r| r.error = None);
    }

    /// Shows the values again instead of what cannot be used.
    pub(crate) fn drop_typed(&mut self, tree: &mut SceneTree) {
        self.drafts.clear();
        for row in self.rows.iter_mut().filter(|r| r.error.is_some()) {
            row.error = None;
            row.restore(tree);
        }
    }

    /// Keeps what cannot be used for when its node is shown again.
    fn keep_typed(&mut self, tree: &SceneTree) {
        let Some(node) = self.node else {
            return;
        };
        for row in &mut self.rows {
            let typed = row.typed(tree);
            if let Some(error) = row.error.take().filter(|_| typed != row.texts) {
                self.drafts.push(Draft {
                    node,
                    field: row.spec.name.clone(),
                    value: row.spec.value.clone(),
                    typed,
                    error,
                });
            }
        }
    }

    /// Shows what was typed before for the node that is shown again.
    fn type_kept(&mut self, tree: &mut SceneTree) {
        let shown = self.node;
        let kept = self.drafts.extract_if(.., |d| Some(d.node) == shown);
        for draft in kept {
            let same = |r: &&mut Row| (&r.spec.name, &r.spec.value) == (&draft.field, &draft.value);
            if let Some(row) = self.rows.iter_mut().find(same)
                && row.parts.len() == draft.typed.len()
            {
                row.show(tree, &draft.typed);
                row.error = Some(draft.error);
            }
        }
    }

    /// Makes the rows of another node.
    fn build(&mut self, tree: &mut SceneTree, me: NodeId, specs: Vec<Spec>) {
        for row in self.rows.drain(..) {
            let all = [row.label, row.reset, row.message];
            let more = row.parts.into_iter().chain(row.names).chain(row.extra);
            all.into_iter()
                .chain(more)
                .for_each(|id| tree.queue_free(id));
        }
        for (_, id, _) in self.sections.drain(..) {
            tree.queue_free(id);
        }
        self.editing = None;
        self.generation += 1;
        let generation = self.generation;
        for (i, spec) in specs.into_iter().enumerate() {
            let method = |what: &str| format!("field/{generation}/{i}/{what}");
            if !spec.section.is_empty() && self.sections.last().is_none_or(|s| s.0 != spec.section)
            {
                let head = button("Section", "", "SectionButton");
                let head = tree.add_child(self.content, head);
                tree.connect(head, "pressed", me, &method("fold"));
                let text = tree.add_child(head, label("Title", "", "SectionLabel"));
                self.sections.push((spec.section.clone(), head, text));
            }
            let mut add = |node: Node| tree.add_child(self.content, node);
            let title = add(label("Property", spec.title(), "DimLabel"));
            let size = Vec2::new(60.0, FIELD);
            let mut names = Vec::new();
            let mut extra = None;
            let line = |name: &str| Node::line_edit(name, "", size);
            let parts = match &spec.widget {
                Widget::Name | Widget::Text => vec![add(line("Value"))],
                Widget::Numbers { parts, .. } => {
                    names = parts
                        .iter()
                        .filter(|n| !n.is_empty())
                        .map(|n| add(label("Part", n, "DimLabel")))
                        .collect();
                    parts.iter().map(|n| add(line(n))).collect()
                }
                Widget::Check => vec![add(Node::check_box("Value", "", size))],
                Widget::Options { names, .. } => {
                    vec![add(Node::option_button("Value", names.to_vec(), size))]
                }
                Widget::Resource(_) => {
                    let choices = spec.choices.clone();
                    vec![add(Node::option_button("Value", choices, size))]
                }
                Widget::Color => {
                    extra = Some(add(Node::rect("Swatch", size, ui::NOTHING)));
                    vec![add(line("Value"))]
                }
                Widget::File(_) => {
                    extra = Some(add(button("Browse", "...", "")));
                    vec![add(line("Value"))]
                }
                Widget::LongText | Widget::Ron => {
                    extra = Some(add(button("Apply", "Apply", "PrimaryButton")));
                    vec![add(Node::text_edit("Value", "", size))]
                }
            };
            let reset = add(button("Reset", "×", "FlatButton"));
            let message = add(label("Message", "", "ErrorLabel"));
            tree.connect(reset, "pressed", me, &method("reset"));
            match &spec.widget {
                Widget::Check => tree.connect(parts[0], "pressed", me, &method("toggle")),
                Widget::Options { .. } | Widget::Resource(_) => {
                    tree.connect(parts[0], "item_selected", me, &method("choose"));
                }
                _ => {}
            }
            if let Some(id) = extra {
                let what = match spec.widget {
                    Widget::File(_) => "browse",
                    _ => "apply",
                };
                if !matches!(spec.widget, Widget::Color) {
                    tree.connect(id, "pressed", me, &method(what));
                }
            }
            self.rows.push(Row {
                spec,
                texts: Vec::new(),
                label: title,
                parts,
                names,
                extra,
                reset,
                message,
                error: None,
            });
        }
    }

    /// Shows the value of a row, unless something is typed there that is not
    /// taken over yet.
    fn fill(&mut self, tree: &mut SceneTree, i: usize, spec: Spec, fresh: bool) {
        let editing = self.editing.is_some_and(|e| e.0 == i);
        let row = &mut self.rows[i];
        let same = !fresh && row.spec.value == spec.value;
        row.spec = spec;
        if same && (editing || row.error.is_some()) {
            return;
        }
        row.error = None;
        let value = row.spec.value.as_deref().or(row.spec.default.as_deref());
        row.texts = texts(&row.spec.widget, value)
            .or_else(|| texts(&row.spec.widget, None))
            .unwrap_or_default();
        row.restore(tree);
    }

    /// Puts everything where it belongs.
    fn arrange(&mut self, tree: &mut SceneTree, instance: bool, problems: &str) {
        let r = self.rect;
        let header = Rect2::new(r.position, Vec2::new(r.size.x, HEADER));
        let at = header.position + Vec2::new(10.0, 10.0);
        place(tree, self.icon, Rect2::new(at, Vec2::splat(16.0)));
        let text = Rect2::new(
            header.position + Vec2::new(33.0, 0.0),
            header.size - Vec2::new(43.0, 0.0),
        );
        place(tree, self.title, text);
        place(tree, self.subtitle, text);
        let below = Rect2::new(
            r.position + Vec2::new(0.0, HEADER),
            (r.size - Vec2::new(0.0, HEADER)).max(Vec2::ZERO),
        );
        place(tree, self.scroll, below);

        let width = r.size.x - 10.0;
        let left = 10.0;
        let middle = (width * 0.4).clamp(70.0, 170.0).round();
        let end = width - RESET;
        let mut y = 2.0;
        let wrapped = ui::wrap(tree, problems, width - 2.0 * left);
        set_text(tree, self.problems, &wrapped);
        show(tree, self.problems, !wrapped.is_empty());
        if !wrapped.is_empty() {
            let height = ui::text_height(tree, &wrapped);
            let at = Vec2::new(left, y);
            place(
                tree,
                self.problems,
                Rect2::new(at, Vec2::new(width, height)),
            );
            y += height + 8.0;
        }
        show(tree, self.open, instance);

        let mut section = "";
        let mut heads = self.sections.iter();
        let editing = self.editing.map(|e| e.0);
        for (i, row) in self.rows.iter().enumerate() {
            if row.spec.section != section {
                section = &row.spec.section;
                if let Some((title, head, text)) = heads.next() {
                    y += 6.0;
                    let mark = if self.folded.contains(title) {
                        "+"
                    } else {
                        "–"
                    };
                    set_text(tree, *text, &format!("{mark}  {title}"));
                    let inside = Vec2::new(width - 24.0, 24.0);
                    place(tree, *text, Rect2::new(Vec2::new(8.0, 0.0), inside));
                    place(
                        tree,
                        *head,
                        Rect2::new(Vec2::new(4.0, y), Vec2::new(width - 8.0, 24.0)),
                    );
                    y += 28.0;
                }
            }
            let shown = !self.folded.contains(&row.spec.section);
            let is_set = row.spec.value.is_some() && row.spec.widget != Widget::Name;
            let all = [row.label].into_iter().chain(row.parts.iter().copied());
            for id in all.chain(row.names.iter().copied()).chain(row.extra) {
                show(tree, id, shown);
            }
            let removable = is_set && row.spec.name != "instance";
            show(tree, row.reset, shown && removable);
            show(tree, row.message, shown && row.error.is_some());
            if !shown {
                continue;
            }
            row.style(tree, is_set);
            let box_at = |x: f32, y: f32, w: f32| {
                Rect2::new(
                    Vec2::new(x.round(), y),
                    Vec2::new(w.max(8.0).round(), FIELD),
                )
            };
            let start = left + 12.0 * row.spec.depth as f32;
            let name = ui::fit(tree, row.spec.title(), ui::FONT_SIZE, middle - start - 6.0);
            set_text(tree, row.label, &name);
            place(tree, row.label, box_at(start, y, middle - start));
            place(tree, row.reset, box_at(end + 2.0, y, RESET - 6.0));
            let field = end - middle;
            match row.spec.widget {
                Widget::Numbers { parts, .. } if parts.len() > 1 => {
                    let gap = 6.0;
                    let title = if parts.len() == 4 || parts[0] == "x" {
                        12.0
                    } else {
                        28.0
                    };
                    let part = (field - gap) * 0.5;
                    for (i, &id) in row.parts.iter().enumerate() {
                        let x = middle + (part + gap) * (i % 2) as f32;
                        let y = y + (ROW - 2.0) * (i / 2) as f32;
                        place(tree, row.names[i], box_at(x, y, title));
                        place(tree, id, box_at(x + title, y, part - title));
                    }
                    y += (ROW - 2.0) * (parts.len().div_ceil(2) - 1) as f32;
                }
                Widget::Color => {
                    if let Some(id) = row.extra {
                        let color = row
                            .texts
                            .first()
                            .and_then(|t| to_color(t).or_else(|| to_color(&quote(t))));
                        ui::set_color(tree, id, color.unwrap_or(ui::NOTHING));
                        place(tree, id, box_at(middle, y, FIELD));
                    }
                    let x = middle + FIELD + 5.0;
                    place(tree, row.parts[0], box_at(x, y, end - x));
                }
                Widget::File(_) => {
                    if let Some(id) = row.extra {
                        place(tree, id, box_at(end - 28.0, y, 28.0));
                    }
                    place(tree, row.parts[0], box_at(middle, y, field - 33.0));
                }
                Widget::LongText | Widget::Ron => {
                    let typed = tree.text_edit_text(row.parts[0]).unwrap_or_default();
                    let changed = row.texts.first() != Some(&typed);
                    if let Some(id) = row.extra {
                        show(tree, id, changed && editing == Some(i));
                        place(tree, id, box_at(end - 62.0, y, 62.0));
                    }
                    let lines = typed.split('\n').count().min(12);
                    let line = tree
                        .text_edit(row.parts[0])
                        .map_or(18.0, |e| e.line_height());
                    // With the space above and below the text.
                    let height = (lines as f32 * line).ceil() + 14.0;
                    y += ROW - 3.0;
                    let at =
                        Rect2::new(Vec2::new(left, y), Vec2::new((end - left).max(8.0), height));
                    place(tree, row.parts[0], at);
                    y += height + 4.0 - ROW;
                }
                _ => place(tree, row.parts[0], box_at(middle, y, field)),
            }
            y += ROW;
            if let Some(error) = &row.error {
                let text = ui::wrap(tree, error, end - left);
                set_text(tree, row.message, &text);
                let height = ui::text_height(tree, &text);
                let at = Rect2::new(Vec2::new(left, y - 2.0), Vec2::new(field, height));
                place(tree, row.message, at);
                y += height + 5.0;
            }
            if row.spec.name == "instance" && instance {
                place(tree, self.open, box_at(middle, y, field));
                y += ROW;
            }
        }
        let size = Vec2::new(width, y + 12.0);
        place(tree, self.content, Rect2::new(Vec2::ZERO, size));
    }
}

impl Row {
    /// What is in its fields now.
    fn typed(&self, tree: &SceneTree) -> Vec<String> {
        let text = |&id: &NodeId| {
            let line = tree.line_edit_text(id).map(str::to_owned);
            line.or_else(|| tree.text_edit_text(id))
        };
        match self.spec.widget {
            Widget::Check | Widget::Options { .. } | Widget::Resource(_) => self.texts.clone(),
            _ => self.parts.iter().filter_map(text).collect(),
        }
    }

    /// Shows the value again instead of what was typed.
    fn restore(&mut self, tree: &mut SceneTree) {
        self.show(tree, &self.texts);
        // Controls change line breaks and tabs. That is nothing typed.
        self.texts = self.typed(tree);
    }

    fn show(&self, tree: &mut SceneTree, texts: &[String]) {
        for (&id, text) in self.parts.iter().zip(texts) {
            match &self.spec.widget {
                Widget::Check => tree.set_button_pressed(id, text == "true"),
                Widget::Options { names, .. } => {
                    let index = names.iter().position(|n| n == text);
                    tree.select_option(id, index.map_or(-1, |i| i as i32));
                }
                Widget::Resource(_) => {
                    let index = self.spec.choices.iter().position(|c| c == text);
                    tree.select_option(id, index.unwrap_or(0) as i32);
                }
                Widget::LongText | Widget::Ron => {
                    if tree.text_edit_text(id).as_ref() != Some(text) {
                        tree.set_text_edit_text(id, text);
                        if let Some(edit) = tree.text_edit_mut(id) {
                            edit.clear_undo_history();
                        }
                    }
                }
                _ => {
                    if tree.line_edit_text(id) != Some(text) {
                        tree.set_line_edit_text(id, text);
                    }
                }
            }
        }
    }

    /// Bright if the file has the field, red if something is wrong.
    fn style(&self, tree: &mut SceneTree, is_set: bool) {
        let bad = self.error.is_some();
        let set = is_set || self.spec.widget == Widget::Name;
        let style = |good: &'static str, dim: &'static str, wrong: &'static str| match (bad, set) {
            (true, _) => wrong,
            (_, true) => good,
            _ => dim,
        };
        ui::set_style(
            tree,
            self.label,
            style("BrightLabel", "DimLabel", "ErrorLabel"),
        );
        for &id in &self.parts {
            let name = match self.spec.widget {
                Widget::Check => continue,
                Widget::Options { .. } | Widget::Resource(_) => style("", "DimOption", ""),
                Widget::LongText | Widget::Ron => style("", "DimText", "BadText"),
                _ => style("", "DimField", "BadField"),
            };
            ui::set_style(tree, id, name);
        }
    }
}

impl Editor {
    pub fn inspector(&self) -> &Inspector {
        &self.inspector
    }

    pub(crate) fn show_inspector(&mut self, ctx: &mut Ctx) {
        let tree = &mut *ctx.tree;
        let document = self.document.as_ref();
        let node = self.selected();
        let text = document.and_then(|d| d.scene().node(node?));
        let instances = Instances::new(document.map_or(Path::new(""), |d| d.base_dir()));
        let specs = document
            .zip(text)
            .map(|(d, t)| specs(d.scene(), t, &instances));
        let specs = specs.unwrap_or_default();
        let panel = &mut self.inspector;
        panel.rect = self.rects.inspector;
        let shape = |s: &Spec| {
            let (section, name) = (s.section.clone(), s.name.clone());
            (section, name, s.widget, s.choices.clone())
        };
        let same = panel.rows.len() == specs.len()
            && panel
                .rows
                .iter()
                .zip(&specs)
                .all(|(a, b)| shape(&a.spec) == shape(b));
        if panel.node != node {
            tree.set_scroll(panel.scroll, Vec2::ZERO);
        }
        let same = same && panel.node == node;
        if !same {
            panel.keep_typed(tree);
        }
        panel.node = node;
        if !same {
            panel.build(tree, self.nodes.me, specs.clone());
        }
        for (i, spec) in specs.into_iter().enumerate() {
            panel.fill(tree, i, spec, !same);
        }
        if !same {
            panel.type_kept(tree);
        }

        let (icon, title) = match text {
            Some(t) if t.desc().instance.is_some() => ("scene", "Instance"),
            Some(t) => (type_name(t), type_name(t)),
            None => ("", ""),
        };
        let count = document.map_or(0, |d| d.selection().len());
        let subtitle = match (count, document) {
            (_, None) => String::new(),
            (0, _) => "Nothing is selected".to_owned(),
            (1, _) => String::new(),
            (n, _) => format!("the last of {n}"),
        };
        set_text(tree, panel.title, title);
        set_text(tree, panel.subtitle, &subtitle);
        show(tree, panel.icon, text.is_some());
        let picture = self.icons.get(icon);
        if let Some(NodeKind::Sprite2D { texture, .. }) =
            tree.node_mut(panel.icon).map(|n| &mut n.kind)
        {
            *texture = picture;
        }
        let problems: Vec<&str> = self
            .problems
            .iter()
            .filter(|p| Some(p.0) == node)
            .map(|p| &*p.1)
            .collect();
        let instance = text.is_some_and(|t| t.desc().instance.is_some());
        panel.arrange(tree, instance, &problems.join("\n"));
    }

    /// Takes over what was typed in a field that is not edited any more.
    pub(crate) fn poll_fields(&mut self, ctx: &mut Ctx) {
        let tree = &*ctx.tree;
        let panel = &mut self.inspector;
        let open = panel.rows.iter().any(|r| {
            let list = r.parts.first().and_then(|&id| tree.option_button(id));
            list.is_some_and(|o| o.is_open())
        });
        panel.popup = open || panel.popup_before;
        panel.popup_before = open;

        panel.escaped = false;
        let now = panel.current(tree);
        let before = std::mem::replace(&mut panel.editing, now);
        let input = &tree.input;
        let escape = input.is_key_just_pressed(Key::Escape)
            || input.text_events().contains(&TextEvent::Escape);
        let enter = input.text_events().contains(&TextEvent::Enter);
        if escape {
            // What cannot be used goes away, also in fields left before.
            let left = before.filter(|_| before != now).map(|b| b.0);
            for (i, row) in panel.rows.iter_mut().enumerate() {
                if Some(i) == left || (now.is_none() && row.error.is_some()) {
                    panel.escaped = true;
                    row.error = None;
                    row.restore(ctx.tree);
                    self.stale = true;
                }
            }
            if panel.escaped {
                self.say("");
            }
        } else if enter
            && let Some((row, _)) = now
            && self.enter_applies(ctx, row)
        {
            let id = self.inspector.rows[row].parts[0];
            match self.commit_row(ctx, row) {
                Ok(()) => ctx.tree.release_focus(),
                Err(text) => {
                    self.fail(text);
                    if let Some(edit) = ctx.tree.text_edit_mut(id) {
                        let column = edit.text().chars().count();
                        edit.set_caret(0, column);
                    }
                }
            }
        } else if let Some((row, part)) = before.filter(|_| before != now)
            && let Err(text) = self.commit_row(ctx, row)
        {
            self.fail(text);
            if enter && now.is_none() {
                // Typing goes on: it is not done yet.
                let id = self.inspector.rows[row].parts[part];
                ctx.tree.edit_line(id);
                self.inspector.editing = self.inspector.current(ctx.tree);
                return;
            }
        }
        let Some((row, part)) = now else {
            return;
        };
        let input = ctx.input();
        let clicked = input.is_mouse_button_just_pressed(MouseButton::Left);
        let tab = input.is_key_just_pressed(Key::Tab);
        let back = ui::held(input, ui::SHIFT);
        let rows = &self.inspector.rows;
        let id = rows[row].parts[part];
        if matches!(rows[row].spec.widget, Widget::LongText | Widget::Ron) {
            // It grows with its text, and shows whether there is something to
            // apply.
            self.stale = true;
        } else if tab {
            self.next_field(ctx, id, back);
        } else if clicked && before != now {
            // A number is mostly typed anew.
            let numbers = matches!(rows[row].spec.widget, Widget::Numbers { .. });
            if let Some(edit) = ctx.tree.line_edit_mut(id).filter(|_| numbers) {
                edit.select_all();
            }
        }
    }

    /// Whether Enter takes over a value in RON: it is one line, and nothing in
    /// it is still open. With Shift it is always a new line.
    fn enter_applies(&self, ctx: &mut Ctx, row: usize) -> bool {
        let row = &self.inspector.rows[row];
        let id = row.parts[0];
        if row.spec.widget != Widget::Ron || ui::held(ctx.input(), ui::SHIFT) {
            return false;
        }
        let text = ctx.tree.text_edit_text(id).unwrap_or_default();
        // The control has made a new line of it.
        let Some((before, after)) = text.split_once('\n') else {
            return false;
        };
        let line = format!("{before}{}", after.trim_start());
        if after.contains('\n') || is_open(&line) {
            return false;
        }
        ctx.tree.set_text_edit_text(id, &line);
        true
    }

    /// Goes on typing in the next field.
    fn next_field(&mut self, ctx: &mut Ctx, from: NodeId, back: bool) {
        let folded = &self.inspector.folded;
        let rows = self.inspector.rows.iter();
        let shown = rows.filter(|r| !folded.contains(&r.spec.section));
        let fields = shown.flat_map(|r| r.parts.iter().copied());
        let fields: Vec<NodeId> = fields
            .filter(|&id| ctx.tree.line_edit(id).is_some())
            .collect();
        let Some(i) = fields.iter().position(|&f| f == from) else {
            return;
        };
        let count = fields.len();
        let next = fields[(i + if back { count - 1 } else { 1 }) % count];
        if let Err(text) = self.commit_pending(ctx) {
            self.fail(text);
        }
        ctx.tree.unedit_line(from);
        ctx.tree.edit_line(next);
        if let Some(edit) = ctx.tree.line_edit_mut(next) {
            edit.select_all();
        }
        self.inspector.editing = self.inspector.current(ctx.tree);
    }

    /// Takes over what is being typed, before something else happens. An error
    /// says why that is not possible; the scene is as it was then.
    pub(crate) fn commit_pending(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        self.commit_name(ctx)?;
        match self.inspector.editing {
            Some((row, _)) => self.commit_row(ctx, row),
            None => Ok(()),
        }
    }

    /// Puts the text cursor in the field of a property.
    pub(crate) fn edit_field(&mut self, ctx: &mut Ctx, field: &str) {
        self.show_inspector(ctx);
        let row = self.inspector.rows.iter().find(|r| r.spec.name == field);
        let Some(row) = row else {
            return;
        };
        if self.inspector.folded.remove(&row.spec.section) {
            self.stale = true;
        }
        let id = row.parts[0];
        match ctx.tree.text_edit(id).is_some() {
            true => ctx.tree.edit_text(id),
            false => ctx.tree.edit_line(id),
        }
        self.inspector.editing = self.inspector.current(ctx.tree);
    }

    fn commit_row(&mut self, ctx: &mut Ctx, i: usize) -> Result<(), String> {
        let Some(row) = self.inspector.rows.get(i) else {
            return Ok(());
        };
        let typed = row.typed(ctx.tree);
        if typed == row.texts {
            if self.inspector.rows[i].error.take().is_some() {
                self.stale = true;
            }
            return Ok(());
        }
        let result = read(&row.spec, &typed).and_then(|value| self.set_row(ctx, i, value));
        let row = &mut self.inspector.rows[i];
        row.error = result.as_ref().err().cloned();
        if result.is_ok() {
            // Also if it is the same value written in another way.
            row.restore(ctx.tree);
        }
        self.stale = true;
        result.map_err(|e| format!("{}: {e}", self.inspector.rows[i].spec.title()))
    }

    /// Changes the field of a row to a value in RON, or takes it out.
    fn set_row(&mut self, ctx: &mut Ctx, i: usize, value: Option<String>) -> Result<(), String> {
        let (Some(node), Some(row)) = (self.inspector.node, self.inspector.rows.get(i)) else {
            return Ok(());
        };
        let name = row.spec.name.clone();
        let (edit, label) = match row.spec.widget {
            Widget::Name => {
                let name = value.unwrap_or_default();
                (Edit::Rename { node, name }, "Rename".to_owned())
            }
            _ => {
                let scene = self.document.as_ref().map(|d| d.scene());
                let change = FieldChange {
                    node: scene.map_or(node, |s| owner(s, node, &name)),
                    field: name.clone(),
                    value,
                };
                (Edit::Set(vec![change]), format!("Set {}", row.spec.title()))
            }
        };
        let done = self.try_apply(ctx, edit, &label, None);
        done.map_err(|e| e.message)?;
        // The field shows what the scene has now: it may have been limited.
        let Some(document) = &self.document else {
            return Ok(());
        };
        let (scene, instances) = (document.scene(), Instances::new(document.base_dir()));
        let specs = scene.node(node).map(|n| specs(scene, n, &instances));
        let spec = specs.and_then(|s| s.into_iter().find(|s| s.name == name));
        if let Some(spec) = spec.filter(|s| s.widget == self.inspector.rows[i].spec.widget) {
            self.inspector.fill(ctx.tree, i, spec, true);
        }
        Ok(())
    }

    /// Undo while typing gives the old text back. `true` if there is nothing
    /// typed, and the document is meant.
    pub(crate) fn undo_in_field(&mut self, ctx: &mut Ctx, undo: bool) -> bool {
        let Some((i, _)) = self.inspector.editing else {
            return false;
        };
        let row = &mut self.inspector.rows[i];
        if matches!(row.spec.widget, Widget::LongText | Widget::Ron) {
            // It has an undo of its own.
            return false;
        }
        if row.typed(ctx.tree) == row.texts {
            return true;
        }
        if undo {
            row.error = None;
            row.restore(ctx.tree);
            self.stale = true;
            self.say("");
        }
        false
    }

    /// A button, check box or list of a row was used.
    pub(crate) fn field_event(&mut self, ctx: &mut Ctx, method: &str, args: &[Variant]) {
        if method == "open" {
            return self.run(ctx, Command::OpenInstance);
        }
        let mut parts = method.split('/');
        let mut number = || parts.next().and_then(|p| p.parse::<usize>().ok());
        let (Some(generation), Some(i)) = (number(), number()) else {
            return;
        };
        let what = parts.next().unwrap_or_default();
        if generation != self.inspector.generation as usize {
            return;
        }
        let Some(row) = self.inspector.rows.get(i) else {
            return;
        };
        let (spec, part) = (row.spec.clone(), row.parts[0]);
        self.say("");
        let value = match what {
            "fold" => {
                let title = spec.section;
                if !self.inspector.folded.remove(&title) {
                    self.inspector.folded.insert(title);
                }
                self.stale = true;
                None
            }
            "reset" => Some(None),
            "toggle" => {
                let on = ctx.tree.button_pressed(part);
                Some(Some(on.to_string()))
            }
            "choose" => {
                let index = args.first().and_then(Variant::as_int);
                let Some(index) = index.and_then(|i| usize::try_from(i).ok()) else {
                    return;
                };
                match (spec.widget, &self.document) {
                    (Widget::Options { names, .. }, _) => {
                        let name = names.get(index);
                        name.and_then(|n| read(&spec, &[(*n).to_owned()]).ok())
                    }
                    (Widget::Resource(_), Some(document)) => {
                        let choice = spec.choices.get(index);
                        choice.and_then(|c| spec.chosen(document.scene(), c).ok())
                    }
                    _ => return,
                }
            }
            "browse" => {
                if let (Some(node), Widget::File(extensions), Some(document)) =
                    (self.inspector.node, spec.widget, &self.document)
                {
                    let purpose = Purpose::Property {
                        node: owner(document.scene(), node, &spec.name),
                        field: spec.name,
                        extensions,
                    };
                    self.open_dialog(ctx, Kind::Files(purpose));
                }
                return;
            }
            // Leaving the text was enough.
            _ => None,
        };
        if let Some(value) = value {
            // The default need not be in the file.
            let default = spec.default.as_deref().filter(|_| !spec.explicit);
            let value = value.filter(|v| Some(&**v) != default);
            if let Err(text) = self.set_row(ctx, i, value) {
                self.inspector.rows[i].error = Some(text.clone());
                self.fail(text);
            }
            self.stale = true;
        }
        ctx.tree.release_focus();
    }

    /// Sets a file that was chosen in a dialog.
    pub(crate) fn set_file(&mut self, ctx: &mut Ctx, node: NodeUid, field: &str, path: &str) {
        let edit = Edit::Set(vec![FieldChange::new(node, field, quote(path))]);
        self.apply(ctx, edit, &format!("Set {field}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::file::from_text;

    fn spec(kind: PropertyKind, value: Option<&str>, default: Option<&'static str>) -> Spec {
        Spec {
            section: String::new(),
            name: "x".to_owned(),
            widget: widget(kind, value),
            value: value.map(str::to_owned),
            default: default.map(Cow::Borrowed),
            explicit: false,
            choices: Vec::new(),
            depth: 0,
        }
    }

    fn typed(spec: &Spec, texts: &[&str]) -> Result<Option<String>, String> {
        let texts: Vec<String> = texts.iter().map(|t| (*t).to_owned()).collect();
        read(spec, &texts)
    }

    #[test]
    fn numbers_are_read_as_people_type_them() {
        let vec = spec(PropertyKind::Vec2, Some("(1.50, -2)"), Some("(1, 1)"));
        assert_eq!(
            texts(&vec.widget, vec.value.as_deref()),
            Some(vec!["1.5".to_owned(), "-2".to_owned()])
        );
        let ok = |t: &[&str]| typed(&vec, t).expect("numbers");
        assert_eq!(ok(&["3,5", " .25 "]).as_deref(), Some("(3.5, 0.25)"));
        assert_eq!(ok(&["", "4"]).as_deref(), Some("(1, 4)"));
        assert_eq!(ok(&["", ""]), None);
        for bad in ["x", "1, 2, 3", "NaN", "inf", "1e999", "1)"] {
            assert!(typed(&vec, &[bad, "1"]).is_err(), "{bad}");
        }
        let layers = spec(PropertyKind::Layers, Some("0xffffffff"), Some("1"));
        assert_eq!(
            texts(&layers.widget, layers.value.as_deref()),
            Some(vec!["4294967295".to_owned()])
        );
        assert!(typed(&layers, &["1.5"]).is_err());
    }

    #[test]
    fn values_that_do_not_fit_are_shown_as_they_are() {
        for (kind, value) in [
            (PropertyKind::Vec2, "Some((1, 2))"),
            (PropertyKind::Bool, "yes"),
            (PropertyKind::Color, "\"red\""),
            (PropertyKind::Choice(&["left"]), "\"up\""),
            (PropertyKind::Text, "\"a\\nb\""),
        ] {
            assert_eq!(widget(kind, Some(value)), Widget::Ron, "{value}");
        }
        assert_eq!(
            widget(PropertyKind::Text, Some("r#\"a\"#")),
            Widget::Text,
            "raw strings are texts"
        );
    }

    #[test]
    fn colors_and_texts() {
        let color = spec(PropertyKind::Color, None, Some("\"#ffffff\""));
        assert_eq!(typed(&color, &["ff8800"]), Ok(Some("\"#ff8800\"".into())));
        assert_eq!(typed(&color, &["(1, 0, 0)"]), Ok(Some("(1, 0, 0)".into())));
        assert_eq!(typed(&color, &[""]), Ok(None));
        assert!(typed(&color, &["reddish"]).is_err());
        let text = spec(PropertyKind::Text, None, None);
        assert_eq!(typed(&text, &["a \"b\""]), Ok(Some(r#""a \"b\"""#.into())));
        assert_eq!(typed(&text, &[""]), Ok(None));
        let text = spec(PropertyKind::Text, None, Some("\"Master\""));
        assert_eq!(typed(&text, &[""]), Ok(Some("\"\"".into())));
    }

    /// An instance shows what its file says, through other instances too.
    #[test]
    fn instances_show_the_values_of_their_file() {
        let folder = std::env::temp_dir().join(format!("rge_inspector_{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder");
        let write = |name: &str, text: &str| std::fs::write(folder.join(name), text).expect(name);
        write(
            "eye.ron",
            r#"(name: "Eye", type: "Camera3D",
                properties: {"current": true, "scale": (2, 3, 4), "quaternion": (0, 1, 0, 0)})"#,
        );
        write(
            "more.ron",
            r#"(instance: "eye.ron",
                properties: {"rotation_degrees": (1, 2, 3), "fov": 50, "near": 0.1})"#,
        );
        let text = r#"(name: "A", instance: "more.ron", properties: {"fov": 60})"#;
        let document = from_text(text).expect("a scene");
        let scene = document.scene();
        let specs = specs(scene, scene.root(), &Instances::new(&folder));
        let _ = std::fs::remove_dir_all(&folder);
        let find = |name: &str| {
            let name = format!("{PROPERTIES}{name}");
            specs.iter().find(|s| s.name == name).expect("a row")
        };
        let shown = |name: &str| {
            let s = find(name);
            texts(&s.widget, s.value.as_deref().or(s.default.as_deref())).expect("fits")
        };
        assert_eq!(shown("current"), ["true"]);
        assert_eq!(shown("scale"), ["2", "3", "4"]);
        assert_eq!(shown("rotation_degrees"), ["1", "2", "3"]);
        assert_eq!(shown("quaternion"), [""; 4]);
        assert_eq!(shown("near"), ["0.1"]);
        assert_eq!(shown("fov"), ["60"]);
        assert_eq!(shown("position"), ["0", "0", "0"]);
        let typed = typed(find("scale"), &["4", "", ""]);
        assert_eq!(typed, Ok(Some("(4, 3, 4)".to_owned())));
    }

    #[test]
    fn long_values_keep_their_place_in_the_file() {
        let value = "[\n            \"  a\",\n                1,\n        ]";
        let list = spec(PropertyKind::Ron, Some(value), None);
        let shown = texts(&list.widget, Some(value)).expect("a text");
        assert_eq!(shown[0], "[\n    \"  a\",\n        1,\n]");
        assert_eq!(read(&list, &shown), Ok(Some(value.to_owned())));
    }

    #[test]
    fn every_field_of_the_file_has_a_row() {
        let document = from_text(
            r#"(name: "A", instance: "b.ron", position: (1, 2), radius: 5, meta: {"a": 1},
               children: [(name: "B", type: "Later3D", shape: None, fresh: true)])"#,
        );
        // Unknown fields are refused by the engine, unknown types are not.
        assert!(document.is_err());
        let document = from_text(
            r#"(name: "A", instance: "b.ron", position: (1, 2), radius: 5, meta: {"a": 1},
               children: [(name: "B", type: "Later3D", radius: 3)])"#,
        )
        .expect("a scene");
        let root = document.scene().root();
        let names = |node: &NodeText| {
            let specs = specs(document.scene(), node, &Instances::new(Path::new("")));
            let set = specs.into_iter().filter(|s| s.value.is_some());
            set.map(|s| (s.name, s.widget == Widget::Ron))
                .collect::<Vec<_>>()
        };
        let named = |n: &str, ron: bool| (n.to_owned(), ron);
        assert_eq!(
            names(root),
            [
                named("name", false),
                named("instance", false),
                named("position", false),
                named("meta", true),
                named("radius", true),
            ]
        );
        let child = root.children().next().expect("a child");
        assert_eq!(names(child), [named("name", false), named("radius", true)]);
    }

    #[test]
    fn lamps_have_their_inspector_sections() {
        let sections = |type_name: &str| {
            let text = format!("(name: \"L\", type: \"{type_name}\")");
            let document = from_text(&text).expect("a scene");
            let specs = specs(
                document.scene(),
                document.scene().root(),
                &Instances::new(Path::new("")),
            );
            let mut out = Vec::new();
            for s in specs {
                if !s.section.is_empty() && out.last() != Some(&s.section) {
                    out.push(s.section);
                }
            }
            out
        };
        assert_eq!(
            sections("DirectionalLight3D"),
            [
                "Transform",
                "Light",
                "Shadow",
                "Directional Shadow",
                "Visibility",
                "Node"
            ]
        );
        assert_eq!(
            sections("OmniLight3D"),
            ["Transform", "Light", "Shadow", "Omni", "Visibility", "Node"]
        );
        assert_eq!(
            sections("SpotLight3D"),
            ["Transform", "Light", "Shadow", "Spot", "Visibility", "Node"]
        );
    }
}
