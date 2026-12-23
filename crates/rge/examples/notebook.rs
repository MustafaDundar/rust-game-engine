//! Notebook — pages inside pages in a `Tree`, written in a `TextEdit`. The
//! whole tree, page texts included, is saved as a scene file in `user://` a
//! moment after the last change.
//!
//! Run with: `cargo run --example notebook`
//! Controls: click a page to open it · double-click or Enter: rename · click
//! the text to write · Ctrl+Z / Ctrl+Y: undo, redo · drag on the text: select

use rge::prelude::*;
use rge::rge_core::{LineWrappingMode, PackedScene, Tree, TreeItemId, TreeSelectMode};

const W: f32 = 960.0;
const H: f32 = 600.0;
const PAGES: Vec2 = Vec2::new(300.0, 470.0);
const FILE: &str = "user://notebook.ron";
const PAGES_PATH: &str = "Ui/Row/Left/Pages";
/// Seconds without a change before the notebook is saved.
const SAVE_AFTER: f32 = 1.0;

/// Title, depth and text of the pages of a new notebook.
const FIRST_PAGES: &[(&str, usize, &str)] = &[
    (
        "Welcome",
        0,
        "This is a TextEdit: click here and write.\n\n\
         Double-click a page on the left (or press Enter there) to rename it. \
         Pages can hold other pages: the arrows fold them.\n\n\
         Everything is saved by itself, a second after you stop.",
    ),
    (
        "Game ideas",
        0,
        "One sentence each. The best ones get a page below.",
    ),
    (
        "Lighthouse",
        1,
        "You are the light.\n\n\
         - ships follow the beam\n\
         - fog hides the rocks\n\
         - the lamp needs oil: do you light the way or save it?",
    ),
    (
        "Tiny train",
        1,
        "A puzzle on one screen.\n\n\
         Levels:\n\
         \t1. a loop\n\
         \t2. a switch\n\
         \t3. two trains, one bridge",
    ),
    ("To do", 0, "- draw the lamp\n- record waves\n- buy tea"),
];

/// The pages: titles in column 0, word counts in column 1, and each page's
/// text as the metadata of its title.
fn new_pages() -> Node {
    Node::tree("Pages", PAGES).with_tree(|t| {
        t.set_columns(2);
        t.set_column_title(0, "Page");
        t.set_column_title(1, "Words");
        t.column_titles_visible = true;
        t.set_column_expand(1, false);
        t.set_column_custom_minimum_width(1, 72.0);
        t.hide_root = true;
        t.select_mode = TreeSelectMode::Row;
        let mut parents = vec![t.create_item(None, None)];
        for &(title, depth, text) in FIRST_PAGES {
            parents.truncate(depth + 1);
            let page = add_page(t, parents[depth], title, text);
            parents.push(page);
        }
    })
}

fn add_page(t: &mut Tree, parent: TreeItemId, title: &str, text: &str) -> TreeItemId {
    let page = t.add_item(Some(parent), [title]);
    t.set_editable(page, 0, true);
    t.set_text_alignment(page, 1, HAlign::Right);
    write_page(t, page, text);
    page
}

fn write_page(t: &mut Tree, page: TreeItemId, text: &str) {
    t.set_metadata(page, 0, text);
    t.set_text(page, 1, text.split_whitespace().count().to_string());
}

#[derive(Default)]
struct Notebook {
    /// The page in the editor.
    open: Option<TreeItemId>,
    /// Seconds until the changes are saved.
    save_in: Option<f32>,
}

impl Notebook {
    fn pages<'a>(ctx: &'a mut Ctx) -> Option<(NodeId, &'a mut Tree)> {
        let id = ctx.get_node(PAGES_PATH)?;
        Some((id, ctx.tree.tree_view_mut(id)?))
    }

    /// Copies the editor's text into the open page.
    fn keep(&mut self, ctx: &mut Ctx) {
        let text = ctx
            .get_node("Ui/Row/Right/Text")
            .and_then(|id| ctx.tree.text_edit_text(id));
        if let (Some(page), Some(text)) = (self.open, text)
            && let Some((_, t)) = Self::pages(ctx)
            && t.is_valid(page)
            && t.metadata(page, 0).as_str() != Some(&text)
        {
            write_page(t, page, &text);
            self.changed(ctx);
        }
    }

    fn changed(&mut self, ctx: &mut Ctx) {
        self.save_in = Some(SAVE_AFTER);
        ctx.set_text("Ui/Row/Right/Status", "Writing...");
    }

    /// Shows the selected page in the editor.
    fn show(&mut self, ctx: &mut Ctx) {
        self.keep(ctx);
        let Some((_, t)) = Self::pages(ctx) else {
            return;
        };
        let page = t.selected();
        let (title, text) = match page {
            Some(p) => (
                t.text(p, 0).to_owned(),
                t.metadata(p, 0).as_str().unwrap_or("").to_owned(),
            ),
            None => ("No page selected".to_owned(), String::new()),
        };
        let same = page == self.open;
        self.open = page;
        ctx.set_text("Ui/Row/Right/Title", &title);
        if let Some(id) = ctx.get_node("Ui/Row/Right/Text") {
            if !same {
                ctx.tree.set_text_edit_text(id, &text);
            }
            if let Some(e) = ctx.tree.text_edit_mut(id) {
                e.editable = page.is_some();
                if !same {
                    // Undo stays within a page.
                    e.clear_undo_history();
                }
            }
        }
    }

    /// A new page next to the open one, or below it.
    fn add(&mut self, ctx: &mut Ctx, inside: bool) {
        self.keep(ctx);
        let Some((id, t)) = Self::pages(ctx) else {
            return;
        };
        let Some(root) = t.root() else { return };
        let open = t.selected();
        let parent = match open {
            Some(p) if inside => p,
            Some(p) => t.parent(p).unwrap_or(root),
            None => root,
        };
        let page = add_page(t, parent, "New page", "");
        t.uncollapse_tree(page);
        t.scroll_to_item(page, false);
        ctx.tree.set_tree_selected(id, page, 0);
        ctx.tree.grab_focus(id);
        // Its title can be typed right away.
        ctx.tree.edit_tree_selected(id, false);
        self.changed(ctx);
    }

    fn remove(&mut self, ctx: &mut Ctx) {
        let Some((id, t)) = Self::pages(ctx) else {
            return;
        };
        let Some(page) = t.selected() else { return };
        let next = t
            .next(page)
            .or_else(|| t.prev(page))
            .or_else(|| t.parent(page).filter(|&p| Some(p) != t.root()));
        t.remove_item(page);
        if let Some(next) = next {
            ctx.tree.set_tree_selected(id, next, 0);
        }
        self.show(ctx);
        self.changed(ctx);
    }

    fn save(&mut self, ctx: &mut Ctx) {
        self.save_in = None;
        let Some(id) = ctx.get_node(PAGES_PATH) else {
            return;
        };
        let status = match PackedScene::pack(ctx.tree, id, "").map(|s| s.save(FILE)) {
            None => return,
            Some(Ok(())) => "Saved".to_owned(),
            Some(Err(e)) => format!("Not saved: {e}"),
        };
        ctx.set_text("Ui/Row/Right/Status", &status);
    }
}

