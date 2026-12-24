//! The scene tree at the left: selecting, renaming and moving nodes.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use rge::rge_core::{Tree, TreeItemId, TreeSelectMode};
use rge::{Color, Ctx, HAlign, MouseButton, Node, NodeId, Rect2, SceneTree, Variant, Vec2};

use crate::dialogs::Typed;
use crate::document::{Document, Edit, FieldChange};
use crate::editor::{Command, Editor, Event, file_name};
use crate::refs::{Instances, type_name};
use crate::text::{NodeText, NodeUid};
use crate::ui;

const NAME: usize = 0;
const MARKS: usize = 1;
const VISIBLE: usize = 2;

const DIM: Color = Color::rgba(0.51, 0.55, 0.65, 1.0);
const PROBLEM: Color = Color::rgba(1.0, 0.54, 0.5, 1.0);
const HIDDEN: Color = Color::rgba(0.6, 0.63, 0.72, 0.75);
/// The mouse goes this far before a row is dragged.
const DRAG: f32 = 6.0;
/// The room that is left for the icon and name of the deepest nodes. If there
/// is less, the tree can be scrolled to the side.
const NAME_ROOM: f32 = 130.0;

/// The control and what it shows.
pub struct ScenePanel {
    tree: NodeId,
    /// Shows where a dragged row would go.
    mark: NodeId,
    rect: Rect2,
    rows: Vec<Row>,
    items: Vec<TreeItemId>,
    folded: HashSet<NodeUid>,
    drag: Option<Drag>,
    /// Scrolls to the selection when it is shown next.
    reveal: bool,
    /// A name was being typed, and why it cannot be used.
    renaming: bool,
    error: String,
}

/// What is seen of a node.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    uid: NodeUid,
    parent: Option<NodeUid>,
    depth: usize,
    name: String,
    icon: String,
    marks: String,
    /// `None` for nodes that are always there.
    visible: Option<bool>,
    problem: bool,
}

/// A pressed row.
struct Drag {
    from: Vec2,
    node: NodeUid,
    /// The mouse has moved.
    active: bool,
    /// Selects only the row if it was not dragged.
    single: bool,
}

/// Where dragged rows go.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Target {
    parent: NodeUid,
    index: usize,
    mark: Rect2,
}

impl ScenePanel {
    pub fn new(tree: &mut SceneTree, me: NodeId) -> Self {
        let mut control = Tree::new(Vec2::ONE);
        control.set_columns(3);
        control.select_mode = TreeSelectMode::Multi;
        control.font_size = ui::FONT_SIZE;
        for column in [NAME, MARKS, VISIBLE] {
            control.set_column_clip_content(column, true);
            control.set_column_expand(column, column == NAME);
        }
        control.set_column_custom_minimum_width(VISIBLE, 28.0);
        let node = Node::new("Tree", rge::NodeKind::Tree(Box::new(control)));
        let id = tree.add_child(me, node);
        for signal in [
            "cell_selected",
            "multi_selected",
            "item_mouse_selected",
            "item_activated",
            "item_edited",
            "item_collapsed",
            "nothing_selected",
        ] {
            tree.connect(id, signal, me, &format!("tree/{signal}"));
        }
        let mark = Node::rect("DropMark", Vec2::ONE, ui::ACCENT);
        let mark = tree.add_child(me, mark);
        ui::show(tree, mark, false);
        Self {
            tree: id,
            mark,
            rect: Rect2::default(),
            rows: Vec::new(),
            items: Vec::new(),
            folded: HashSet::new(),
            drag: None,
            reveal: false,
            renaming: false,
            error: String::new(),
        }
    }

    pub(crate) fn place(&mut self, tree: &mut SceneTree, rect: Rect2) {
        self.rect = rect;
        ui::place(tree, self.tree, rect);
    }

    /// Another scene comes: nothing of this one is remembered.
    pub(crate) fn forget(&mut self) {
        self.folded.clear();
        self.drag = None;
        self.reveal = true;
    }

    /// The control, for tests.
    pub fn control(&self) -> NodeId {
        self.tree
    }

    /// The row of a node in the window, if it is not folded away.
    pub fn row_rect(&self, tree: &SceneTree, node: NodeUid) -> Option<Rect2> {
        let i = self.rows.iter().position(|r| r.uid == node)?;
        let rect = tree
            .tree_view(self.tree)?
            .item_area_rect(self.items[i], None)?;
        Some(Rect2::new(self.rect.position + rect.position, rect.size))
    }

