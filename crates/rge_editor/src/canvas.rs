//! The scene view in the window: its picture, the lines above it and what the
//! mouse does there.

use rge::rge_core::node_type;
use rge::{Ctx, Key, MouseButton, Node, NodeId, NodeKind, Rect2, SceneTree, TextureId, Vec2};

use crate::document::{Edit, MergeKey};
use crate::editor::Editor;
use crate::gizmos::{Gizmo, Outline, Shown, cameras, gizmos};
use crate::literal::vec2;
use crate::text::NodeUid;
use crate::ui;
use crate::view::{Moving, Step, View, area, between, outline};

/// The mouse goes this far before a click becomes a drag.
const DRAG: f32 = 4.0;
/// How near the mouse has to be to lines and markers.
const REACH: f32 = 7.0;
const ZOOM_STEP: f32 = 1.189_207_1;

/// The scene view.
pub struct Canvas {
    texture: TextureId,
    background: NodeId,
    picture: NodeId,
    lines: Vec<NodeId>,
    holder: NodeId,
    pub view: View,
    /// Where the view is in the window.
    rect: Rect2,
    /// The mouse on the canvas, while it is over the view.
    pub mouse: Option<Vec2>,
    pub snap: bool,
    gesture: Option<Gesture>,
    hovered: Option<NodeUid>,
    /// The last click, to find what is below it with the next one.
    clicked: Option<(Vec2, NodeUid)>,
    /// Nodes without a size.
    marked: Vec<NodeUid>,
    /// The area that was framed, its largest zoom, and the center and zoom it
    /// got. It is framed again with the window's size until the view is moved.
    framed: Option<(Rect2, f32, Vec2, f32)>,
    /// When a held arrow key moves the selection again.
    repeat_at: f64,
    /// What is seen has changed: only the lines, or the scene too.
    lines_changed: bool,
    scene_changed: bool,
    /// The nodes themselves may be others.
    nodes_changed: bool,
}

/// What a pressed mouse button does until it is released.
enum Gesture {
    /// Not yet decided: a click or a drag.
    Press {
        at: Vec2,
        /// What was there, the topmost first.
        found: Vec<NodeUid>,
        /// Adds to the selection or takes from it.
        toggle: bool,
    },
    Move {
        from: Vec2,
        moving: Moving,
    },
    Area {
        from: Vec2,
        toggle: bool,
    },
    Pan {
        last: Vec2,
        button: MouseButton,
    },
    /// Nothing more until the button is up.
    Wait,
}

impl Canvas {
    pub fn new(tree: &mut SceneTree, parent: NodeId) -> Self {
        let texture = tree.textures.create_rgba(1, 1, vec![0; 4], false);
        let background = Node::rect("ViewBack", Vec2::ONE, ui::BAR);
        let background = tree.add_child(parent, background);
        let picture = tree.add_child(parent, Node::sprite("View", texture, Vec2::ONE));
        ui::from_corner(tree, picture);
        let holder = tree.add_child(parent, Node::node2d("Gizmos"));
        Self {
            texture,
            background,
            picture,
            lines: Vec::new(),
            holder,
            view: View::default(),
            rect: Rect2::default(),
            mouse: None,
            snap: false,
            gesture: None,
            hovered: None,
            clicked: None,
            marked: Vec::new(),
            framed: None,
            repeat_at: 0.0,
            lines_changed: true,
            scene_changed: true,
            nodes_changed: true,
        }
    }

    pub(crate) fn place(&mut self, tree: &mut SceneTree, rect: Rect2, scale: f32) {
        // What is in the middle stays there.
        self.rect = rect;
        self.view.size = rect.size.max(Vec2::ONE);
        self.view.scale = scale;
        if let Some((area, most, center, zoom)) = self.framed
            && (center, zoom) == (self.view.center, self.view.zoom)
        {
            self.frame(area, most);
        }
        ui::place(tree, self.background, rect);
        ui::place(tree, self.picture, rect);
        if let Some(holder) = tree.node_mut(self.holder) {
            holder.transform.position = rect.position;
        }
        self.scene_changed = true;
    }

    fn frame(&mut self, area: Rect2, most: f32) {
        self.view.frame(area, most);
        self.framed = Some((area, most, self.view.center, self.view.zoom));
        self.scene_changed = true;
    }

    /// Another scene comes. The button that is down was not for it.
    pub(crate) fn forget(&mut self, input: &rge::Input) {
        let left = MouseButton::Left;
        let down = input.is_mouse_button_pressed(left) || input.is_mouse_button_just_pressed(left);
        self.gesture = down.then_some(Gesture::Wait);
        self.clicked = None;
        self.hovered = None;
    }

