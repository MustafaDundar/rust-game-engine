//! The `Tree` control: items, selection, folding, checks, editing, drawing.

use std::cell::RefCell;
use std::rc::Rc;

use rge_core::prelude::*;
use rge_core::{StyleBox, TextEvent, Theme, Tree, TreeCellMode, TreeItemId, TreeSelectMode};

type Log = Rc<RefCell<Vec<String>>>;

/// Records signals as `method(args)`; big integers are item handles, shown as
/// the text of the item.
struct Recorder(Log);

impl Script for Recorder {
    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, args: &[Variant]) {
        let tree = ctx.tree.get_node_from(ctx.id, "Tree").unwrap();
        let t = ctx.tree.tree_view(tree).unwrap();
        let args: Vec<String> = args
            .iter()
            .map(|a| match a {
                Variant::Int(i) if t.is_valid(TreeItemId::from(*i)) => {
                    t.text(TreeItemId::from(*i), 0).to_owned()
                }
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

const SIGNALS: [&str; 12] = [
    "item_selected",
    "cell_selected",
    "multi_selected",
    "item_mouse_selected",
    "empty_clicked",
    "nothing_selected",
    "item_activated",
    "item_edited",
    "item_collapsed",
    "check_propagated_to_item",
    "column_title_clicked",
    "text_submitted",
];

const DT: f32 = 1.0 / 60.0;
/// Height of a row: 1.4 x font size 18, and 4 of separation.
const ROW: f32 = 29.0;

fn frame(tree: &mut SceneTree) {
    tree.process_step(DT);
    tree.input.end_frame();
}

/// Long enough that the next click is not a double click.
fn wait(tree: &mut SceneTree) {
    for _ in 0..30 {
        frame(tree);
    }
}

fn take(log: &Log) -> Vec<String> {
    std::mem::take(&mut *log.borrow_mut())
}

fn click_with(tree: &mut SceneTree, at: Vec2, button: MouseButton) {
    tree.input.set_mouse_position(at);
    tree.input.press(button);
    frame(tree);
    tree.input.release(button);
    frame(tree);
}

fn click(tree: &mut SceneTree, at: Vec2) {
    click_with(tree, at, MouseButton::Left);
}

fn tap(tree: &mut SceneTree, key: Key) {
    tree.input.press(key);
    frame(tree);
    tree.input.release(key);
    frame(tree);
}

fn send(tree: &mut SceneTree, event: TextEvent) {
    tree.input.push_text_event(event);
    frame(tree);
}

fn type_text(tree: &mut SceneTree, text: &str) {
    send(tree, TextEvent::Text(text.into()));
}

/// The middle of row `n` in the first column of a 300 wide tree.
fn row(n: usize) -> Vec2 {
    vec2(100.0, (n as f32 + 0.5) * ROW)
}

/// The fold arrow of row `n` at a depth.
fn arrow(n: usize, depth: usize) -> Vec2 {
    vec2(8.0 + 16.0 * depth as f32, (n as f32 + 0.5) * ROW)
}

/// A 300 x 200 tree named "Tree" at (0, 0) whose signals are recorded.
fn show(f: impl FnOnce(&mut Tree)) -> (SceneTree, NodeId, Log) {
    let log: Log = Rc::default();
    let mut tree = SceneTree::new();
    let root = tree.root();
    let ui = tree.add_child(
        root,
        Node::canvas_layer("UI", 1)
            .with_script(Recorder(log.clone()))
            .with_child(Node::tree("Tree", vec2(300.0, 200.0)).with_tree(f)),
    );
    tree.flush_ready();
    let id = tree.get_node_from(ui, "Tree").unwrap();
    for s in SIGNALS {
        tree.connect(id, s, ui, s);
    }
    frame(&mut tree);
    (tree, id, log)
}

/// Root > (Weapons > (Sword, Bow), Armor > Shield, Key), 2 columns.
///
/// ```text
/// 0 Items
/// 1   Weapons
/// 2     Sword   12
/// 3     Bow      8
/// 4   Armor
/// 5     Shield   3
/// 6   Key
/// ```
fn inventory(t: &mut Tree) {
    t.set_columns(2);
    let root = Some(t.add_item(None, ["Items"]));
    let weapons = Some(t.add_item(root, ["Weapons"]));
    t.add_item(weapons, ["Sword", "12"]);
    t.add_item(weapons, ["Bow", "8"]);
    let armor = Some(t.add_item(root, ["Armor"]));
    t.add_item(armor, ["Shield", "3"]);
    t.add_item(root, ["Key"]);
}

/// The item with a text in the first column.
fn find(t: &Tree, text: &str) -> TreeItemId {
    std::iter::successors(t.root(), |&i| t.next_in_tree(i))
        .find(|&i| t.text(i, 0) == text)
        .unwrap_or_else(|| panic!("no item {text}"))
}

fn at(tree: &SceneTree, id: NodeId, text: &str) -> TreeItemId {
    find(tree.tree_view(id).unwrap(), text)
}

fn texts(t: &Tree, items: &[TreeItemId]) -> Vec<String> {
    items.iter().map(|&i| t.text(i, 0).to_owned()).collect()
}

/// The texts of the rows, from top to bottom.
fn rows(t: &Tree) -> Vec<String> {
    let first =
        std::iter::successors(t.root(), |&i| t.next_in_tree(i)).find(|&i| t.is_visible_in_tree(i));
    let all: Vec<_> = std::iter::successors(first, |&i| t.next_visible(i, false)).collect();
    texts(t, &all)
}

fn current(tree: &SceneTree, id: NodeId) -> (String, usize) {
    let t = tree.tree_view(id).unwrap();
    let item = t.selected().expect("a current item");
    (t.text(item, 0).to_owned(), t.selected_column().unwrap())
}

// ----------------------------------------------------------------------
// Items
// ----------------------------------------------------------------------

#[test]
fn items_are_created_linked_and_removed() {
    let mut t = Tree::new(vec2(300.0, 200.0));
    assert_eq!(t.root(), None);
    let root = t.create_item(None, None);
    assert_eq!(t.root(), Some(root));
    // Without a parent: a child of the root.
    let b = t.create_item(None, None);
    let c = t.create_item(Some(root), None);
    let a = t.create_item(Some(root), Some(0));
    let mid = t.create_item(Some(root), Some(2));
    assert_eq!(t.children(root), [a, b, mid, c]);
    assert_eq!((t.child_count(root), t.item_count()), (4, 5));
    assert_eq!((t.index(a), t.index(mid), t.index(c)), (0, 2, 3));
    assert_eq!((t.child(root, 1), t.child(root, 4)), (Some(b), None));
    assert_eq!((t.next(b), t.prev(b)), (Some(mid), Some(a)));
    assert_eq!((t.next(c), t.prev(a)), (None, None));
    assert_eq!((t.parent(b), t.parent(root)), (Some(root), None));

    let deep = t.create_item(Some(mid), None);
    let deeper = t.create_item(Some(deep), None);
    assert_eq!(t.next_in_tree(deeper), Some(c));
    t.remove_item(mid);
    assert_eq!(t.children(root), [a, b, c]);
    assert_eq!(t.item_count(), 4);
    for gone in [mid, deep, deeper] {
        assert!(!t.is_valid(gone));
    }
    // Slots are reused, handles are not.
    let new = t.create_item(Some(root), None);
    assert!(![mid, deep, deeper].contains(&new));
    assert!(t.is_valid(new) && !t.is_valid(mid));

    // Handles of removed items do nothing.
    t.set_text(mid, 0, "x");
    t.remove_item(mid);
    assert_eq!((t.text(mid, 0), t.item_count()), ("", 5));
    assert_eq!(t.create_item(Some(mid), None), TreeItemId::NONE);
    assert!(!t.is_valid(TreeItemId::NONE));

    // Signals carry them as positive integers.
    let v = Variant::from(new);
    assert_eq!(v.as_int().map(TreeItemId::from), Some(new));
    assert!(i64::from(new) > 0);
    assert_eq!(TreeItemId::from(0), TreeItemId::NONE);

    t.clear();
    assert_eq!((t.root(), t.item_count()), (None, 0));
    assert!(!t.is_valid(root));
    let root = t.create_item(None, None);
    assert_eq!(t.root(), Some(root));
}

#[test]
fn items_move_but_not_into_themselves() {
    let mut t = Tree::new(vec2(300.0, 200.0));
    inventory(&mut t);
    let [root, weapons, sword, bow, armor, key] =
        ["Items", "Weapons", "Sword", "Bow", "Armor", "Key"].map(|s| find(&t, s));
    assert!(t.move_before(key, weapons));
    assert_eq!(texts(&t, &t.children(root)), ["Key", "Weapons", "Armor"]);
    assert!(t.move_after(key, armor));
    assert_eq!(texts(&t, &t.children(root)), ["Weapons", "Armor", "Key"]);
    assert!(t.move_after(weapons, armor), "with everything in it");
    assert_eq!(
        rows(&t),
        ["Items", "Armor", "Shield", "Weapons", "Sword", "Bow", "Key"]
    );
    assert!(t.move_to_parent(bow, armor, Some(0)));
    assert_eq!(texts(&t, &t.children(armor)), ["Bow", "Shield"]);
    assert_eq!(t.child_count(weapons), 1);
    assert!(t.move_to_parent(bow, armor, None), "within its parent");
    assert_eq!(texts(&t, &t.children(armor)), ["Shield", "Bow"]);

    let before = t.clone();
    assert!(!t.move_to_parent(weapons, sword, None));
    assert!(!t.move_to_parent(weapons, weapons, None));
    assert!(!t.move_before(weapons, sword));
    assert!(!t.move_after(weapons, weapons));
    assert!(!t.move_before(key, root), "the root has no siblings");
    assert!(!t.move_before(root, key));
    assert!(t == before);
}

#[test]
fn shown_rows_follow_folding_and_visibility() {
    let mut t = Tree::new(vec2(300.0, 200.0));
    inventory(&mut t);
    let [root, weapons, bow, armor, key] =
        ["Items", "Weapons", "Bow", "Armor", "Key"].map(|s| find(&t, s));
    t.set_collapsed(weapons, true);
    assert_eq!(rows(&t), ["Items", "Weapons", "Armor", "Shield", "Key"]);
    assert_eq!(t.next_visible(weapons, false), Some(armor));
    assert_eq!(t.prev_visible(armor, false), Some(weapons));
    assert_eq!(t.next_visible(key, false), None);
    assert_eq!(t.next_visible(key, true), Some(root));
    assert_eq!(t.prev_visible(root, false), None);
    assert_eq!(t.prev_visible(root, true), Some(key));
    assert!(!t.is_visible_in_tree(bow));
    t.set_item_visible(armor, false);
    assert_eq!(rows(&t), ["Items", "Weapons", "Key"]);

    t.set_collapsed_recursive(root, true);
    assert_eq!(rows(&t), ["Items"]);
    t.uncollapse_tree(bow);
    assert_eq!(rows(&t), ["Items", "Weapons", "Sword", "Bow", "Key"]);

    // A hidden root shows its children, folded or not.
    t.hide_root = true;
    t.set_collapsed(root, true);
    assert_eq!(rows(&t), ["Weapons", "Sword", "Bow", "Key"]);

    t.set_custom_minimum_height(weapons, 60.0);
    assert_eq!(t.item_area_rect(weapons, None).unwrap().size.y, 64.0);
    assert_eq!(t.item_area_rect(key, None).unwrap().position.y, 64.0 + 58.0);
    assert_eq!(t.item_area_rect(armor, None), None);
}

// ----------------------------------------------------------------------
// Columns
// ----------------------------------------------------------------------

#[test]
fn columns_share_the_width() {
    let (mut tree, id, _) = show(|t| {
        t.set_columns(3);
        t.add_item(None, ["a", "b", "c"]);
        t.set_column_expand(1, false);
        t.set_column_custom_minimum_width(1, 60.0);
        t.set_column_expand_ratio(2, 3);
    });
    let widths = |tree: &SceneTree| {
        let t = tree.tree_view(id).unwrap();
        [0, 1, 2].map(|c| t.column_width(c))
    };
    let w = widths(&tree);
    assert_eq!(w.iter().sum::<f32>(), 300.0);
    assert_eq!(w[1], 60.0);
    assert!(w[2] > 2.0 * w[0], "three parts against one: {w:?}");

    // A long text makes its column wider, and the tree scroll sideways.
    let t = tree.tree_view_mut(id).unwrap();
    let item = t.root().unwrap();
    t.set_text(
        item,
        1,
        "a text far wider than the whole of this control is",
    );
    frame(&mut tree);
    assert!(widths(&tree)[1] > 300.0);
    assert_eq!(tree.tree_view(id).unwrap().shows_bars(), (true, false));
    // Unless the column clips.
    tree.tree_view_mut(id)
        .unwrap()
        .set_column_clip_content(1, true);
    assert_eq!(widths(&tree)[1], 60.0);
    assert_eq!(tree.tree_view(id).unwrap().shows_bars(), (false, false));

    // Positions.
    let t = tree.tree_view(id).unwrap();
    let w = widths(&tree);
    assert_eq!(t.item_at_position(vec2(10.0, 10.0)), Some(item));
    assert_eq!(t.column_at_position(vec2(w[0] + 1.0, 10.0)), Some(1));
    assert_eq!(t.column_at_position(vec2(299.0, 10.0)), Some(2));
    assert_eq!(t.item_at_position(vec2(10.0, 100.0)), None);
    assert_eq!(t.item_at_position(vec2(-1.0, 10.0)), None);
    let r = t.item_area_rect(item, Some(1)).unwrap();
    assert_eq!((r.position, r.size), (vec2(w[0], 0.0), vec2(60.0, ROW)));

    // Fewer columns drop their cells.
    let t = tree.tree_view_mut(id).unwrap();
    t.set_columns(1);
    assert_eq!((t.columns(), t.text(item, 1)), (1, ""));
    t.set_columns(2);
    assert_eq!((t.text(item, 0), t.text(item, 1)), ("a", ""));
}

#[test]
fn titles_are_clicked() {
    let (mut tree, id, log) = show(|t| {
        inventory(t);
        t.column_titles_visible = true;
        t.set_column_title(0, "Name");
        t.set_column_title(1, "Count");
    });
    let t = tree.tree_view(id).unwrap();
    let top = t.item_area_rect(t.root().unwrap(), None).unwrap().position;
    assert_eq!(top.y, 30.0, "rows start below the titles");
    let second = vec2(t.column_width(0) + 5.0, 10.0);
    click(&mut tree, vec2(20.0, 10.0));
    click_with(&mut tree, second, MouseButton::Right);
    assert_eq!(
        take(&log),
        ["column_title_clicked(0, 1)", "column_title_clicked(1, 2)"]
    );
    // Released over another title, or off the control: no click.
    tree.input.set_mouse_position(vec2(20.0, 10.0));
    tree.input.press(MouseButton::Left);
    frame(&mut tree);
    tree.input.set_mouse_position(second);
    tree.input.release(MouseButton::Left);
    frame(&mut tree);
    assert_eq!(take(&log), Vec::<String>::new());
}

// ----------------------------------------------------------------------
// Selection
// ----------------------------------------------------------------------

#[test]
fn single_mode_selects_a_cell() {
    let (mut tree, id, log) = show(inventory);
    click(&mut tree, row(2));
    assert_eq!(
        take(&log),
        [
            "cell_selected()",
            "item_selected()",
            "item_mouse_selected((100, 72.5), 1)"
        ]
    );
    assert_eq!(current(&tree, id), ("Sword".into(), 0));
    assert_eq!(tree.focused(), Some(id));
    wait(&mut tree);
    click(&mut tree, row(2));
    assert_eq!(take(&log), ["item_mouse_selected((100, 72.5), 1)"]);
    tree.tree_view_mut(id).unwrap().allow_reselect = true;
    wait(&mut tree);
    click(&mut tree, row(2));
    assert_eq!(take(&log).len(), 3);

    // Another column of the same item is another cell.
    click(&mut tree, vec2(290.0, 72.5));
    assert_eq!(current(&tree, id), ("Sword".into(), 1));
    let t = tree.tree_view(id).unwrap();
    let sword = find(t, "Sword");
    assert!(t.is_selected(sword, 1) && !t.is_selected(sword, 0));
    take(&log);

    // The right button selects too, and says which button it was.
    click_with(&mut tree, row(3), MouseButton::Right);
    assert_eq!(
        take(&log),
        [
            "cell_selected()",
            "item_selected()",
            "item_mouse_selected((100, 101.5), 2)"
        ]
    );
    tree.tree_view_mut(id).unwrap().allow_rmb_select = false;
    click_with(&mut tree, row(2), MouseButton::Right);
    assert_eq!(take(&log), Vec::<String>::new());

    // Cells that can't be selected.
    let bow = at(&tree, id, "Bow");
    let t = tree.tree_view_mut(id).unwrap();
    t.set_selectable(bow, 0, false);
    t.deselect_all();
    assert_eq!((t.selected(), t.selected_items()), (None, vec![]));
    click(&mut tree, row(3));
    assert_eq!(take(&log), Vec::<String>::new());
    assert_eq!(tree.tree_view(id).unwrap().selected(), None);
}

#[test]
fn row_mode_selects_all_columns() {
    let (mut tree, id, log) = show(|t| {
        inventory(t);
        t.select_mode = TreeSelectMode::Row;
    });
    click(&mut tree, vec2(290.0, 72.5));
    assert_eq!(
        take(&log),
        ["item_selected()", "item_mouse_selected((290, 72.5), 1)"]
    );
    let t = tree.tree_view(id).unwrap();
    let sword = find(t, "Sword");
    assert!(t.is_selected(sword, 0) && t.is_selected(sword, 1));
    assert_eq!(current(&tree, id), ("Sword".into(), 0));
}

#[test]
fn multi_mode_adds_ranges_and_toggles() {
    let (mut tree, id, log) = show(|t| {
        inventory(t);
        t.select_mode = TreeSelectMode::Multi;
    });
    click(&mut tree, row(1));
    assert_eq!(
        take(&log),
        [
            "cell_selected()",
            "multi_selected(Weapons, 0, true)",
            "item_mouse_selected((100, 43.5), 1)"
        ]
    );
    // Shift: every cell of the rows in between.
    tree.input.press(Key::LeftShift);
    click(&mut tree, row(3));
    tree.input.release(Key::LeftShift);
    let log_now = take(&log);
    assert_eq!(
        log_now[..5],
        [
            "multi_selected(Weapons, 1, true)",
            "multi_selected(Sword, 0, true)",
            "multi_selected(Sword, 1, true)",
            "multi_selected(Bow, 0, true)",
            "multi_selected(Bow, 1, true)",
        ]
    );
    let t = tree.tree_view(id).unwrap();
    assert_eq!(texts(t, &t.selected_items()), ["Weapons", "Sword", "Bow"]);
    let first = t.next_selected(None).unwrap();
    assert_eq!(t.text(first, 0), "Weapons");
    assert_eq!(t.next_selected(Some(find(t, "Bow"))), None);
    assert_eq!(current(&tree, id).0, "Weapons", "the cursor stays");

    // Ctrl adds and removes.
    tree.input.press(Key::LeftCtrl);
    click(&mut tree, row(6));
    click(&mut tree, row(2));
    tree.input.release(Key::LeftCtrl);
    assert_eq!(
        take(&log),
        [
            "multi_selected(Key, 0, true)",
            "item_mouse_selected((100, 188.5), 1)",
            "multi_selected(Sword, 0, false)",
        ]
    );
    // The right button keeps the selection it lands on.
    click_with(&mut tree, row(3), MouseButton::Right);
    assert_eq!(take(&log), ["item_mouse_selected((100, 101.5), 2)"]);
    // A plain click leaves one cell.
    wait(&mut tree);
    click(&mut tree, row(6));
    let log_now = take(&log);
    assert_eq!(log_now[0], "multi_selected(Weapons, 0, false)");
    assert!(log_now.contains(&"multi_selected(Bow, 1, false)".to_owned()));
    let t = tree.tree_view(id).unwrap();
    assert_eq!(texts(t, &t.selected_items()), ["Key"]);

    // From code.
    let (sword, key) = (at(&tree, id, "Sword"), at(&tree, id, "Key"));
    let t = tree.tree_view_mut(id).unwrap();
    t.select(sword, 1);
    assert_eq!(t.selected_items(), [sword, key]);
    t.deselect(key, 0);
    assert_eq!(t.selected_items(), [sword]);
}

#[test]
fn empty_space_and_other_nodes() {
    let (mut tree, id, log) = show(|t| {
        t.add_item(None, ["Only"]);
    });
    click(&mut tree, row(0));
    take(&log);
    click(&mut tree, vec2(50.0, 150.0));
    assert_eq!(
        take(&log),
        ["empty_clicked((50, 150), 1)", "nothing_selected()"]
    );
    click_with(&mut tree, vec2(50.0, 150.0), MouseButton::Right);
    assert_eq!(take(&log), ["empty_clicked((50, 150), 2)"]);
    assert_eq!(current(&tree, id).0, "Only", "the selection stays");

    // A tree on top takes the click.
    let ui = tree.node(id).unwrap().parent().unwrap();
    tree.add_child(ui, Node::tree("Top", vec2(300.0, 200.0)));
    frame(&mut tree);
    click(&mut tree, vec2(50.0, 150.0));
    assert_eq!(take(&log), Vec::<String>::new());
}

#[test]
fn signals_from_code() {
    let (mut tree, id, log) = show(inventory);
    let [weapons, sword, items] = ["Weapons", "Sword", "Items"].map(|s| at(&tree, id, s));
    tree.set_tree_selected(id, sword, 1);
    frame(&mut tree);
    assert_eq!(take(&log), ["cell_selected()", "item_selected()"]);
    // Folding a branch away moves the cursor to it.
    tree.set_tree_item_collapsed(id, weapons, true);
    tree.set_tree_item_collapsed(id, weapons, true);
    frame(&mut tree);
    assert_eq!(
        take(&log),
        [
            "cell_selected()",
            "item_selected()",
            "item_collapsed(Weapons)"
        ]
    );
    assert_eq!(current(&tree, id), ("Weapons".into(), 1));
    tree.uncollapse_tree_item(id, sword);
    frame(&mut tree);
    assert_eq!(take(&log), ["item_collapsed(Weapons)"]);
    tree.set_tree_item_collapsed_recursive(id, items, true);
    frame(&mut tree);
    assert_eq!(rows(tree.tree_view(id).unwrap()), ["Items"]);
    // The plain methods are quiet.
    take(&log);
    let t = tree.tree_view_mut(id).unwrap();
    t.set_collapsed(items, false);
    t.set_selected(items, 0);
    frame(&mut tree);
    assert_eq!(take(&log), Vec::<String>::new());
}

// ----------------------------------------------------------------------
// Folding and activating with the mouse
// ----------------------------------------------------------------------

#[test]
fn fold_arrows() {
    let (mut tree, id, log) = show(inventory);
    click(&mut tree, arrow(1, 1));
    assert_eq!(take(&log), ["item_collapsed(Weapons)"]);
    assert_eq!(
        rows(tree.tree_view(id).unwrap()),
        ["Items", "Weapons", "Armor", "Shield", "Key"]
    );
    click(&mut tree, arrow(1, 1));
    assert_eq!(rows(tree.tree_view(id).unwrap()).len(), 7);
    take(&log);

    // Shift: the whole branch, both ways.
    tree.input.press(Key::LeftShift);
    click(&mut tree, arrow(0, 0));
    let t = tree.tree_view(id).unwrap();
    assert_eq!(rows(t), ["Items"]);
    assert!(t.is_collapsed(find(t, "Weapons")) && t.is_collapsed(find(t, "Armor")));
    click(&mut tree, arrow(0, 0));
    tree.input.release(Key::LeftShift);
    assert_eq!(rows(tree.tree_view(id).unwrap()).len(), 7);
    take(&log);

    // No arrow on a leaf, when disabled or hidden: a click selects.
    let weapons = at(&tree, id, "Weapons");
    click(&mut tree, arrow(6, 1));
    assert_eq!(current(&tree, id).0, "Key");
    tree.tree_view_mut(id)
        .unwrap()
        .set_disable_folding(weapons, true);
    click(&mut tree, arrow(1, 1));
    assert_eq!(current(&tree, id).0, "Weapons");
    tree.tree_view_mut(id).unwrap().hide_folding = true;
    click(&mut tree, arrow(4, 1));
    assert_eq!(current(&tree, id).0, "Armor");
    assert!(!take(&log).iter().any(|s| s.starts_with("item_collapsed")));
}

#[test]
fn double_click_activates() {
    let (mut tree, id, log) = show(inventory);
    click(&mut tree, row(3));
    take(&log);
    click(&mut tree, row(3));
    assert_eq!(take(&log), ["item_activated()"]);
    // A third click starts over; clicks on two cells don't add up.
    click(&mut tree, row(3));
    click(&mut tree, row(2));
    assert!(!take(&log).contains(&"item_activated()".into()));
    assert!(tree.tree_view(id).unwrap().editor().is_none());
}

// ----------------------------------------------------------------------
// Check boxes
// ----------------------------------------------------------------------

#[test]
fn check_boxes_toggle_and_propagate() {
    let (mut tree, id, log) = show(|t| {
        inventory(t);
        let mut at = t.root();
        while let Some(i) = at {
            t.set_cell_mode(i, 0, TreeCellMode::Check);
            t.set_editable(i, 0, t.text(i, 0) != "Key");
            at = t.next_in_tree(i);
        }
    });
    let [items, weapons, sword, bow] =
        ["Items", "Weapons", "Sword", "Bow"].map(|s| at(&tree, id, s));
    click(&mut tree, row(2));
    assert_eq!(take(&log).last().unwrap(), "item_edited()");
    let t = tree.tree_view(id).unwrap();
    assert!(t.is_checked(sword, 0));
    assert_eq!((t.edited(), t.edited_column()), (Some(sword), Some(0)));

    tree.propagate_tree_check(id, sword, 0);
    frame(&mut tree);
    assert_eq!(
        take(&log),
        [
            "check_propagated_to_item(Sword, 0)",
            "check_propagated_to_item(Weapons, 0)",
            "check_propagated_to_item(Items, 0)",
        ]
    );
    let t = tree.tree_view_mut(id).unwrap();
    assert!(t.is_indeterminate(weapons, 0) && t.is_indeterminate(items, 0));
    assert!(!t.is_checked(weapons, 0));
    t.set_checked(bow, 0, true);
    t.propagate_check(bow, 0);
    assert!(t.is_checked(weapons, 0) && !t.is_indeterminate(weapons, 0));
    assert!(t.is_indeterminate(items, 0));
    // Down as well: children first, then parents.
    t.set_checked(weapons, 0, false);
    let through = t.propagate_check(weapons, 0);
    assert_eq!(texts(t, &through), ["Weapons", "Sword", "Bow", "Items"]);
    assert!(!t.is_checked(sword, 0) && !t.is_checked(bow, 0));
    assert!(!t.is_indeterminate(items, 0) && !t.is_checked(items, 0));

    // Locked for the player; clicking a half checked one checks it.
    click(&mut tree, row(6));
    let key = at(&tree, id, "Key");
    assert!(!tree.tree_view(id).unwrap().is_checked(key, 0));
    tree.tree_view_mut(id)
        .unwrap()
        .set_indeterminate(items, 0, true);
    click(&mut tree, row(0));
    let t = tree.tree_view(id).unwrap();
    assert!(t.is_checked(items, 0) && !t.is_indeterminate(items, 0));
    // The keyboard toggles too.
    tap(&mut tree, Key::Enter);
    assert!(!tree.tree_view(id).unwrap().is_checked(items, 0));
}

// ----------------------------------------------------------------------
// Keyboard
// ----------------------------------------------------------------------

#[test]
fn keys_move_fold_and_leave() {
    let (mut tree, id, log) = show(|t| {
        inventory(t);
        t.select_mode = TreeSelectMode::Row;
    });
    tree.grab_focus(id);
    let now = |tree: &SceneTree| current(tree, id).0;
    tap(&mut tree, Key::Down);
    assert_eq!(now(&tree), "Items", "the first row first");
    tap(&mut tree, Key::Down);
    tap(&mut tree, Key::Down);
    assert_eq!(now(&tree), "Sword");
    tap(&mut tree, Key::Right);
    assert_eq!(now(&tree), "Sword", "nothing below a leaf");
    tap(&mut tree, Key::Left);
    assert_eq!(now(&tree), "Weapons", "a leaf goes to its parent");
    take(&log);
    tap(&mut tree, Key::Left);
    assert_eq!(take(&log), ["item_collapsed(Weapons)"]);
    tap(&mut tree, Key::Down);
    assert_eq!(now(&tree), "Armor", "over what is folded");
    tap(&mut tree, Key::Up);
    tap(&mut tree, Key::Right);
    assert_eq!(rows(tree.tree_view(id).unwrap()).len(), 7);
    tap(&mut tree, Key::Right);
    assert_eq!(now(&tree), "Sword");
    tap(&mut tree, Key::Left);
    tap(&mut tree, Key::Left);
    tap(&mut tree, Key::Left);
    assert_eq!(now(&tree), "Items");
    take(&log);
    tap(&mut tree, Key::Enter);
    assert_eq!(take(&log), ["item_activated()"]);

    // Rows that can't be selected are skipped.
    let weapons = at(&tree, id, "Weapons");
    let t = tree.tree_view_mut(id).unwrap();
    t.set_collapsed(weapons, false);
    t.set_selectable(weapons, 0, false);
    t.set_selectable(weapons, 1, false);
    tap(&mut tree, Key::Down);
    assert_eq!(now(&tree), "Sword");

    // At the ends, focus moves on.
    let ui = tree.node(id).unwrap().parent().unwrap();
    let below = tree.add_child(
        ui,
        Node::button("Below", "ok", vec2(300.0, 30.0)).with_position(vec2(0.0, 220.0)),
    );
    for _ in 0..4 {
        tap(&mut tree, Key::Down);
    }
    assert_eq!((now(&tree), tree.focused()), ("Key".into(), Some(id)));
    tap(&mut tree, Key::Down);
    assert_eq!((now(&tree), tree.focused()), ("Key".into(), Some(below)));
}

#[test]
fn keys_between_columns_and_multi() {
    let (mut tree, id, log) = show(inventory);
    let sword = at(&tree, id, "Sword");
    tree.tree_view_mut(id).unwrap().set_selected(sword, 0);
    tree.grab_focus(id);
    tap(&mut tree, Key::Right);
    assert_eq!(current(&tree, id), ("Sword".into(), 1));
    tap(&mut tree, Key::Down);
    assert_eq!(current(&tree, id), ("Bow".into(), 1));
    tap(&mut tree, Key::Left);
    assert_eq!(current(&tree, id), ("Bow".into(), 0));

    // Multi: arrows move the cursor, Space selects.
    let t = tree.tree_view_mut(id).unwrap();
    t.deselect_all();
    t.select_mode = TreeSelectMode::Multi;
    take(&log);
    tap(&mut tree, Key::Down);
    tap(&mut tree, Key::Down);
    assert_eq!(take(&log), ["cell_selected()", "cell_selected()"]);
    assert!(tree.tree_view(id).unwrap().selected_items().is_empty());
    tap(&mut tree, Key::Space);
    tap(&mut tree, Key::Down);
    tap(&mut tree, Key::Space);
    let t = tree.tree_view(id).unwrap();
    assert_eq!(texts(t, &t.selected_items()), ["Weapons", "Sword"]);
    assert_eq!(
        take(&log),
        [
            "multi_selected(Weapons, 0, true)",
            "cell_selected()",
            "multi_selected(Sword, 0, true)"
        ]
    );
    tap(&mut tree, Key::Space);
    assert_eq!(take(&log), ["multi_selected(Sword, 0, false)"]);
}

// ----------------------------------------------------------------------
// Scrolling
// ----------------------------------------------------------------------

/// A hidden root with `n` items "Item 0"... .
fn long(n: usize) -> impl FnOnce(&mut Tree) {
    move |t| {
        t.hide_root = true;
        let root = Some(t.create_item(None, None));
        for i in 0..n {
            t.add_item(root, [format!("Item {i}")]);
        }
    }
}

#[test]
fn wheel_bars_and_keys_scroll() {
    let (mut tree, id, log) = show(long(20));
    let content = 20.0 * ROW;
    let y = |tree: &SceneTree| tree.tree_view(id).unwrap().scroll_offset().y;
    assert_eq!(tree.tree_view(id).unwrap().shows_bars(), (false, true));
    tree.input.set_mouse_position(vec2(100.0, 100.0));
    tree.input.scroll_wheel(vec2(0.0, -2.0));
    frame(&mut tree);
    assert_eq!(y(&tree), 50.0, "an eighth of the view per notch");
    click(&mut tree, vec2(100.0, 10.0));
    assert_eq!(current(&tree, id).0, "Item 2", "clicks see the scrolling");
    tree.input.scroll_wheel(vec2(0.0, 100.0));
    frame(&mut tree);
    assert_eq!(y(&tree), 0.0);

    // Dragging the grabber to the end; it goes on outside of the control.
    tree.input.set_mouse_position(vec2(296.0, 5.0));
    tree.input.press(MouseButton::Left);
    frame(&mut tree);
    assert_eq!(y(&tree), 0.0, "grabbed where it is");
    tree.input.set_mouse_position(vec2(400.0, 500.0));
    frame(&mut tree);
    assert_eq!(y(&tree), content - 200.0);
    tree.input.release(MouseButton::Left);
    frame(&mut tree);
    tree.input.set_mouse_position(vec2(296.0, 5.0));
    frame(&mut tree);
    assert_eq!(y(&tree), content - 200.0, "let go");
    // A click on the track jumps there.
    click(&mut tree, vec2(296.0, 100.0));
    assert!((y(&tree) - (content - 200.0) * 0.5).abs() < 1.0);
    assert_eq!(current(&tree, id).0, "Item 2");

    // The cursor row is kept in view.
    tap(&mut tree, Key::Down);
    assert_eq!(
        (current(&tree, id).0, y(&tree)),
        ("Item 3".into(), 3.0 * ROW)
    );
    for _ in 0..16 {
        tap(&mut tree, Key::Down);
    }
    assert_eq!(y(&tree), content - 200.0);

    // From code.
    take(&log);
    let t = tree.tree_view_mut(id).unwrap();
    let ten = find(t, "Item 10");
    t.scroll_to_item(ten, false);
    assert_eq!(t.scroll_offset().y, 10.0 * ROW, "only as far as needed");
    t.scroll_to_item(ten, true);
    assert_eq!(t.scroll_offset().y, 10.5 * ROW - 100.0);
    // Shorter content pulls the offset back.
    for i in 5..20 {
        let item = find(t, &format!("Item {i}"));
        t.remove_item(item);
    }
    assert_eq!(t.scroll_offset().y, 0.0);
    assert_eq!(t.selected(), None, "removed with its item");
}

#[test]
fn wheel_is_left_to_the_container_around() {
    let mut tree = SceneTree::new();
    let root = tree.root();
    let layer = tree.add_child(
        root,
        Node::canvas_layer("UI", 1).with_child(
            Node::scroll_container("Scroll", vec2(300.0, 100.0)).with_child(
                Node::vbox("Box").with_children([
                    Node::tree("Tree", vec2(300.0, 200.0)).with_tree(long(2)),
                    Node::tree("Other", vec2(300.0, 200.0)).with_tree(long(2)),
                ]),
            ),
        ),
    );
    tree.flush_ready();
    let scroll = tree.get_node_from(layer, "Scroll").unwrap();
    frame(&mut tree);
    let offset = |tree: &SceneTree| tree.scroll_container(scroll).unwrap().scroll().y;
    tree.input.set_mouse_position(vec2(100.0, 50.0));
    tree.input.scroll_wheel(vec2(0.0, -1.0));
    frame(&mut tree);
    assert!(offset(&tree) > 0.0, "a tree that fits does not take it");
}

#[test]
fn sideways_scrolling() {
    let (mut tree, id, _) = show(|t| {
        let root = Some(t.create_item(None, None));
        for i in 0..20 {
            t.add_item(
                root,
                [format!(
                    "Item {i} with a text that is far too long to fit in it"
                )],
            );
        }
    });
    let t = tree.tree_view(id).unwrap();
    assert_eq!(t.shows_bars(), (true, true));
    tree.input.set_mouse_position(vec2(100.0, 100.0));
    tree.input.press(Key::LeftShift);
    tree.input.scroll_wheel(vec2(0.0, -1.0));
    frame(&mut tree);
    tree.input.release(Key::LeftShift);
    assert_eq!(tree.tree_view(id).unwrap().scroll_offset(), vec2(36.5, 0.0));
    tree.tree_view_mut(id).unwrap().scroll_horizontal_enabled = false;
    assert_eq!(tree.tree_view(id).unwrap().shows_bars(), (false, true));
}

// ----------------------------------------------------------------------
// Editing
// ----------------------------------------------------------------------

#[test]
fn edits_deep_items_in_view() {
    let (mut tree, id, _) = show(|t| {
        let mut parent = None;
        for i in 0..40 {
            let item = t.create_item(parent, None);
            t.set_text(item, 0, format!("Item {i}"));
            t.set_editable(item, 0, true);
            parent = Some(item);
        }
        t.set_selected(parent.unwrap(), 0);
    });
    assert!(tree.tree_view(id).unwrap().shows_bars().0);
    assert!(tree.edit_tree_selected(id, false));
    frame(&mut tree);
    let t = tree.tree_view(id).unwrap();
    // The lines before the name take more than the view is wide.
    let name = 39.0 * t.item_margin - t.scroll_offset().x;
    assert!((0.0..t.size.x - 40.0).contains(&name), "{name}");
}

/// The inventory with an editable first column, and the "Bow" being edited.
fn editing() -> (SceneTree, NodeId, Log) {
    let (mut tree, id, log) = show(|t| {
        inventory(t);
        let mut at = t.root();
        while let Some(i) = at {
            t.set_editable(i, 0, true);
            at = t.next_in_tree(i);
        }
    });
    click(&mut tree, row(3));
    assert!(tree.tree_view(id).unwrap().editor().is_none());
    take(&log);
    click(&mut tree, row(3));
    assert_eq!(take(&log), ["item_mouse_selected((100, 101.5), 1)"]);
    let t = tree.tree_view(id).unwrap();
    assert_eq!(t.editor().unwrap().text(), "Bow");
    (tree, id, log)
}

#[test]
fn double_click_edits_and_enter_commits() {
    let (mut tree, id, log) = editing();
    let bow = at(&tree, id, "Bow");
    assert!(tree.is_editing_text() && tree.input.is_keyboard_captured());
    assert_eq!(tree.selected_text(), "Bow", "all of it is selected");
    type_text(&mut tree, "Long");
    type_text(&mut tree, "bow");
    // Editing keys work as in a LineEdit.
    send(&mut tree, TextEvent::SelectWordLeft);
    send(&mut tree, TextEvent::Cut);
    assert_eq!(tree.clipboard_get(), "Longbow");
    send(&mut tree, TextEvent::Paste("Elven bow".into()));
    send(&mut tree, TextEvent::Home);
    send(&mut tree, TextEvent::Delete);
    type_text(&mut tree, "e");
    // Arrow keys belong to the text.
    tap(&mut tree, Key::Down);
    let t = tree.tree_view(id).unwrap();
    assert_eq!((t.text(bow, 0), t.selected()), ("Bow", Some(bow)));
    assert_eq!(take(&log), Vec::<String>::new());

    // Enter commits, without activating the item in the same frame.
    tree.input.press(Key::Enter);
    tree.input.push_text_event(TextEvent::Enter);
    frame(&mut tree);
    tree.input.release(Key::Enter);
    frame(&mut tree);
    assert_eq!(take(&log), ["item_edited()"]);
    let t = tree.tree_view(id).unwrap();
    assert_eq!(t.text(bow, 0), "elven bow");
    assert_eq!((t.edited(), t.edited_column()), (Some(bow), Some(0)));
    assert!(t.editor().is_none() && !tree.is_editing_text());
    assert_eq!(tree.selected_text(), "");
    assert_eq!(tree.focused(), Some(id));

    // Enter on the cursor edits again.
    tap(&mut tree, Key::Enter);
    assert!(tree.is_editing_text());
    type_text(&mut tree, "Crossbow");
    send(&mut tree, TextEvent::Escape);
    let t = tree.tree_view(id).unwrap();
    assert_eq!(t.text(bow, 0), "elven bow", "Escape keeps the old text");
    assert!(t.editor().is_none());
    assert_eq!(take(&log), Vec::<String>::new());
}

#[test]
fn clicking_elsewhere_commits() {
    // On another item.
    let (mut tree, id, log) = editing();
    let bow = at(&tree, id, "Bow");
    type_text(&mut tree, "Sling");
    click(&mut tree, row(1));
    assert_eq!(tree.tree_view(id).unwrap().text(bow, 0), "Sling");
    assert_eq!(take(&log)[0], "item_edited()");
    assert_eq!(current(&tree, id).0, "Weapons");
    assert!(!tree.is_editing_text());

    // Outside of the tree, on a line edit: it takes over.
    let (mut tree, id, log) = editing();
    let bow = at(&tree, id, "Bow");
    let ui = tree.node(id).unwrap().parent().unwrap();
    let field = tree.add_child(
        ui,
        Node::line_edit("Field", "", vec2(200.0, 30.0)).with_position(vec2(0.0, 250.0)),
    );
    type_text(&mut tree, "Sling");
    click(&mut tree, vec2(50.0, 260.0));
    assert_eq!(tree.tree_view(id).unwrap().text(bow, 0), "Sling");
    assert_eq!(take(&log), ["item_edited()"]);
    assert_eq!(tree.focused(), Some(field));
    type_text(&mut tree, "abc");
    assert_eq!(tree.line_edit(field).unwrap().text(), "abc");
    // And back: the field stops editing.
    click(&mut tree, row(5));
    assert_eq!(tree.focused(), Some(id));
    assert!(!tree.is_editing_text());

    // Hidden while editing.
    let (mut tree, id, log) = editing();
    type_text(&mut tree, "Sling");
    tree.node_mut(id).unwrap().visible = false;
    frame(&mut tree);
    assert_eq!(take(&log), ["item_edited()"]);
    assert!(!tree.is_editing_text());

    // An item removed while it is edited takes its editor along.
    let (mut tree, id, log) = editing();
    let bow = at(&tree, id, "Bow");
    tree.tree_view_mut(id).unwrap().remove_item(bow);
    frame(&mut tree);
    assert!(!tree.is_editing_text());
    assert_eq!(take(&log), Vec::<String>::new());
}

#[test]
fn the_mouse_selects_in_the_editor() {
    let (mut tree, id, _) = editing();
    type_text(&mut tree, "one two");
    let r = {
        let t = tree.tree_view(id).unwrap();
        t.item_area_rect(find(t, "Bow"), Some(0)).unwrap()
    };
    let y = r.center().y;
    // From the start of the text to the far right.
    tree.input.set_mouse_position(vec2(3.0 * 16.0 + 1.0, y));
    tree.input.press(MouseButton::Left);
    frame(&mut tree);
    assert_eq!(
        tree.tree_view(id).unwrap().editor().unwrap().caret_column(),
        0
    );
    tree.input.set_mouse_position(vec2(140.0, y));
    frame(&mut tree);
    tree.input.release(MouseButton::Left);
    frame(&mut tree);
    assert_eq!(tree.selected_text(), "one two");
    wait(&mut tree);
    // A double click takes a word.
    click(&mut tree, vec2(55.0, y));
    assert_eq!(tree.selected_text(), "");
    click(&mut tree, vec2(55.0, y));
    assert_eq!(tree.selected_text(), "one");
    assert!(tree.is_editing_text());
}

#[test]
fn the_text_of_an_edited_cell_is_drawn() {
    let (mut tree, id, _) = show(inventory);
    let glyphs = |tree: &mut SceneTree| {
        frame(tree);
        let items = tree.draw_list().items;
        let glyphs = items.iter().filter(|i| i.texture != TextureId::WHITE);
        glyphs.count()
    };
    let sword = at(&tree, id, "Sword");
    tree.set_tree_selected(id, sword, 0);
    let before = glyphs(&mut tree);
    assert!(tree.edit_tree_selected(id, true));
    assert_eq!(glyphs(&mut tree), before);
    type_text(&mut tree, "S");
    assert_eq!(glyphs(&mut tree), before - "word".len());
}

#[test]
fn editing_from_code() {
    let (mut tree, id, log) = show(inventory);
    assert!(!tree.edit_tree_selected(id, true), "nothing is selected");
    let sword = at(&tree, id, "Sword");
    tree.tree_view_mut(id).unwrap().set_selected(sword, 1);
    assert!(!tree.edit_tree_selected(id, false), "not editable");
    assert!(tree.edit_tree_selected(id, true));
    assert_eq!(tree.focused(), Some(id));
    let e = tree.tree_view_mut(id).unwrap().editor_mut().unwrap();
    e.max_length = 3;
    type_text(&mut tree, "98765");
    send(&mut tree, TextEvent::Enter);
    assert_eq!(tree.tree_view(id).unwrap().text(sword, 1), "987");
    assert_eq!(take(&log), ["item_edited()"]);
}

// ----------------------------------------------------------------------
// Drawing
// ----------------------------------------------------------------------

#[test]
fn texts_are_clipped_to_their_cells() {
    let (mut tree, id, _) = show(|t| {
        t.set_columns(2);
        let root = Some(t.add_item(None, ["a very long text that has to be cut off", "b"]));
        for i in 0..40 {
            t.add_item(root, [format!("row {i}"), "x".into()]);
        }
        t.set_column_clip_content(0, true);
        t.set_column_custom_minimum_width(1, 200.0);
        t.set_column_expand(1, false);
        t.set_column_expand(0, false);
        t.set_column_custom_minimum_width(0, 80.0);
    });
    let list = tree.draw_list();
    let clips: Vec<[f32; 4]> = list.items.iter().filter_map(|i| i.clip).collect();
    assert!(clips.len() > 20);
    let r = [0.0, 0.0, 300.0, 200.0];
    assert!(
        clips
            .iter()
            .all(|c| c[0] >= r[0] && c[1] >= r[1] && c[2] <= r[2] && c[3] <= r[3]),
        "nothing leaves the control"
    );
    let first = clips.iter().filter(|c| c[2] <= 80.0).count();
    assert!(
        first > 20,
        "glyphs of the first column end with it: {first}"
    );
    let t = tree.tree_view(id).unwrap();
    assert_eq!(t.column_width(0), 80.0);
}

#[test]
fn only_visible_rows_of_ten_thousand_are_drawn() {
    let (mut tree, id, _) = show(|t| {
        let root = Some(t.add_item(None, ["root"]));
        for g in 0..100 {
            let group = Some(t.add_item(root, [format!("group {g}")]));
            for i in 0..99 {
                t.add_item(group, [format!("item {g}.{i}")]);
            }
        }
    });
    assert_eq!(tree.tree_view(id).unwrap().item_count(), 9901 + 100);
    let items = tree.draw_list().items.len();
    assert!(items < 200, "only what shows is drawn: {items}");
    tree.input.set_mouse_position(vec2(50.0, 50.0));
    for _ in 0..100 {
        tree.input.scroll_wheel(vec2(0.0, -1.0));
        frame(&mut tree);
        assert!(tree.draw_list().items.len() < 200);
    }
    assert_eq!(tree.tree_view(id).unwrap().scroll_offset().y, 2500.0);
    let t = tree.tree_view_mut(id).unwrap();
    let last = find(t, "item 99.98");
    t.scroll_to_item(last, false);
    assert_eq!(t.scroll_offset().y, 10001.0 * ROW - 200.0);
}

#[test]
fn drawn_pieces() {
    let (mut tree, id, _) = show(|t| {
        t.draw_guides = false;
        let root = Some(t.add_item(None, ["r"]));
        let a = t.add_item(root, ["a"]);
        t.set_custom_bg_color(a, 0, Some(Color::hex(0x112233)));
        t.set_custom_color(a, 0, Some(Color::hex(0xff0000)));
    });
    let has = |tree: &mut SceneTree, c: u32| {
        tree.draw_list()
            .items
            .iter()
            .filter(|i| i.color == Color::hex(c))
            .count()
    };
    assert_eq!(has(&mut tree, 0x112233), 1);
    assert_eq!(has(&mut tree, 0xff0000), 1, "one glyph");
    let before = tree.draw_list().items.len();
    // The lines to the child: down and across.
    tree.tree_view_mut(id).unwrap().draw_relationship_lines = true;
    assert_eq!(tree.draw_list().items.len(), before + 2);
    // Folded: no child, no lines, the arrow stays.
    let root = at(&tree, id, "r");
    tree.tree_view_mut(id).unwrap().set_collapsed(root, true);
    assert_eq!(has(&mut tree, 0x112233), 0);
}

/// Logs which cell `edited()` names while each `item_edited` is handled.
struct Edits(Log);

impl Script for Edits {
    fn on_signal(&mut self, ctx: &mut Ctx, _: &str, _: &[Variant]) {
        let id = ctx.tree.get_node_from(ctx.id, "Tree").unwrap();
        let t = ctx.tree.tree_view(id).unwrap();
        let (item, column) = (t.edited().unwrap(), t.edited_column().unwrap());
        let line = format!("{column}: {}", t.text(item, column));
        self.0.borrow_mut().push(line);
    }
}

#[test]
fn each_item_edited_names_its_own_cell() {
    let (mut tree, id, _) = show(|t| {
        t.set_columns(2);
        let root = Some(t.add_item(None, ["root"]));
        let a = t.add_item(root, ["a"]);
        let b = t.add_item(root, ["b", "check"]);
        let c = t.add_item(root, ["c"]);
        t.set_editable(a, 0, true);
        t.set_editable(b, 1, true);
        t.set_cell_mode(b, 1, TreeCellMode::Check);
        t.set_editable(c, 0, true);
    });
    let log: Log = Rc::default();
    let ui = tree.node(id).unwrap().parent().unwrap();
    tree.set_script(ui, Edits(log.clone()));
    for s in SIGNALS {
        tree.disconnect(id, s, ui, s);
    }
    tree.connect(id, "item_edited", ui, "item_edited");

    // The click that ends the edit of a text toggles a check box too.
    click(&mut tree, row(1));
    click(&mut tree, row(1));
    type_text(&mut tree, "AAA");
    click(&mut tree, vec2(200.0, row(2).y));
    assert_eq!(take(&log), ["0: AAA", "1: check"]);
    let t = tree.tree_view(id).unwrap();
    assert!(t.is_checked(find(t, "b"), 1));
    assert_eq!(
        (t.edited(), t.edited_column()),
        (Some(find(t, "b")), Some(1))
    );

    // The same from code, going from one text to the next.
    let [a, c] = ["AAA", "c"].map(|s| at(&tree, id, s));
    tree.set_tree_selected(id, a, 0);
    assert!(tree.edit_tree_selected(id, false));
    type_text(&mut tree, "A2");
    tree.set_tree_selected(id, c, 0);
    assert!(tree.edit_tree_selected(id, false));
    frame(&mut tree);
    assert_eq!(take(&log), ["0: A2"]);
    let t = tree.tree_view(id).unwrap();
    assert_eq!((t.edited(), t.editor().is_some()), (Some(c), true));
}

#[test]
fn hiding_the_edited_row_keeps_the_text() {
    for way in 0..3 {
        let (mut tree, id, log) = editing();
        let t = tree.tree_view(id).unwrap();
        let (item, column) = (t.edited().unwrap(), t.edited_column().unwrap());
        type_text(&mut tree, "typed");
        take(&log);
        let t = tree.tree_view_mut(id).unwrap();
        let parent = t.parent(item).unwrap();
        match way {
            0 => t.set_collapsed(parent, true),
            1 => t.set_item_visible(item, false),
            _ => t.set_item_visible(parent, false),
        }
        frame(&mut tree);
        let t = tree.tree_view(id).unwrap();
        assert_eq!(t.text(item, column), "typed");
        assert!(t.editor().is_none() && !tree.is_editing_text());
        assert_eq!(take(&log), ["item_edited()"]);
    }
}

#[test]
fn texts_do_not_show_through_the_editor() {
    // Without titles, the narrow columns are as wide as their one digit.
    for column in [1, 3] {
        let (mut tree, id, _) = show(|t| {
            t.set_columns(4);
            let item = t.add_item(None, ["first", "7", "some notes here", "8"]);
            t.set_column_expand(1, false);
            t.set_column_expand(3, false);
            for c in 0..4 {
                t.set_custom_color(item, c, Some(Color::hex(0xff0000)));
            }
            t.set_editable(item, column, true);
        });
        let item = tree.tree_view(id).unwrap().root().unwrap();
        let red = |tree: &mut SceneTree| -> Vec<[f32; 4]> {
            let list = tree.draw_list();
            let red = list
                .items
                .iter()
                .filter(|i| i.color == Color::hex(0xff0000));
            red.filter_map(|i| i.clip).collect()
        };
        assert!(red(&mut tree).len() > 10);
        tree.set_tree_selected(id, item, column);
        assert!(tree.edit_tree_selected(id, false));
        frame(&mut tree);
        let t = tree.tree_view(id).unwrap();
        let cell = t.item_area_rect(item, Some(column)).unwrap();
        assert!(cell.size.x < 40.0);
        let editor = t.editor().unwrap().size;
        assert_eq!(editor, vec2(48.0, ROW));
        // In the last column it grows to the left, to stay in view.
        let clips = red(&mut tree);
        assert!(!clips.is_empty());
        let (from, to) = if column == 3 {
            (300.0 - 48.0, 300.0)
        } else {
            (cell.position.x + 1.0, cell.position.x + 40.0)
        };
        assert!(
            clips.iter().all(|c| c[2] <= from || c[0] >= to),
            "{from}..{to}: {clips:?}"
        );
    }
}

#[test]
fn looks_change_without_a_new_layout_and_big_ratios_fit() {
    let (mut tree, id, _) = show(|t| {
        inventory(t);
        t.set_column_expand_ratio(0, u32::MAX);
        t.set_column_expand_ratio(1, u32::MAX);
    });
    let t = tree.tree_view(id).unwrap();
    assert_eq!(t.column_width(0) + t.column_width(1), 292.0, "less the bar");
    // A text that grows still widens its column, and one below a fold is
    // measured once it shows.
    let sword = at(&tree, id, "Sword");
    let weapons = at(&tree, id, "Weapons");
    let t = tree.tree_view_mut(id).unwrap();
    t.set_collapsed(weapons, true);
    t.set_text(sword, 1, "a text much wider than the whole of the tree is");
    frame(&mut tree);
    assert_eq!(tree.tree_view(id).unwrap().shows_bars(), (false, false));
    tree.tree_view_mut(id)
        .unwrap()
        .set_collapsed(weapons, false);
    frame(&mut tree);
    assert!(tree.tree_view(id).unwrap().shows_bars().0);
}

#[test]
fn a_hidden_tree_forgets_the_mouse() {
    let (mut tree, id, log) = show(|t| {
        inventory(t);
        t.column_titles_visible = true;
    });
    let title = vec2(20.0, 10.0);
    tree.input.set_mouse_position(title);
    tree.input.press(MouseButton::Left);
    frame(&mut tree);
    tree.node_mut(id).unwrap().visible = false;
    frame(&mut tree);
    tree.input.release(MouseButton::Left);
    frame(&mut tree);
    tree.node_mut(id).unwrap().visible = true;
    frame(&mut tree);
    // Pressed outside, released over the title: not a click.
    tree.input.set_mouse_position(vec2(500.0, 400.0));
    tree.input.press(MouseButton::Left);
    frame(&mut tree);
    tree.input.set_mouse_position(title);
    tree.input.release(MouseButton::Left);
    frame(&mut tree);
    assert_eq!(take(&log), Vec::<String>::new());
    click(&mut tree, title);
    assert_eq!(take(&log), ["column_title_clicked(0, 1)"]);
}

#[test]
fn fewer_columns_keep_cursor_and_selection_together() {
    let mut t = Tree::new(vec2(300.0, 200.0));
    t.set_columns(2);
    let root = t.create_item(None, None);
    t.set_selected(root, 1);
    t.set_columns(1);
    assert_eq!((t.selected(), t.selected_column()), (Some(root), Some(0)));
    assert!(t.is_selected(root, 0));
    // A cell that can't be selected leaves nothing current.
    t.set_columns(2);
    t.set_selected(root, 1);
    t.set_selectable(root, 0, false);
    t.set_columns(1);
    assert_eq!((t.selected(), t.selected_items()), (None, vec![]));
}

#[test]
fn shift_click_without_a_shown_cursor_selects_the_cell() {
    let (mut tree, id, log) = show(|t| {
        inventory(t);
        t.select_mode = TreeSelectMode::Multi;
    });
    click(&mut tree, row(1));
    let weapons = at(&tree, id, "Weapons");
    tree.tree_view_mut(id)
        .unwrap()
        .set_item_visible(weapons, false);
    wait(&mut tree);
    take(&log);
    tree.input.press(Key::LeftShift);
    click(&mut tree, row(1));
    let t = tree.tree_view(id).unwrap();
    assert_eq!(texts(t, &t.selected_items()), ["Armor"]);
    assert_eq!(current(&tree, id), ("Armor".into(), 0));
    assert_eq!(
        take(&log)[..3],
        [
            "multi_selected(Weapons, 0, false)",
            "cell_selected()",
            "multi_selected(Armor, 0, true)"
        ]
    );
}

#[test]
fn rows_grow_with_the_lines_of_their_texts() {
    let (mut tree, id, log) = show(|t| {
        let root = Some(t.add_item(None, ["one"]));
        let two = t.add_item(root, ["two\nlines"]);
        t.set_editable(two, 0, true);
        t.add_item(root, ["one more"]);
    });
    let heights: Vec<f32> = {
        let t = tree.tree_view(id).unwrap();
        let rows = ["one", "two\nlines", "one more"].map(|s| find(t, s));
        rows.map(|i| t.item_area_rect(i, None).unwrap().size.y)
            .to_vec()
    };
    assert_eq!((heights[0], heights[2]), (ROW, ROW));
    assert!(heights[1] > ROW + 15.0, "{heights:?}");

    // Edited on one line; the break stays if nothing was typed.
    let two = at(&tree, id, "two\nlines");
    tree.set_tree_selected(id, two, 0);
    assert!(tree.edit_tree_selected(id, false));
    assert_eq!(
        tree.tree_view(id).unwrap().editor().unwrap().text(),
        "two lines"
    );
    take(&log);
    send(&mut tree, TextEvent::Enter);
    assert_eq!(tree.tree_view(id).unwrap().text(two, 0), "two\nlines");
    assert!(tree.edit_tree_selected(id, false));
    type_text(&mut tree, "x");
    send(&mut tree, TextEvent::Enter);
    assert_eq!(tree.tree_view(id).unwrap().text(two, 0), "x");
}

#[test]
fn themes_leave_the_items_alone() {
    let mut theme = Theme::new();
    theme.set_color("font_color", "Tree", Color::hex(0xaabbcc));
    let (mut tree, id, _) = show(inventory);
    let theme = tree.themes.add(theme);
    tree.set_default_theme(Some(theme));
    frame(&mut tree);
    // Themes are applied again after a change: items, selection, scrolling and
    // an open editor are not theirs to touch.
    let sword = at(&tree, id, "Sword");
    let t = tree.tree_view_mut(id).unwrap();
    t.set_editable(sword, 1, true);
    t.set_text(sword, 0, "Blade");
    tree.set_tree_selected(id, sword, 1);
    assert!(tree.edit_tree_selected(id, false));
    type_text(&mut tree, "99");
    let root = tree.root();
    tree.add_child(root, Node::new("N", NodeKind::Node2D));
    frame(&mut tree);
    let t = tree.tree_view(id).unwrap();
    assert_eq!((t.text(sword, 0), t.item_count()), ("Blade", 7));
    assert_eq!(t.editor().unwrap().text(), "99");
    assert_eq!(t.text_color, Color::hex(0xaabbcc));
}

// ----------------------------------------------------------------------
// Themes and scene files
// ----------------------------------------------------------------------

#[test]
fn themes_style_trees() {
    let mut theme = Theme::new();
    theme.set_color("font_color", "Tree", Color::hex(0xaabbcc));
    theme.set_color("font_selected_color", "Tree", Color::hex(0x010203));
    theme.set_color("guide_color", "Tree", Color::hex(0x445566));
    theme.set_font_size("font_size", "Tree", 30.0);
    theme.set_constant("v_separation", "Tree", 10.0);
    theme.set_constant("item_margin", "Tree", 40.0);
    theme.set_constant("draw_guides", "Tree", 0.0);
    theme.set_constant("draw_relationship_lines", "Tree", 1.0);
    theme.set_stylebox("selected", "Tree", StyleBox::flat(Color::hex(0x998877)));
    theme.set_stylebox(
        "panel",
        "Tree",
        StyleBox::flat(Color::hex(0x101010)).with_content_margins(8.0, 8.0, 8.0, 8.0),
    );
    let (mut tree, id, _) = show(inventory);
    let theme = tree.themes.add(theme);
    tree.set_default_theme(Some(theme));
    frame(&mut tree);
    let t = tree.tree_view(id).unwrap();
    assert_eq!(t.text_color, Color::hex(0xaabbcc));
    assert_eq!(t.hovered_text_color, Color::hex(0xaabbcc));
    assert_eq!(t.selected_text_color, Color::hex(0x010203));
    assert_eq!(t.guide_color, Color::hex(0x445566));
    assert_eq!(t.selected_style.bg_color, Color::hex(0x998877));
    assert_eq!(t.color, Color::hex(0x101010));
    assert_eq!((t.draw_guides, t.draw_relationship_lines), (false, true));
    let r = t.item_area_rect(t.root().unwrap(), None).unwrap();
    assert_eq!((r.position, r.size.y), (vec2(8.0, 8.0), 52.0));
    // Items stay, and the look comes back without the theme.
    tree.set_default_theme(None);
    frame(&mut tree);
    let t = tree.tree_view(id).unwrap();
    let def = Tree::new(t.size);
    assert_eq!((t.text_color, t.font_size), (def.text_color, def.font_size));
    assert_eq!((t.item_margin, t.draw_guides), (16.0, true));
    assert_eq!(rows(t).len(), 7);
}

#[cfg(feature = "scene")]
mod files {
    use super::*;
    use rge_core::PackedScene;

    fn load(text: &str) -> Result<(SceneTree, NodeId), String> {
        let scene = PackedScene::parse(text, ".").map_err(|e| e.to_string())?;
        let mut tree = SceneTree::new();
        let node = scene.instantiate(&mut tree).map_err(|e| e.to_string())?;
        let root = tree.root();
        let id = tree.add_child(root, node);
        Ok((tree, id))
    }

    fn save(tree: &SceneTree, id: NodeId) -> String {
        PackedScene::pack(tree, id, ".").unwrap().to_ron().unwrap()
    }

    #[test]
    fn trees_round_trip() {
        let (tree, id) = load(
            r##"(
            name: "Inventory", type: "Tree", size: (300, 200), select_mode: Row,
            hide_root: true, column_titles_visible: true, draw_relationship_lines: true,
            tree_columns: [
                (title: "Name", title_alignment: "left", expand_ratio: 2),
                (title: "Count", expand: false, custom_minimum_width: 60, clip_content: true),
            ],
            tree_items: [
                (text: ["Weapons"], children: [
                    (text: ["Sword", "12"], selected: [0], cells: {
                        0: (color: "#ff0000", align: "right", metadata: "sword.ron"),
                        1: (editable: true, bg_color: "#202020"),
                    }),
                    (text: ["Bow", "8"], collapsed: true, children: [(text: ["Arrow"])]),
                ]),
                (text: ["Lamp"], custom_minimum_height: 40, disable_folding: true, cells: {
                    0: (mode: Check, checked: true, editable: true),
                    1: (mode: Check, indeterminate: true, selectable: false),
                }),
                (text: ["Secret"], visible: false),
            ],
        )"##,
        )
        .unwrap();
        let t = tree.tree_view(id).unwrap();
        assert_eq!(rows(t), ["Weapons", "Sword", "Bow", "Lamp"]);
        assert_eq!((t.columns(), t.column_title(1)), (2, "Count"));
        assert_eq!(t.column_title_alignment(0), HAlign::Left);
        assert_eq!(t.column_expand_ratio(0), 2);
        assert!(!t.is_column_expanding(1) && t.is_column_clipping_content(1));
        let [sword, lamp] = ["Sword", "Lamp"].map(|s| find(t, s));
        assert_eq!(t.select_mode, TreeSelectMode::Row);
        assert_eq!((t.selected(), t.is_selected(sword, 1)), (Some(sword), true));
        assert_eq!(t.custom_color(sword, 0), Some(Color::hex(0xff0000)));
        assert_eq!(*t.metadata(sword, 0), Variant::from("sword.ron"));
        assert!(t.is_editable(sword, 1));
        assert_eq!(t.cell_mode(lamp, 0), TreeCellMode::Check);
        assert!(t.is_checked(lamp, 0) && t.is_indeterminate(lamp, 1));
        assert!(!t.is_selectable(lamp, 1) && t.is_folding_disabled(lamp));

        let saved = save(&tree, id);
        assert!(saved.contains("\"Sword\""), "{saved}");
        let (again, id2) = load(&saved).unwrap();
        assert!(again.tree_view(id2).unwrap() == t, "{saved}");
        assert_eq!(save(&again, id2), saved);
    }

    #[test]
    fn a_shown_root_multi_selection_and_defaults() {
        let (mut tree, id) = load(
            r#"(name: "T", type: "Tree", select_mode: Multi, tree_items: [
                (text: ["root"], collapsed: true, children: [
                    (text: ["a"], selected: [0]), (text: ["b"], selected: [0])])])"#,
        )
        .unwrap();
        let t = tree.tree_view(id).unwrap();
        assert!(!t.hide_root);
        assert_eq!(rows(t), ["root"]);
        assert_eq!(texts(t, &t.selected_items()), ["a", "b"]);
        let (again, id2) = load(&save(&tree, id)).unwrap();
        let t = again.tree_view(id2).unwrap();
        assert_eq!(texts(t, &t.selected_items()), ["a", "b"]);
        assert!(t.is_collapsed(t.root().unwrap()));

        // Several top-level items imply a hidden root; its text is kept too.
        let t = tree.tree_view_mut(id).unwrap();
        t.hide_root = true;
        let (again, id2) = load(&save(&tree, id)).unwrap();
        let t = again.tree_view(id2).unwrap();
        assert_eq!(t.text(t.root().unwrap(), 0), "root");
        let (tree, id) =
            load(r#"(name: "T", type: "Tree", tree_items: [(text: ["a"]), (text: ["b"])])"#)
                .unwrap();
        assert!(tree.tree_view(id).unwrap().hide_root);
        // An empty tree stays empty.
        let (tree, id) = load(r#"(name: "T", type: "Tree")"#).unwrap();
        assert!(tree.tree_view(id).unwrap().root().is_none());
        assert!(!save(&tree, id).contains("tree_"));
    }

    #[test]
    fn mistakes_are_errors() {
        for (text, needle) in [
            (r#"tree_items: [(txt: ["a"])]"#, "txt"),
            (r#"tree_items: [(text: ["a", "b"])]"#, "columns"),
            (r#"tree_items: [(cells: {1: (checked: true)})]"#, "columns"),
            (r#"tree_items: [(cells: {0: (nope: 1)})]"#, "nope"),
            (r#"tree_columns: [(name: "x")]"#, "name"),
            (r#"select_mode: Toggle"#, "Toggle"),
            (
                r#"hide_root: false, tree_items: [(text: ["a"]), (text: ["b"])]"#,
                "hide_root",
            ),
            (r#"tree_items: [(cells: {0: (color: "red?")})]"#, "color"),
            (
                r#"tree_items: [(text: ["a"])], tree_root_item: (text: ["lost"])"#,
                "hide_root",
            ),
            (
                r#"hide_root: true, tree_root_item: (children: [(text: ["lost"])])"#,
                "children",
            ),
            (r#"tree_style: {"no_such_item": 1}"#, "no_such_item"),
            (r##"tree_style: {"item_margin": "#ffffff"}"##, "item_margin"),
        ] {
            let e = load(&format!(r#"(name: "T", type: "Tree", {text})"#))
                .err()
                .unwrap_or_else(|| panic!("no error for {text}"));
            assert!(e.contains(needle), "{e}");
        }
        assert!(load(r#"(name: "L", type: "ItemList", select_mode: Row)"#).is_err());
    }

    #[test]
    fn whatever_saves_loads() {
        // The stack of a main thread: debug builds need more than a test has.
        let big = std::thread::Builder::new().stack_size(8 << 20);
        big.spawn(save_deep_trees).unwrap().join().unwrap();
    }

    fn save_deep_trees() {
        let deep = |n: usize| {
            let mut t = Tree::new(vec2(300.0, 200.0));
            let mut at = None;
            for i in 0..n {
                at = Some(t.add_item(at, [format!("level {i}")]));
                t.set_metadata(at.unwrap(), 0, vec2(1.0, 2.0));
            }
            let mut tree = SceneTree::new();
            let root = tree.root();
            let node = Node::new("Root", NodeKind::Node2D)
                .with_child(Node::tree("Tree", t.size).with_tree(|new| *new = t));
            let id = tree.add_child(root, node);
            PackedScene::pack(&tree, id, ".").unwrap().to_ron()
        };
        let mut refused = false;
        for n in [10, 15, 19, 20, 21, 25, 28, 30, 32, 40, 100, 200] {
            match deep(n) {
                Ok(text) => {
                    assert!(!refused, "{n} levels");
                    PackedScene::parse(&text, ".").unwrap_or_else(|e| panic!("{n} levels: {e}"));
                }
                Err(e) => {
                    let e = e.to_string();
                    assert!(n > 25 && (n > 100 || e.contains("nested")), "{n}: {e}");
                    refused = true;
                }
            }
        }
        assert!(refused);
    }

    #[test]
    fn looks_set_in_code_are_saved() {
        let mut tree = SceneTree::new();
        let node = Node::tree("Tree", vec2(300.0, 200.0)).with_tree(|t| {
            inventory(t);
            (t.item_margin, t.h_separation, t.v_separation) = (40.0, 9.0, 20.0);
            t.title_font_size = 30.0;
            t.title_color = Color::BLACK;
            t.text_color = Color::hex(0x111111);
            t.selected_text_color = Color::hex(0x222222);
            t.guide_color = Color::hex(0x333333);
            t.relationship_line_color = Color::hex(0x444444);
            t.stylebox = StyleBox::default().with_content_margins(1.0, 2.0, 3.0, 4.0);
            t.stylebox = t.stylebox.with_bg_color(t.color);
            t.selected_style = StyleBox::flat(Color::hex(0x555555)).with_corner_radius(3.0);
            t.cursor_style = StyleBox::empty();
            t.title_hover_style = StyleBox::flat(Color::hex(0x666666));
        });
        let root = tree.root();
        let id = tree.add_child(root, node);
        let saved = save(&tree, id);
        let (again, id2) = load(&saved).unwrap();
        let (t, t2) = (tree.tree_view(id).unwrap(), again.tree_view(id2).unwrap());
        assert_eq!((t2.color, t2.stylebox), (t.color, t.stylebox));
        assert_eq!(t2.selected_style, t.selected_style);
        assert_eq!((t2.item_margin, t2.title_font_size), (40.0, 30.0));
        assert_eq!(t2.hovered_text_color, Color::WHITE);
        assert_eq!(t2.selected_text_color, Color::hex(0x222222));
        assert_eq!(save(&again, id2), saved);

        // What a theme gives is not the tree's own.
        let mut theme = Theme::new();
        theme.set_constant("item_margin", "Tree", 7.0);
        let theme = tree.themes.add(theme);
        tree.set_default_theme(Some(theme));
        frame(&mut tree);
        assert_eq!(tree.tree_view(id).unwrap().item_margin, 7.0);
        assert_eq!(save(&tree, id), saved);
    }

    #[test]
    fn icons_are_dependencies() {
        let scene = PackedScene::parse(
            r#"(name: "T", type: "Tree", hide_root: true,
                tree_root_item: (cells: {0: (icon: "root.png")}),
                tree_items: [(cells: {0: (icon: "a.png")}, children: [
                    (cells: {0: (icon: "b.png")})])])"#,
            "dir",
        )
        .unwrap();
        let files = ["a.png", "b.png", "root.png"].map(|f| std::path::Path::new("dir").join(f));
        assert_eq!(scene.dependencies(), files);
    }

    #[cfg(feature = "image")]
    #[test]
    fn icons_are_saved_and_sized() {
        let dir = std::env::temp_dir().join("rge_tree_icons");
        std::fs::create_dir_all(&dir).unwrap();
        image::RgbaImage::new(64, 32)
            .save(dir.join("i.png"))
            .unwrap();
        let text = r#"(name: "T", type: "Tree", size: (300, 200), tree_items: [(cells: {0: (
            mode: Icon, icon: "i.png", icon_region: (0, 0, 0.5, 1), icon_max_width: 16)})])"#;
        let mut tree = SceneTree::new();
        let node = PackedScene::parse(text, &dir)
            .unwrap()
            .instantiate(&mut tree)
            .unwrap();
        let root = tree.root();
        let id = tree.add_child(root, node);
        frame(&mut tree);
        let t = tree.tree_view_mut(id).unwrap();
        let item = t.root().unwrap();
        let icon = t.icon(item, 0).unwrap();
        assert_eq!(t.item_area_rect(item, None).unwrap().size.y, ROW);
        // Half of the image is 32 x 32, taller than the text.
        t.set_icon_max_width(item, 0, 0.0);
        frame(&mut tree);
        let t = tree.tree_view(id).unwrap();
        assert_eq!(t.item_area_rect(item, None).unwrap().size.y, 36.0);
        let drawn = tree.draw_list();
        let drawn = drawn.items.iter().find(|i| i.texture == icon).unwrap();
        assert_eq!(drawn.uv, [0.0, 0.0, 0.5, 1.0]);
        assert_eq!(drawn.transform.matrix2.x_axis.x, 32.0);
        let saved = PackedScene::pack(&tree, id, &dir)
            .unwrap()
            .to_ron()
            .unwrap();
        assert!(
            saved.contains("\"i.png\"") && saved.contains("mode: Icon"),
            "{saved}"
        );
    }
}
