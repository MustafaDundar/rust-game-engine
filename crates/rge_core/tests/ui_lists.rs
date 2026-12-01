//! ItemList and TabContainer.

use std::cell::RefCell;
use std::rc::Rc;

use rge_core::SelectMode;
use rge_core::prelude::*;

type Log = Rc<RefCell<Vec<String>>>;

/// Records signals as `method(args)`.
struct Recorder(Log);

impl Script for Recorder {
    fn on_signal(&mut self, _ctx: &mut Ctx, method: &str, args: &[Variant]) {
        let args: Vec<String> = args
            .iter()
            .map(|a| match a {
                Variant::Int(i) => i.to_string(),
                Variant::Bool(b) => b.to_string(),
                Variant::Vec2(v) => format!("({}, {})", v.x, v.y),
                other => format!("{other:?}"),
            })
            .collect();
        self.0
            .borrow_mut()
            .push(format!("{method}({})", args.join(", ")));
    }
}

const DT: f32 = 1.0 / 60.0;

fn frame(tree: &mut SceneTree) {
    tree.process_step(DT);
    tree.input.end_frame();
}

fn take(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

fn click(tree: &mut SceneTree, at: Vec2) {
    tree.input.set_mouse_position(at);
    tree.input.press(MouseButton::Left);
    frame(tree);
    tree.input.release(MouseButton::Left);
    frame(tree);
}

fn tap(tree: &mut SceneTree, key: Key) {
    tree.input.press(key);
    frame(tree);
    tree.input.release(key);
    frame(tree);
}

/// A 200 x 160 list at (0, 0) of 20 items of 32 px (font 18 + 14).
fn make_list(mode: SelectMode) -> (SceneTree, NodeId, Log) {
    let log: Log = Rc::default();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let ui = tree.add_child(
        root,
        Node::canvas_layer("UI", 1)
            .with_script(Recorder(log.clone()))
            .with_child(
                Node::item_list(
                    "List",
                    (0..20).map(|i| format!("Item {i}")),
                    vec2(200.0, 160.0),
                )
                .with_item_list(|l| l.select_mode = mode),
            ),
    );
    tree.flush_ready();
    let list = tree.get_node_from(ui, "List").unwrap();
    for s in [
        "item_selected",
        "multi_selected",
        "item_clicked",
        "item_activated",
        "empty_clicked",
    ] {
        tree.connect(list, s, ui, s);
    }
    frame(&mut tree);
    (tree, list, log)
}

/// Center of item `i` (scrolled by `scroll`).
fn at(i: usize, scroll: f32) -> Vec2 {
    vec2(50.0, i as f32 * 32.0 + 16.0 - scroll)
}

#[test]
fn single_selection_clicks_and_double_clicks() {
    let (mut tree, list, log) = make_list(SelectMode::Single);
    click(&mut tree, at(2, 0.0));
    assert_eq!(tree.item_list(list).unwrap().selected_items(), [2]);
    assert_eq!(
        take(&log),
        ["item_selected(2)", "item_clicked(2, (50, 80), 1)"]
    );
    // Clicking it again: no item_selected (allow_reselect is off), and it
    // was a double click.
    click(&mut tree, at(2, 0.0));
    assert_eq!(
        take(&log),
        ["item_clicked(2, (50, 80), 1)", "item_activated(2)"]
    );
    click(&mut tree, at(4, 0.0));
    assert_eq!(
        tree.item_list(list).unwrap().selected_items(),
        [4],
        "one at a time"
    );
    assert_eq!(take(&log)[0], "item_selected(4)");
    // Disabled items ignore clicks; right clicks only report.
    tree.item_list_mut(list).unwrap().items[3].disabled = true;
    click(&mut tree, at(3, 0.0));
    assert!(take(&log).is_empty());
    tree.input.set_mouse_position(at(1, 0.0));
    tree.input.press(MouseButton::Right);
    frame(&mut tree);
    tree.input.release(MouseButton::Right);
    frame(&mut tree);
    assert_eq!(take(&log), ["item_clicked(1, (50, 48), 2)"]);
    assert_eq!(tree.item_list(list).unwrap().selected_items(), [4]);
}

#[test]
fn multi_and_toggle_selection() {
    let (mut tree, list, log) = make_list(SelectMode::Multi);
    click(&mut tree, at(1, 0.0));
    tree.input.press(Key::LeftCtrl);
    click(&mut tree, at(3, 0.0));
    tree.input.release(Key::LeftCtrl);
    assert_eq!(tree.item_list(list).unwrap().selected_items(), [1, 3]);
    tree.input.press(Key::LeftShift);
    click(&mut tree, at(0, 0.0));
    tree.input.release(Key::LeftShift);
    assert_eq!(tree.item_list(list).unwrap().selected_items(), [0, 1, 2, 3]);
    tree.input.press(Key::LeftCtrl);
    click(&mut tree, at(1, 0.0));
    tree.input.release(Key::LeftCtrl);
    assert_eq!(tree.item_list(list).unwrap().selected_items(), [0, 2, 3]);
    let selected: Vec<String> = take(&log)
        .into_iter()
        .filter(|s| s.starts_with("multi"))
        .collect();
    assert_eq!(
        selected,
        [
            "multi_selected(1, true)",
            "multi_selected(3, true)",
            "multi_selected(0, true)",
            "multi_selected(2, true)",
            "multi_selected(1, false)"
        ]
    );
    // A plain click selects just that item.
    click(&mut tree, at(4, 0.0));
    assert_eq!(tree.item_list(list).unwrap().selected_items(), [4]);

    let (mut tree, list, log) = make_list(SelectMode::Toggle);
    click(&mut tree, at(0, 0.0));
    click(&mut tree, at(2, 0.0));
    tree.process_step(1.0); // not a double click
    click(&mut tree, at(0, 0.0));
    assert_eq!(tree.item_list(list).unwrap().selected_items(), [2]);
    let toggles: Vec<String> = take(&log)
        .into_iter()
        .filter(|s| s.starts_with("multi"))
        .collect();
    assert_eq!(
        toggles,
        [
            "multi_selected(0, true)",
            "multi_selected(2, true)",
            "multi_selected(0, false)"
        ]
    );
}

#[test]
fn wheel_bar_keys_and_empty_space() {
    let (mut tree, list, log) = make_list(SelectMode::Single);
    let l = tree.item_list(list).unwrap();
    assert_eq!(l.content_height(), 640.0);
    assert!(l.shows_bar());
    // A notch scrolls an eighth of the view: 20 px.
    tree.input.set_mouse_position(vec2(50.0, 50.0));
    tree.input.scroll_wheel(vec2(0.0, -1.0));
    frame(&mut tree);
    assert_eq!(tree.item_list(list).unwrap().scroll_offset(), 20.0);
    click(&mut tree, at(3, 20.0));
    assert_eq!(tree.item_list(list).unwrap().selected_items(), [3]);
    take(&log);

    // Keyboard: the clicked list has focus; down selects the next item and
    // scrolls it into view, Enter activates it.
    for _ in 0..5 {
        tap(&mut tree, Key::Down);
    }
    let l = tree.item_list(list).unwrap();
    assert_eq!((l.selected_items(), l.current()), (vec![8], 8));
    assert_eq!(
        l.scroll_offset(),
        9.0 * 32.0 - 160.0,
        "item 8 at the bottom"
    );
    tap(&mut tree, Key::Enter);
    let log_now = take(&log);
    assert_eq!(log_now.last().unwrap(), "item_activated(8)");
    assert!(log_now.contains(&"item_selected(4)".to_owned()));

    // A short list leaves empty space below its items.
    tree.item_list_mut(list).unwrap().items.truncate(3);
    frame(&mut tree);
    click(&mut tree, vec2(50.0, 150.0));
    assert_eq!(take(&log), ["empty_clicked((50, 150), 1)"]);
}

/// Tabs "Audio", "Video", "Game" (pages are 100 x 60 color rects).
fn tabs() -> (SceneTree, NodeId, Log) {
    let log: Log = Rc::default();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let pages =
        ["Audio", "Video", "Game"].map(|name| Node::rect(name, vec2(100.0, 60.0), Color::WHITE));
    let ui = tree.add_child(
        root,
        Node::canvas_layer("UI", 1)
            .with_script(Recorder(log.clone()))
            .with_child(Node::tab_container("Tabs", vec2(300.0, 200.0)).with_children(pages)),
    );
    tree.flush_ready();
    let tabs = tree.get_node_from(ui, "Tabs").unwrap();
    for s in ["tab_selected", "tab_changed", "tab_clicked"] {
        tree.connect(tabs, s, ui, s);
    }
    frame(&mut tree);
    (tree, tabs, log)
}

fn visible_pages(tree: &SceneTree, tabs: NodeId) -> Vec<bool> {
    tree.tab_pages(tabs)
        .into_iter()
        .map(|p| tree.node(p).unwrap().visible)
        .collect()
}

#[test]
fn tab_containers_show_one_page() {
    let (mut tree, tabs, log) = tabs();
    assert_eq!(tree.current_tab(tabs), 0, "the first page starts current");
    assert_eq!(visible_pages(&tree, tabs), [true, false, false]);
    assert_eq!(tree.tab_titles(tabs), ["Audio", "Video", "Game"]);
    let c = tree.tab_container(tabs).unwrap();
    assert_eq!(c.size(), vec2(300.0, 200.0));
    let bar = c.tab_bar_height();
    assert_eq!(bar, 34.0);
    // The page fills the panel under the tabs, inside 8 px margins.
    let page = tree.tab_pages(tabs)[0];
    assert_eq!(
        tree.node(page).unwrap().transform.position,
        vec2(8.0, bar + 8.0)
    );

    // Clicking the "Game" tab.
    let (pos, size) = tree.tab_container(tabs).unwrap().tab_rect(2).unwrap();
    click(&mut tree, pos + size * 0.5);
    assert_eq!(tree.current_tab(tabs), 2);
    assert_eq!(visible_pages(&tree, tabs), [false, false, true]);
    assert_eq!(
        take(&log),
        ["tab_selected(2)", "tab_changed(2)", "tab_clicked(2)"]
    );
    // The same tab again: selected, not changed.
    click(&mut tree, pos + size * 0.5);
    assert_eq!(take(&log), ["tab_selected(2)", "tab_clicked(2)"]);

    // Focused (by the click), left and right switch tabs.
    tap(&mut tree, Key::Left);
    assert_eq!(tree.current_tab(tabs), 1);
    tap(&mut tree, Key::Left);
    tap(&mut tree, Key::Left);
    assert_eq!(tree.current_tab(tabs), 0, "stops at the first tab");

    // In code, and custom titles.
    tree.set_current_tab(tabs, 1);
    tree.set_tab_title(tabs, 1, "Graphics");
    frame(&mut tree);
    assert_eq!(visible_pages(&tree, tabs), [false, true, false]);
    assert_eq!(tree.tab_titles(tabs), ["Audio", "Graphics", "Game"]);
}

#[cfg(feature = "scene")]
#[test]
fn lists_and_tabs_in_scene_files() {
    use rge_core::PackedScene;
    let text = r#"(
        name: "Menu", type: "TabContainer", size: (300, 200), current_tab: 1,
        tab_titles: {0: "Players"},
        children: [
            (name: "List", type: "ItemList", items: ["Ann", "Bob", "Cid"], size: (200, 100),
             select_mode: Multi, max_columns: 2, selected: 1),
            (name: "Options", type: "VBoxContainer"),
        ],
    )"#;
    let scene = PackedScene::parse(text, ".").unwrap();
    let mut tree = SceneTree::new();
    let node = scene.instantiate(&mut tree).unwrap();
    let root = tree.root();
    let menu = tree.add_child(root, node);
    frame(&mut tree);
    assert_eq!(tree.current_tab(menu), 1);
    assert_eq!(tree.tab_titles(menu), ["Players", "Options"]);
    let list = tree.get_node_from(menu, "List").unwrap();
    let l = tree.item_list(list).unwrap();
    assert_eq!(
        (l.select_mode, l.max_columns, l.selected_items()),
        (SelectMode::Multi, 2, vec![1])
    );
    // Two columns: item 1 sits right of item 0.
    assert_eq!(l.item_rect(1).0, vec2(100.0, 0.0));
    let saved = PackedScene::pack(&tree, menu, ".")
        .unwrap()
        .to_ron()
        .unwrap();
    for needle in [
        "type: \"TabContainer\"",
        "current_tab: 1",
        "\"Players\"",
        "type: \"ItemList\"",
        "select_mode: Multi",
        "max_columns: 2",
    ] {
        assert!(saved.contains(needle), "missing {needle} in {saved}");
    }
}