    /// Draws everything again: the document changed.
    pub(crate) fn redraw(&mut self) {
        self.scene_changed = true;
        self.nodes_changed = true;
    }

    /// Whether the mouse is doing something in the view.
    pub fn is_busy(&self) -> bool {
        self.gesture.is_some()
    }

    /// Where a position of the canvas is in the window.
    pub fn to_window(&self, canvas: Vec2) -> Vec2 {
        self.rect.position + self.view.to_picture(canvas)
    }

    /// Shows lines with the nodes of the last time.
    fn show_lines(&mut self, tree: &mut SceneTree, gizmos: Vec<Gizmo>) {
        while self.lines.len() < gizmos.len() {
            let line = Node::line("Line", Vec::new(), 1.0, rge::Color::WHITE);
            self.lines.push(tree.add_child(self.holder, line));
        }
        for (i, &id) in self.lines.iter().enumerate() {
            let Some(node) = tree.node_mut(id) else {
                continue;
            };
            node.visible = i < gizmos.len();
            if let (Some(gizmo), NodeKind::Line2D(line)) = (gizmos.get(i), &mut node.kind) {
                line.points.clone_from(&gizmo.points);
                line.closed = gizmo.closed;
                line.width = gizmo.width;
                line.default_color = gizmo.color;
            }
        }
    }
}

impl Editor {
    /// Shows the whole window of the game, or all of a scene that is only a
    /// small part of one.
    pub(crate) fn frame_scene(&mut self) {
        let size = self.project.size;
        let nodes = self.document.iter().flat_map(|d| d.scene().nodes());
        let nodes: Vec<NodeUid> = nodes.map(|n| n.uid()).collect();
        let small = |a: &Rect2| {
            a.size.cmplt(size * 0.3).all() && a.position.cmplt(size * 0.05).all() && nodes.len() > 1
        };
        match area(&mut self.stage, nodes.iter().copied()).filter(small) {
            Some(area) => self.canvas.frame(area, 4.0),
            None => self.canvas.frame(Rect2::new(Vec2::ZERO, size), 1.0),
        }
    }

    pub(crate) fn frame_nodes(&mut self, all: bool) {
        let Some(document) = &self.document else {
            return;
        };
        let scene = document.scene();
        let mut shown = Vec::new();
        let mut inside = Vec::new();
        if all || document.selection().is_empty() {
            inside.push(scene.root());
        } else {
            shown.extend(document.selection());
            // A group is where the nodes in it are.
            let nodes = shown.iter().filter_map(|&n| scene.node(n));
            inside.extend(nodes.filter(|n| self.stage.outline(n.uid()).is_none()));
        }
        while let Some(node) = inside.pop() {
            let id = self.stage.node(node.uid());
            if id.is_some_and(|id| self.stage.tree().is_visible_in_tree(id)) {
                shown.push(node.uid());
            }
            inside.extend(node.children());
        }
        match area(&mut self.stage, shown) {
            Some(area) => self.canvas.frame(area, 4.0),
            None => self.say("The selected node has no place in the view"),
        }
        self.canvas.scene_changed = true;
    }

    pub(crate) fn zoom_to(&mut self, zoom: f32) {
        self.canvas.view.zoom = zoom;
        self.canvas.scene_changed = true;
    }

    /// The `position` field for a new node of a type, so that it is seen.
    pub(crate) fn place_in_view(&self, name: &str) -> String {
        let root = self.document.as_ref().map(|d| d.scene().root().uid());
        let parent = self.place_for_new().map(|(p, _)| p);
        let has_place = node_type(name).is_some_and(|t| t.property("position").is_some());
        // Inside of other nodes it starts where they are.
        let kind = parent.and_then(|p| self.stage.tree().node(self.stage.node(p)?));
        let free = kind.is_some_and(|n| !matches!(n.kind, NodeKind::Container(_)));
        if !has_place || parent != root || !free {
            return String::new();
        }
        let step = self.grid().max(1.0);
        let at = (self.canvas.view.center / step).round() * step;
        format!("position: {}", vec2(at + 0.0))
    }

    /// What dragged nodes snap to, or 0.
    fn grid(&self) -> f32 {
        if self.canvas.snap {
            self.project.grid
        } else {
            0.0
        }
    }