    /// The name under the mouse, if there is no room for all of it.
    pub(crate) fn cut_name(&self, tree: &mut SceneTree) -> Option<String> {
        let mouse = tree.input.mouse_position();
        let view = tree.tree_view(self.tree)?;
        let item = view.item_at_position(mouse - self.rect.position)?;
        let row = &self.rows[self.items.iter().position(|&i| i == item)?];
        let column = view.item_area_rect(item, Some(NAME))?;
        // Behind the lines, the arrow and the icon.
        let start = column.position.x + view.item_margin * (row.depth + 1) as f32 + 28.0;
        let end = column.end().x.min(self.rect.size.x);
        let cut = start < 0.0 || start + ui::text_width(tree, &row.name) > end;
        cut.then(|| row.name.clone())
    }

    /// Scrolls to a row, and to the side if its name is not seen.
    fn scroll_to(&self, control: &mut Tree, i: usize) {
        control.scroll_to_item(self.items[i], false);
        let mut to = control.scroll_offset();
        let start = self.rows[i].depth as f32 * control.item_margin;
        to.x = to.x.max(start + NAME_ROOM - self.rect.size.x).min(start);
        control.set_scroll_offset(to);
    }

    /// How deep the rows are that are not folded away.
    fn deepest(&self) -> usize {
        let mut hidden: HashSet<NodeUid> = HashSet::new();
        let mut deepest = 0;
        for row in &self.rows {
            let is_hidden = |p| hidden.contains(&p) || self.folded.contains(&p);
            if row.parent.is_some_and(is_hidden) {
                hidden.insert(row.uid);
            } else {
                deepest = deepest.max(row.depth);
            }
        }
        deepest
    }

    fn node_of(&self, item: TreeItemId) -> Option<NodeUid> {
        let i = self.items.iter().position(|&i| i == item)?;
        Some(self.rows[i].uid)
    }

    /// What was edited: the item and its new name. Only while `item_edited` is handled.
    pub(crate) fn edited(&self, tree: &SceneTree) -> Vec<Variant> {
        let cell = tree.tree_view(self.tree).and_then(|t| {
            let (item, column) = (t.edited()?, t.edited_column()?);
            let name = t.text(item, NAME).into();
            (column == NAME).then(|| vec![item.into(), name])
        });
        cell.unwrap_or_default()
    }

    /// The name that is being typed, and for which node.
    fn typed(&self, tree: &SceneTree) -> Option<(NodeUid, String)> {
        let view = tree.tree_view(self.tree)?;
        let text = view.editor()?.text().to_owned();
        Some((self.node_of(view.edited()?)?, text))
    }

    /// A name that is still there after it was taken over: it cannot be used.
    pub(crate) fn unfinished(&self, tree: &SceneTree) -> Option<(Typed, String)> {
        let (node, name) = self.typed(tree).filter(|_| !self.error.is_empty())?;
        Some((Typed::Name(node, name), self.error.clone()))
    }

    /// Shows a node, with everything above it unfolded.
    pub(crate) fn unfold_to(&mut self, document: Option<&Document>, node: NodeUid) {
        let mut above = document.and_then(|d| d.scene().parent(node));
        while let Some((parent, _)) = above {
            self.folded.remove(&parent.uid());
            above = document.and_then(|d| d.scene().parent(parent.uid()));
        }
        self.reveal = true;
    }

    /// `false` if nothing is dragged.
    pub(crate) fn cancel_drag(&mut self) -> bool {
        self.drag.take().is_some_and(|d| d.active)
    }