impl Script for Notebook {
    fn ready(&mut self, ctx: &mut Ctx) {
        for (path, signal, method) in [
            (PAGES_PATH, "item_selected", "show"),
            (PAGES_PATH, "item_edited", "renamed"),
            (PAGES_PATH, "item_collapsed", "folded"),
            ("Ui/Row/Right/Text", "text_changed", "typed"),
            ("Ui/Row/Left/Buttons/Page", "pressed", "add"),
            ("Ui/Row/Left/Buttons/Inside", "pressed", "add_inside"),
            ("Ui/Row/Left/Buttons/Remove", "pressed", "remove"),
        ] {
            if let Some(id) = ctx.get_node(path) {
                ctx.connect(id, signal, method);
            }
        }
        if let Some((id, t)) = Self::pages(ctx) {
            let first = t.selected().or_else(|| t.child(t.root()?, 0));
            if let Some(first) = first {
                ctx.tree.set_tree_selected(id, first, 0);
            }
            ctx.tree.grab_focus(id);
        }
        self.show(ctx);
    }

    fn process(&mut self, ctx: &mut Ctx, delta: f32) {
        if let Some(left) = self.save_in {
            self.save_in = Some(left - delta);
            if left <= delta {
                self.save(ctx);
            }
        }
    }

    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, _args: &[Variant]) {
        match method {
            "show" => self.show(ctx),
            "typed" => self.keep(ctx),
            "renamed" => {
                self.show(ctx);
                self.changed(ctx);
            }
            "folded" => self.changed(ctx),
            "add" => self.add(ctx, false),
            "add_inside" => self.add(ctx, true),
            "remove" => self.remove(ctx),
            _ => {}
        }
    }

    fn exit_tree(&mut self, ctx: &mut Ctx) {
        if self.save_in.is_some() {
            self.save(ctx);
        }
    }
}

fn main() {
    let config = AppConfig::new("RGE Notebook")
        .with_size(W as u32, H as u32)
        .with_stretch(ContentScale::canvas_items(W, H));
    let result = rge::run(config, |tree| {
        tree.clear_color = Color::hex(0x141726);
        let root = tree.root();
        let button = |name, text, width| Node::button(name, text, vec2(width, 36.0));
        let left = Node::vbox("Left").with_separation(10.0).with_children([
            Node::label("Heading", "Notebook", 26.0, Color::hex(0xffd166)),
            Node::hbox("Buttons").with_separation(8.0).with_children([
                button("Page", "New page", 104.0),
                button("Inside", "Inside", 84.0),
                button("Remove", "Remove", 96.0),
            ]),
        ]);
        let right = Node::vbox("Right").with_separation(10.0).with_children([
            Node::label("Title", "", 26.0, Color::WHITE),
            Node::text_edit("Text", "Write something...", vec2(596.0, 486.0)).with_text_edit(|e| {
                e.wrap_mode = LineWrappingMode::Boundary;
                e.highlight_current_line = true;
                e.draw_line_numbers = true;
            }),
            Node::label("Status", "", 15.0, Color::hex(0x8d99ae)),
        ]);
        let notebook = tree.add_child(
            root,
            Node::node("Notebook").with_child(
                Node::canvas_layer("Ui", 1).with_child(
                    Node::hbox("Row")
                        .with_separation(24.0)
                        .with_position(vec2(20.0, 16.0))
                        .with_children([left, right]),
                ),
            ),
        );
        // The saved pages, else those of a new notebook.
        let parent = tree
            .get_node_from(notebook, "Ui/Row/Left")
            .expect("just added");
        let saved = rge::fs::exists(FILE).then(|| tree.load_scene(parent, FILE));
        match saved {
            Some(Ok(_)) => {}
            other => {
                if let Some(Err(e)) = other {
                    eprintln!("could not read {FILE}: {e}");
                }
                tree.add_child(parent, new_pages());
            }
        }
        tree.set_script(notebook, Notebook::default());
    });
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