    pub(crate) fn canvas_input(&mut self, ctx: &mut Ctx, delta: f32) {
        let input = ctx.input();
        let mouse = input.mouse_position();
        let over = self.canvas.rect.has_point(mouse)
            && !self.is_dragging_splitter()
            && self.rects.splitter_at(mouse).is_none()
            && !self.inspector.has_popup();
        let at = mouse - self.canvas.rect.position;
        let pointed = (over || self.canvas.is_busy()).then(|| self.canvas.view.to_canvas(at));
        let moved = pointed != self.canvas.mouse;
        self.canvas.mouse = pointed;
        if self.document.is_none() {
            return;
        }

        if over {
            self.wheel(ctx, at);
            self.press(ctx, at);
        }
        self.drag(ctx, at);
        self.arrows(ctx, delta);

        if moved || self.canvas.nodes_changed {
            let reach = REACH / self.canvas.view.zoom;
            let hovered = match self.canvas.mouse {
                Some(at) if !self.canvas.is_busy() => self.stage.pick(at, reach).first().copied(),
                _ => None,
            };
            if hovered != self.canvas.hovered {
                self.canvas.hovered = hovered;
                self.canvas.lines_changed = true;
            }
        }
    }

    fn wheel(&mut self, ctx: &mut Ctx, at: Vec2) {
        let input = ctx.input();
        let mut notches = input.wheel_delta().y;
        let mut pan = input.wheel_pixel_delta();
        if ui::held(input, ui::CTRL) {
            notches += pan.y / 40.0;
            pan = Vec2::ZERO;
        }
        if notches != 0.0 {
            let zoom = self.canvas.view.zoom * ZOOM_STEP.powf(notches);
            self.canvas.view.zoom_at(at, zoom);
            self.canvas.scene_changed = true;
        }
        if pan != Vec2::ZERO {
            self.canvas.view.pan(pan);
            self.canvas.scene_changed = true;
        }
    }

    fn press(&mut self, ctx: &mut Ctx, at: Vec2) {
        if self.canvas.gesture.is_some() {
            return;
        }
        let input = ctx.input();
        let pan = input.is_mouse_button_just_pressed(MouseButton::Middle);
        let press = input.is_mouse_button_just_pressed(MouseButton::Left);
        let space = input.is_key_pressed(Key::Space);
        if pan || (press && space) {
            let button = if pan {
                MouseButton::Middle
            } else {
                MouseButton::Left
            };
            self.canvas.gesture = Some(Gesture::Pan { last: at, button });
        } else if press {
            let toggle = ui::held(input, ui::CTRL) || ui::held(input, ui::SHIFT);
            let pending = self.commit_pending(ctx);
            // The keys are for the view now.
            ctx.tree.release_focus();
            self.say("");
            if let Err(text) = pending {
                self.fail(text);
            }
            let reach = REACH / self.canvas.view.zoom;
            let found = self.stage.pick(self.canvas.view.to_canvas(at), reach);
            let selected = self.document.as_ref().map(|d| d.selection().to_vec());
            let selected = selected.unwrap_or_default();
            if !toggle && !found.iter().any(|n| selected.contains(n)) {
                // The selected nodes can be dragged also when others cover them.
                if let Some(&first) = found.first() {
                    self.pick_node(vec![first]);
                    self.canvas.clicked = None;
                }
            }
            self.canvas.gesture = Some(Gesture::Press { at, found, toggle });
        }
    }

    /// Selects nodes that were found in the view.
    fn pick_node(&mut self, nodes: Vec<NodeUid>) {
        if let Some(&last) = nodes.last() {
            self.panel.unfold_to(self.document.as_ref(), last);
        }
        self.select(nodes);
    }