    /// Fills the control again, or changes only what is different.
    fn fill(&mut self, control: &mut Tree, rows: Vec<Row>, icon: impl Fn(&str) -> rge::TextureId) {
        let same = self.rows.len() == rows.len()
            && self.items.len() == rows.len()
            && self
                .rows
                .iter()
                .zip(&rows)
                .all(|(a, b)| (a.uid, a.parent) == (b.uid, b.parent));
        if !same {
            let scroll = control.scroll_offset();
            control.clear();
            self.items.clear();
            let mut items: HashMap<NodeUid, TreeItemId> = HashMap::new();
            for row in &rows {
                let parent = row.parent.and_then(|p| items.get(&p).copied());
                let item = control.create_item(parent, None);
                items.insert(row.uid, item);
                self.items.push(item);
                control.set_editable(item, NAME, true);
                control.set_icon_max_width(item, NAME, 16.0);
                control.set_text_alignment(item, MARKS, HAlign::Right);
                control.set_custom_color(item, MARKS, Some(DIM));
                control.set_selectable(item, VISIBLE, false);
                control.set_icon_max_width(item, VISIBLE, 16.0);
                control.set_custom_minimum_height(item, 20.0);
            }
            control.set_scroll_offset(scroll);
        }
        for (i, row) in rows.iter().enumerate() {
            let item = self.items[i];
            control.set_text(item, NAME, &*row.name);
            control.set_text(item, MARKS, &*row.marks);
            control.set_icon(item, NAME, Some(icon(&row.icon)));
            let hidden = row.visible == Some(false);
            let color = match row.problem {
                true => Some(PROBLEM),
                false => hidden.then_some(HIDDEN),
            };
            control.set_custom_color(item, NAME, color);
            let dim = Color::rgba(1.0, 1.0, 1.0, if hidden { 0.4 } else { 1.0 });
            control.set_icon_modulate(item, NAME, dim);
            let eye = row
                .visible
                .map(|v| icon(if v { "shown" } else { "hidden" }));
            control.set_icon(item, VISIBLE, eye);
        }
        self.rows = rows;
        for (row, &item) in self.rows.iter().zip(&self.items) {
            control.set_collapsed(item, self.folded.contains(&row.uid));
        }
    }

    /// Selects the rows of the selected nodes, without signals.
    fn mark_selected(&self, control: &mut Tree, selected: &[NodeUid]) {
        control.deselect_all();
        for node in selected {
            if let Some(i) = self.rows.iter().position(|r| r.uid == *node) {
                // The cursor stays at the name.
                control.select(self.items[i], MARKS);
                control.select(self.items[i], NAME);
            }
        }
    }

    fn target(&self, tree: &SceneTree, document: &Document, mouse: Vec2) -> Option<Target> {
        let control = tree.tree_view(self.tree)?;
        let at = mouse - self.rect.position;
        let scene = document.scene();
        let root = scene.root();
        let scrolled = control.scroll_offset().x;
        let line = |y: f32, left: f32| {
            let left = (left - scrolled).clamp(0.0, self.rect.size.x * 0.8);
            let from = self.rect.position + Vec2::new(left, y - 1.0);
            Rect2::new(from, Vec2::new(self.rect.size.x - left - 6.0, 2.0))
        };
        let Some(item) = control.item_at_position(at) else {
            // Below everything: the end of the scene.
            let last = control.item_area_rect(*self.items.last()?, None);
            let y = last.map_or(self.rect.size.y - 2.0, |r| r.end().y);
            return (at.y > y).then(|| Target {
                parent: root.uid(),
                index: root.child_count(),
                mark: line(y, 24.0),
            });
        };
        let node = self.node_of(item)?;
        let area = control.item_area_rect(item, None)?;
        let part = (at.y - area.position.y) / area.size.y.max(1.0);
        let path = scene.path(node)?;
        let left = 8.0 + 16.0 * path.len() as f32;
        let count = scene.node(node)?.child_count();
        let open = count > 0 && !self.folded.contains(&node);
        Some(match scene.parent(node) {
            Some((parent, index)) if part < 0.25 => Target {
                parent: parent.uid(),
                index,
                mark: line(area.position.y, left),
            },
            // Below an open node is before its first child.
            _ if part > 0.75 && open => Target {
                parent: node,
                index: 0,
                mark: line(area.end().y, left + 16.0),
            },
            Some((parent, index)) if part > 0.75 => Target {
                parent: parent.uid(),
                index: index + 1,
                mark: line(area.end().y, left),
            },
            _ => Target {
                parent: node,
                index: count,
                mark: {
                    let from = self.rect.position + Vec2::new(0.0, area.position.y);
                    Rect2::new(from, Vec2::new(self.rect.size.x, area.size.y))
                },
            },
        })
    }
}

/// The rows of a scene, parents before their children.
fn rows(document: &Document, problems: &HashSet<NodeUid>) -> Vec<Row> {
    fn add(
        node: &NodeText,
        parent: Option<NodeUid>,
        depth: usize,
        problems: &HashSet<NodeUid>,
        instances: &Instances,
        out: &mut Vec<Row>,
    ) {
        let desc = node.desc();
        let mut marks: Vec<String> = Vec::new();
        if let Some(instance) = &desc.instance {
            marks.push(file_name(Path::new(instance)));
        }
        marks.extend(desc.script.iter().map(|s| format!("{s}()")));
        let shown = crate::view::has_field(node, "visible", instances);
        let icon = match desc.instance {
            Some(_) => "scene",
            None => type_name(node),
        };
        out.push(Row {
            uid: node.uid(),
            parent,
            depth,
            name: shown_name(node),
            icon: icon.to_owned(),
            marks: marks.join("  "),
            visible: shown.then_some(desc.visible.unwrap_or(true)),
            problem: problems.contains(&node.uid()),
        });
        for child in node.children() {
            add(child, Some(node.uid()), depth + 1, problems, instances, out);
        }
    }
    let mut out = Vec::new();
    let instances = Instances::new(document.base_dir());
    add(
        document.scene().root(),
        None,
        0,
        problems,
        &instances,
        &mut out,
    );
    out
}

/// The name of a node, or what the engine calls one without a name.
pub(crate) fn shown_name(node: &NodeText) -> String {
    let desc = node.desc();
    match (&*desc.name, &desc.instance) {
        ("", Some(instance)) => file_name(Path::new(instance)),
        ("", None) => type_name(node).to_owned(),
        (name, _) => name.to_owned(),
    }
}

impl Editor {
    pub(crate) fn show_panel(&mut self, ctx: &mut Ctx) {
        let tree = &mut *ctx.tree;
        let problems: HashSet<NodeUid> = self.problems.iter().map(|p| p.0).collect();
        let rows = match &self.document {
            Some(document) => rows(document, &problems),
            None => Vec::new(),
        };
        // The marks take what they need, if the names have enough room.
        let widest = rows
            .iter()
            .map(|r| match r.marks.is_empty() {
                true => 0.0,
                false => ui::text_width(tree, &r.marks) + 12.0,
            })
            .fold(0.0, f32::max);
        let room = self.rects.tree.size.x - 190.0;
        let widest = match room < 40.0 {
            true => 0.0,
            false => widest.min(room).ceil(),
        };
        let panel = &mut self.panel;
        let Some(control) = tree.tree_view_mut(panel.tree) else {
            return;
        };
        if control.column_custom_minimum_width(MARKS) != widest {
            control.set_column_custom_minimum_width(MARKS, widest);
        }
        let icons = &self.icons;
        panel.fill(control, rows, |name| icons.get(name));
        let names = panel.deepest() as f32 * control.item_margin + NAME_ROOM;
        if control.column_custom_minimum_width(NAME) != names {
            control.set_column_custom_minimum_width(NAME, names);
        }
        let selected = self.document.as_ref().map(|d| d.selection().to_vec());
        let selected = selected.unwrap_or_default();
        panel.mark_selected(control, &selected);
        if std::mem::take(&mut panel.reveal)
            && let Some(last) = selected.last()
            && let Some(i) = panel.rows.iter().position(|r| r.uid == *last)
        {
            panel.scroll_to(control, i);
        }
    }

    pub(crate) fn rename_selected(&mut self, ctx: &mut Ctx) {
        self.rename_with(ctx, None);
    }

    /// Takes over the name that is being typed. If that is not possible, the
    /// typing goes on.
    pub(crate) fn commit_name(&mut self, ctx: &mut Ctx) -> Result<(), String> {
        let Some((node, name)) = self.panel.typed(ctx.tree) else {
            return Ok(());
        };
        let done = self.rename(ctx, node, name);
        match &done {
            Ok(()) => {
                self.panel.error.clear();
                ctx.tree.release_focus();
            }
            Err(e) => self.panel.error.clone_from(e),
        }
        done
    }

    /// Edits the name of the selected node, or what was typed for it before.
    pub(crate) fn rename_with(&mut self, ctx: &mut Ctx, typed: Option<&str>) {
        let Some(node) = self.selected() else {
            return;
        };
        self.panel.unfold_to(self.document.as_ref(), node);
        self.show_panel(ctx);
        let i = self.panel.rows.iter().position(|r| r.uid == node);
        if let (Some(typed), Some(i)) = (typed, i)
            && let Some(view) = ctx.tree.tree_view_mut(self.panel.tree)
        {
            view.set_text(self.panel.items[i], NAME, typed);
        }
        // The name of the last selected node has the cursor.
        ctx.tree.edit_tree_selected(self.panel.tree, false);
    }