    fn drag(&mut self, ctx: &mut Ctx, at: Vec2) {
        let Some(gesture) = self.canvas.gesture.take() else {
            return;
        };
        let input = ctx.input();
        let shift = ui::held(input, ui::SHIFT);
        let more = shift || ui::held(input, ui::CTRL);
        let down = input.is_mouse_button_pressed(MouseButton::Left);
        self.canvas.lines_changed = true;
        self.canvas.gesture = match gesture {
            Gesture::Pan { last, button } => {
                let down = input.is_mouse_button_pressed(button);
                if at != last {
                    self.canvas.view.pan(at - last);
                    self.canvas.scene_changed = true;
                }
                down.then_some(Gesture::Pan { last: at, button })
            }
            Gesture::Press {
                at: from,
                found,
                toggle,
            } => {
                if down && at.distance(from) < DRAG {
                    Some(Gesture::Press {
                        at: from,
                        found,
                        toggle,
                    })
                } else if at.distance(from) < DRAG {
                    self.click(from, &found, toggle);
                    None
                } else if found.is_empty() || toggle {
                    self.canvas.gesture = Some(Gesture::Area { from, toggle });
                    return self.drag(ctx, at);
                } else {
                    let document = self.document.as_ref();
                    let moving = document.map(|d| Moving::new(d, &mut self.stage));
                    match moving {
                        Some(Ok(moving)) => {
                            self.canvas.gesture = Some(Gesture::Move { from, moving });
                            return self.drag(ctx, at);
                        }
                        Some(Err(why)) => self.say(why),
                        None => {}
                    }
                    down.then_some(Gesture::Wait)
                }
            }
            Gesture::Move { from, mut moving } => {
                let mut by = (at - from) / self.canvas.view.zoom;
                if shift {
                    match by.x.abs() < by.y.abs() {
                        true => by.x = 0.0,
                        false => by.y = 0.0,
                    }
                }
                let step = match self.grid() {
                    grid if grid > 0.0 => Step::Grid(grid),
                    _ if self.canvas.view.zoom > 4.0 => Step::Round(0.01),
                    _ => Step::Round(1.0),
                };
                moving.to(&mut self.stage, by, step);
                self.canvas.scene_changed = true;
                let to = moving.position();
                self.say(format!("Position {}, {}", to.x, to.y));
                if down {
                    Some(Gesture::Move { from, moving })
                } else {
                    self.end_move(ctx, &moving);
                    None
                }
            }
            Gesture::Area { from, .. } if down => Some(Gesture::Area { from, toggle: more }),
            Gesture::Area { from, toggle } => {
                let view = &self.canvas.view;
                let area = between(view.to_canvas(from), view.to_canvas(at));
                let mut found = self.stage.pick_in(area);
                // The root is around everything.
                let root = self.document.as_ref().map(|d| d.scene().root().uid());
                found.retain(|&n| Some(n) != root);
                if toggle {
                    let old = self.document.as_ref().map(|d| d.selection().to_vec());
                    let mut all = old.unwrap_or_default();
                    all.retain(|n| !found.contains(n));
                    all.append(&mut found);
                    found = all;
                }
                self.say(match found.len() {
                    0 => "Nothing lies completely in the rectangle".to_owned(),
                    1 => String::new(),
                    n => format!("Selected {n} nodes"),
                });
                self.pick_node(found);
                None
            }
            Gesture::Wait => down.then_some(Gesture::Wait),
        };
    }

    fn click(&mut self, at: Vec2, found: &[NodeUid], toggle: bool) {
        let Some(document) = &self.document else {
            return;
        };
        let mut selected = document.selection().to_vec();
        let Some(&first) = found.first() else {
            if !toggle {
                self.pick_node(Vec::new());
            }
            return;
        };
        if toggle {
            match selected.iter().position(|&n| n == first) {
                Some(i) => drop(selected.remove(i)),
                None => selected.push(first),
            }
            self.pick_node(selected);
            return;
        }
        // A second click at the same place takes what is below.
        let next = match self.canvas.clicked {
            Some((last, node)) if last.distance(at) < DRAG => {
                let i = found.iter().position(|&n| n == node);
                found[i.map_or(0, |i| (i + 1) % found.len())]
            }
            _ => first,
        };
        self.canvas.clicked = Some((at, next));
        if found.len() > 1 {
            let i = found.iter().position(|&n| n == next).unwrap_or(0);
            self.say(format!(
                "{} of {} nodes here. Click again for the next one",
                i + 1,
                found.len()
            ));
        }
        self.pick_node(vec![next]);
    }

    /// Moves the selection with the arrow keys while nothing else has them.
    fn arrows(&mut self, ctx: &mut Ctx, _delta: f32) {
        let input = ctx.input();
        let used = ctx.tree.focused().is_some()
            || ctx.tree.is_editing_text()
            || self.canvas.is_busy()
            || ui::held(input, ui::ALT)
            || ui::held(input, ui::CTRL);
        if used {
            return;
        }
        let arrows = [
            (Key::Left, Vec2::NEG_X),
            (Key::Right, Vec2::X),
            (Key::Up, Vec2::NEG_Y),
            (Key::Down, Vec2::Y),
        ];
        let mut by = Vec2::ZERO;
        let mut fresh = false;
        for (key, step) in arrows {
            if input.is_key_pressed(key) {
                by += step;
                fresh |= input.is_key_just_pressed(key);
            }
        }
        let nothing = self
            .document
            .as_ref()
            .is_none_or(|d| d.selection().is_empty());
        if by == Vec2::ZERO || nothing || (!fresh && self.now < self.canvas.repeat_at) {
            return;
        }
        self.canvas.repeat_at = self.now + if fresh { 0.4 } else { 0.05 };
        if ui::held(input, ui::SHIFT) {
            by *= self.project.grid;
        }
        self.nudge(ctx, by);
    }