    /// What the mouse and the keyboard did in the tree.
    pub(crate) fn panel_input(&mut self, ctx: &mut Ctx, events: &[Event]) {
        let input = ctx.input();
        let pressed = input.is_mouse_button_just_pressed(MouseButton::Left)
            || input.is_mouse_button_just_pressed(MouseButton::Right);
        let left = input.is_mouse_button_just_pressed(MouseButton::Left);
        let mouse = input.mouse_position();
        let control = ui::held(input, ui::CTRL);
        let shift = ui::held(input, ui::SHIFT);

        let renaming = self.panel.typed(ctx.tree).is_some();
        if std::mem::replace(&mut self.panel.renaming, renaming) && !renaming {
            // The row has what was typed, also if it is not taken over.
            self.stale = true;
        }
        let has = |name: &str| events.iter().any(|e| e.method == name);
        let mut selecting = has("tree/multi_selected") || has("tree/cell_selected");
        if selecting && !pressed && ui::held(input, ui::ALT) {
            // These arrow keys move the node, not the cursor.
            selecting = false;
            self.stale = true;
        }
        if (selecting || has("tree/item_mouse_selected")) && self.document.is_some() {
            let view = ctx.tree.tree_view(self.panel.tree);
            let cursor = view.and_then(|t| t.selected());
            let all = view.map(|t| t.selected_items()).unwrap_or_default();
            let cursor = cursor.and_then(|i| self.panel.node_of(i));
            let mut selected = self
                .document
                .as_ref()
                .map(|d| d.selection().to_vec())
                .unwrap_or_default();
            let mut single = false;
            // Space takes the current row in or out, like Ctrl and a click.
            let toggle = match pressed {
                true => control,
                false => !has("tree/cell_selected"),
            };
            if let Some(cursor) = cursor {
                if toggle {
                    match selected.iter().position(|&n| n == cursor) {
                        Some(i) => drop(selected.remove(i)),
                        None => selected.push(cursor),
                    }
                } else if pressed && shift {
                    let nodes = all.iter().filter_map(|&i| self.panel.node_of(i));
                    selected = nodes.collect();
                    // The one it started from stays the one that is shown.
                    if let Some(i) = selected.iter().position(|&n| n == cursor) {
                        let cursor = selected.remove(i);
                        selected.push(cursor);
                    }
                } else if pressed && selected.contains(&cursor) && selected.len() > 1 {
                    // All of them may be dragged now.
                    single = left;
                } else {
                    selected = vec![cursor];
                }
                self.say("");
                self.select(selected);
                if left && !toggle && !shift {
                    self.panel.drag = Some(Drag {
                        from: mouse,
                        node: cursor,
                        active: false,
                        single,
                    });
                }
            }
            // The control has its own idea of what is selected.
            self.stale = true;
        }

        if left {
            self.click_eye(ctx, mouse);
        }

        for event in events {
            match &*event.method {
                "tree/nothing_selected" => self.select(Vec::new()),
                "tree/item_activated" if self.panel.drag.is_none() || !pressed => {
                    self.run(ctx, Command::Rename);
                }
                "tree/item_edited" => self.cell_edited(ctx, &event.args),
                "tree/item_collapsed" => {
                    let item = event.args.first().and_then(Variant::as_int);
                    let item = item.map(TreeItemId::from);
                    let view = ctx.tree.tree_view(self.panel.tree);
                    if let Some((item, view)) = item.zip(view)
                        && let Some(node) = self.panel.node_of(item)
                    {
                        match view.is_collapsed(item) {
                            true => self.panel.folded.insert(node),
                            false => self.panel.folded.remove(&node),
                        };
                        // The names may need more or less room.
                        self.stale = true;
                    }
                }
                _ => {}
            }
        }
        self.drag_row(ctx);
    }

    /// Hides or shows a node when its eye is clicked.
    fn click_eye(&mut self, ctx: &mut Ctx, mouse: Vec2) {
        let at = mouse - self.panel.rect.position;
        let view = ctx.tree.tree_view(self.panel.tree);
        let item = view
            .filter(|v| {
                self.panel.rect.has_point(mouse) && v.column_at_position(at) == Some(VISIBLE)
            })
            .and_then(|v| v.item_at_position(at));
        let row = item.and_then(|item| self.panel.items.iter().position(|&i| i == item));
        let Some(row) = row.and_then(|i| self.panel.rows.get(i)) else {
            return;
        };
        let (Some(visible), node) = (row.visible.map(|v| !v), row.uid) else {
            return;
        };
        if let Err(text) = self.commit_pending(ctx) {
            self.fail(text);
        }
        // Shown is what a node is by itself, unless an instance hides it.
        let scene = self.document.as_ref().map(|d| d.scene());
        let instance = scene
            .and_then(|s| s.node(node))
            .is_some_and(|n| n.desc().instance.is_some());
        let value = (!visible || instance).then(|| visible.to_string());
        let change = FieldChange {
            node,
            field: "visible".to_owned(),
            value,
        };
        let label = if visible { "Show" } else { "Hide" };
        self.apply(ctx, Edit::Set(vec![change]), label);
    }