    pub(crate) fn nudge(&mut self, ctx: &mut Ctx, by: Vec2) {
        let Some(document) = &self.document else {
            return;
        };
        let nodes = document.selection().to_vec();
        match Moving::new(document, &mut self.stage) {
            Ok(mut moving) => {
                moving.to(&mut self.stage, by, Step::Fine);
                let merge = MergeKey {
                    what: "nudge".to_owned(),
                    nodes,
                };
                let edit = Edit::Set(moving.changes());
                if !self.apply_merged(ctx, edit, "Move", Some(merge)) {
                    self.stage.reset();
                }
            }
            Err(why) => self.say(why),
        }
    }

    /// Ends the dragging of nodes where they are now.
    pub(crate) fn finish_drag(&mut self, ctx: &mut Ctx) {
        match self.canvas.gesture.take() {
            Some(Gesture::Move { moving, .. }) => {
                self.canvas.gesture = Some(Gesture::Wait);
                self.end_move(ctx, &moving);
            }
            other => self.canvas.gesture = other,
        }
    }

    fn end_move(&mut self, ctx: &mut Ctx, moving: &Moving) {
        let changes = moving.changes();
        if changes.is_empty() || !self.apply(ctx, Edit::Set(changes), "Move") {
            self.stage.reset();
        }
    }

    /// Ends a drag in the view without a change. `false` if there is none.
    pub(crate) fn cancel_gesture(&mut self) -> bool {
        match self.canvas.gesture.take() {
            Some(Gesture::Move { .. }) => {
                self.stage.reset();
                self.say("");
                self.canvas.scene_changed = true;
            }
            Some(Gesture::Area { .. }) => {}
            other => {
                self.canvas.gesture = other;
                return false;
            }
        }
        self.canvas.gesture = Some(Gesture::Wait);
        self.canvas.lines_changed = true;
        true
    }

    /// Draws what changed: the picture of the scene and the lines above it.
    pub(crate) fn draw_canvas(&mut self, ctx: &mut Ctx) {
        let canvas = &mut self.canvas;
        if !(canvas.scene_changed || canvas.lines_changed) {
            return;
        }
        let tree = &mut *ctx.tree;
        if canvas.scene_changed {
            let there = self.document.is_some()
                && canvas.rect.size.min_element() >= 1.0
                && self
                    .stage
                    .draw(tree, canvas.texture, canvas.view.canvas_view());
            ui::show(tree, canvas.picture, there);
            // A panic while drawing has a message to show.
            if self.document.is_some() && !there && !self.stale {
                self.stale = canvas.nodes_changed && self.stage.error().is_some();
            }
        }
        if canvas.nodes_changed {
            canvas.marked.clear();
            if let Some(document) = &self.document {
                let root = document.scene().root().uid();
                let nodes = document.scene().nodes().map(|n| n.uid());
                let mut marked: Vec<NodeUid> = nodes.filter(|&n| n != root).collect();
                marked.retain(|&n| self.stage.has_marker(n));
                canvas.marked = marked;
            }
        }
        canvas.scene_changed = false;
        canvas.lines_changed = false;
        canvas.nodes_changed = false;
        let mut lines = Vec::new();
        if let Some(document) = self
            .document
            .as_ref()
            .filter(|_| self.stage.error().is_none())
        {
            let stage = &mut self.stage;
            let selected = document.selection();
            let mut shown = Shown {
                screen: self.project.size,
                grid: canvas.snap.then_some(self.project.grid),
                cameras: cameras(stage.tree(), self.project.size),
                ..Shown::default()
            };
            for &node in &canvas.marked {
                let Some(id) = stage.node(node) else {
                    continue;
                };
                if stage.tree().is_visible_in_tree(id) && !selected.contains(&node) {
                    let place = stage.tree().global_transform(id).translation;
                    shown.markers.push(place);
                }
            }
            let hovered = canvas.hovered.filter(|n| !selected.contains(n));
            shown.hovered = hovered.and_then(|n| outline(stage, n));
            let outlines = selected.iter().filter_map(|&n| outline(stage, n));
            shown.selected = outlines.collect::<Vec<Outline>>();
            if let (Some(Gesture::Area { from, .. }), Some(mouse)) = (&canvas.gesture, canvas.mouse)
            {
                shown.area = Some(between(canvas.view.to_canvas(*from), mouse));
            }
            lines = gizmos(&canvas.view, &shown);
        }
        canvas.show_lines(tree, lines);
    }
}