    fn cell_edited(&mut self, ctx: &mut Ctx, args: &[Variant]) {
        let [item, Variant::Str(name)] = args else {
            return;
        };
        let node = item
            .as_int()
            .and_then(|i| self.panel.node_of(TreeItemId::from(i)));
        if let Some(node) = node
            && let Err(e) = self.rename(ctx, node, name.clone())
        {
            self.fail(e);
        }
    }

    fn rename(&mut self, ctx: &mut Ctx, node: NodeUid, name: String) -> Result<(), String> {
        let scene = self.document.as_ref().map(|d| d.scene());
        let old = scene.and_then(|s| s.node(node)).map(|n| shown_name(n));
        if old.as_ref() == Some(&name) {
            return Ok(());
        }
        let done = self.try_apply(ctx, Edit::Rename { node, name }, "Rename", None);
        done.map_err(|e| e.to_string())
    }

    fn drag_row(&mut self, ctx: &mut Ctx) {
        let editing = ctx
            .tree
            .tree_view(self.panel.tree)
            .is_some_and(|t| t.editor().is_some());
        let Some(mut drag) = self.panel.drag.take().filter(|_| !editing) else {
            ui::show(ctx.tree, self.panel.mark, false);
            return;
        };
        let input = ctx.input();
        let mouse = input.mouse_position();
        let down = input.is_mouse_button_pressed(MouseButton::Left);
        let alt = ui::held(input, ui::ALT);
        drag.active |= mouse.distance(drag.from) >= DRAG;
        let root = self.document.as_ref().map(|d| d.scene().root().uid());
        if !drag.active {
            if down {
                self.panel.drag = Some(drag);
            } else if drag.single {
                self.select(vec![drag.node]);
            }
            return;
        }
        // Only over the panel, and a bit around it.
        let over = self.panel.rect.grow(20.0).has_point(mouse);
        let target = self
            .document
            .as_ref()
            .filter(|_| over)
            .and_then(|d| self.panel.target(ctx.tree, d, mouse));
        let movable = !self
            .document
            .as_ref()
            .is_some_and(|d| d.selection().iter().any(|&n| Some(n) == root));
        if down {
            if over {
                self.scroll_while_dragging(ctx, mouse);
            }
            let mark = target.filter(|_| movable);
            ui::show(ctx.tree, self.panel.mark, mark.is_some());
            if let Some(target) = mark {
                ui::place(ctx.tree, self.panel.mark, target.mark);
                let line = target.mark.size.y < 4.0;
                let alpha = if line { 1.0 } else { 0.3 };
                let color = Color {
                    a: alpha,
                    ..ui::ACCENT
                };
                ui::set_color(ctx.tree, self.panel.mark, color);
            }
            let hint = if cfg!(target_os = "macos") {
                "Option"
            } else {
                "Alt"
            };
            self.say(match movable {
                true => format!("Drop to move here. {hint} keeps the numbers of its place"),
                false => "The root of the scene stays where it is".to_owned(),
            });
            self.panel.drag = Some(drag);
            return;
        }
        ui::show(ctx.tree, self.panel.mark, false);
        self.say("");
        if let Some(target) = target.filter(|_| movable) {
            let mut nodes = self
                .document
                .as_ref()
                .map(crate::view::topmost)
                .unwrap_or_default();
            if let Some(document) = &self.document {
                nodes.sort_by_key(|&n| document.scene().path(n));
            }
            self.panel.folded.remove(&target.parent);
            self.move_nodes(ctx, nodes, target.parent, target.index, alt);
        }
    }

    fn scroll_while_dragging(&mut self, ctx: &mut Ctx, mouse: Vec2) {
        let rect = self.panel.rect;
        let by = if mouse.y < rect.position.y + 14.0 {
            -4.0
        } else if mouse.y > rect.end().y - 14.0 {
            4.0
        } else {
            return;
        };
        if let Some(control) = ctx.tree.tree_view_mut(self.panel.tree) {
            let to = control.scroll_offset() + Vec2::new(0.0, by);
            control.set_scroll_offset(to.max(Vec2::ZERO));
        }
    }
}
