//! Dialogue — an NPC conversation in a RichTextLabel: BBCode colors and
//! effects (wave, shake, rainbow, pulse, fade, outlines), a typewriter made by
//! tweening `visible_ratio`, and choices as `[url]` links (`meta_clicked`).
//!
//! Run with: `cargo run --example dialogue`
//! Controls: Space / Enter / click to skip the typing or go on; click a
//! choice (or press 1 / 2) to pick it.

use rge::prelude::*;
use rge::rge_core::TweenId;

const W: f32 = 960.0;
const H: f32 = 540.0;
/// Characters typed per second.
const SPEED: f32 = 40.0;

/// One page of the conversation, and the pages its choices lead to.
struct Page {
    speaker: &'static str,
    text: &'static str,
    /// (meta, page index); empty: any key goes to the next page.
    choices: &'static [(&'static str, usize)],
}

const PAGES: &[Page] = &[
    Page {
        speaker: "Old Smith",
        text: "Well met, traveller! Welcome to [color=#ffd166]Emberfall[/color]. \
               The forge has been [i]cold[/i] since the [shake rate=18 level=6][color=#ff6b6b]dragon[/color][/shake] came.",
        choices: &[],
    },
    Page {
        speaker: "Old Smith",
        text: "They say its scales shine like [rainbow freq=0.6 sat=0.6 val=1]a thousand gems[/rainbow], \
               and its roar makes the hills [wave amp=30 freq=6]tremble[/wave].",
        choices: &[],
    },
    Page {
        speaker: "Old Smith",
        text: "Will you help us?\n\n\
               [url=yes][color=#9cff9c]1. I'll face the dragon.[/color][/url]\n\
               [url=no][color=#c9d6df]2. Not today, old man.[/color][/url]",
        choices: &[("yes", 3), ("no", 4)],
    },
    Page {
        speaker: "Old Smith",
        text: "[outline_size=2][outline_color=#5a1e00][color=#ffb347]Ha! A true hero![/color][/outline_color][/outline_size] \
               Take this blade, [pulse freq=1.5 color=#ffd16680]forged in the last embers[/pulse]. Good luck!",
        choices: &[],
    },
    Page {
        speaker: "Old Smith",
        text: "Then the forge stays cold... [fade start=4 length=14]maybe another day, maybe another hero.[/fade]",
        choices: &[],
    },
];

struct Dialogue {
    page: usize,
    typing: Option<TweenId>,
    /// A link took this frame's click.
    clicked_link: bool,
}

impl Dialogue {
    fn show(&mut self, ctx: &mut Ctx, page: usize) {
        self.page = page;
        let p = &PAGES[page];
        ctx.set_text("Ui/Panel/Box/Speaker", p.speaker);
        let Some(text) = ctx.get_node("Ui/Panel/Box/Text") else {
            return;
        };
        let count = {
            let l = ctx.tree.rich_text_mut(text).expect("rich text");
            l.set_text(p.text);
            l.set_visible_ratio(0.0);
            l.total_character_count()
        };
        // The typewriter: visible_ratio from 0 to 1 at SPEED characters a second.
        if let Some(t) = self.typing.take() {
            ctx.tree.kill_tween(t);
        }
        let id = ctx
            .tree
            .create_tween(text)
            .tween_property(text, "visible_ratio", 1.0f32, count as f32 / SPEED)
            .id();
        self.typing = Some(id);
        ctx.set_text("Ui/Panel/Box/Hint", "");
    }

    fn text_id(ctx: &Ctx) -> Option<NodeId> {
        ctx.get_node("Ui/Panel/Box/Text")
    }

    fn typed(ctx: &Ctx) -> bool {
        Self::text_id(ctx)
            .and_then(|t| ctx.tree.rich_text(t))
            .is_none_or(|l| l.is_fully_visible())
    }

    /// Space / Enter / click: finish typing, else go on.
    fn advance(&mut self, ctx: &mut Ctx) {
        if !Self::typed(ctx) {
            if let Some(t) = self.typing.take() {
                ctx.tree.kill_tween(t);
            }
            if let Some(l) = Self::text_id(ctx).and_then(|t| ctx.tree.rich_text_mut(t)) {
                l.set_visible_characters(-1);
            }
            return;
        }
        if !PAGES[self.page].choices.is_empty() {
            return; // pick a choice
        }
        let next = match self.page {
            0 | 1 => self.page + 1,
            _ => 0, // the end: start over
        };
        self.show(ctx, next);
    }

    fn choose(&mut self, ctx: &mut Ctx, meta: &str) {
        if let Some(&(_, page)) = PAGES[self.page].choices.iter().find(|(m, _)| *m == meta) {
            self.show(ctx, page);
        }
        self.clicked_link = true;
    }
}

impl Script for Dialogue {
    fn ready(&mut self, ctx: &mut Ctx) {
        if let Some(text) = Self::text_id(ctx) {
            ctx.connect(text, "meta_clicked", "choice");
            ctx.connect(text, "meta_hover_started", "hover");
            ctx.connect(text, "meta_hover_ended", "unhover");
        }
        self.show(ctx, 0);
    }

    fn process(&mut self, ctx: &mut Ctx, _delta: f32) {
        let input = ctx.input();
        let click = input.is_mouse_button_just_pressed(MouseButton::Left)
            && !std::mem::take(&mut self.clicked_link);
        let input = ctx.input();
        let go = input.is_action_just_pressed("ui_accept") || click;
        let pick = if input.is_key_just_pressed(Key::Num1) {
            Some(0)
        } else if input.is_key_just_pressed(Key::Num2) {
            Some(1)
        } else {
            None
        };
        if input.is_action_just_pressed("ui_cancel") {
            ctx.tree.quit();
        }
        if let Some(i) = pick
            && Self::typed(ctx)
            && let Some(&(meta, _)) = PAGES[self.page].choices.get(i)
        {
            self.choose(ctx, meta);
        } else if go {
            self.advance(ctx);
        }
        let hint = if !Self::typed(ctx) {
            ""
        } else if PAGES[self.page].choices.is_empty() {
            "Space to continue"
        } else {
            "Click a choice or press 1 / 2"
        };
        ctx.set_text("Ui/Panel/Box/Hint", hint);
    }

    fn on_signal(&mut self, ctx: &mut Ctx, method: &str, args: &[Variant]) {
        let meta = args
            .first()
            .and_then(Variant::as_str)
            .unwrap_or("")
            .to_owned();
        match method {
            // A click on a link is not also an "advance" click: links consume it.
            "choice" if Self::typed(ctx) => self.choose(ctx, &meta),
            "hover" => ctx.set_text("Ui/Status", format!("[{meta}]")),
            "unhover" => ctx.set_text("Ui/Status", ""),
            _ => {}
        }
    }
}

fn main() {
    let config = AppConfig::new("RGE Dialogue")
        .with_size(W as u32, H as u32)
        .with_stretch(ContentScale::canvas_items(W, H));
    let result = rge::run(config, |tree| {
        tree.clear_color = Color::hex(0x1b2238);
        let root = tree.root();
        // A simple scene behind the dialogue: the forge and the smith.
        tree.add_child(
            root,
            Node::rect("Ground", vec2(W, 140.0), Color::hex(0x2d3047))
                .with_position(vec2(0.0, 300.0)),
        );
        tree.add_child(
            root,
            Node::rect("Forge", vec2(160.0, 120.0), Color::hex(0x4a4e69))
                .with_position(vec2(620.0, 180.0)),
        );
        tree.add_child(
            root,
            Node::circle("Embers", 26.0, Color::hex(0xff7b00)).with_position(vec2(700.0, 250.0)),
        );
        tree.add_child(
            root,
            Node::circle("Smith", 46.0, Color::hex(0xc08457)).with_position(vec2(300.0, 250.0)),
        );
        tree.add_child(
            root,
            Node::circle("Beard", 30.0, Color::hex(0xe5e5e5)).with_position(vec2(300.0, 282.0)),
        );
        let text = Node::rich_text("Text", "", vec2(820.0, 120.0)).with_rich_text(|l| {
            l.font_size = 22.0;
            l.line_separation = 4.0;
        });
        tree.add_child(
            root,
            Node::node("Dialogue")
                .with_script(Dialogue {
                    page: 0,
                    typing: None,
                    clicked_link: false,
                })
                .with_child(
                    Node::canvas_layer("Ui", 1).with_children([
                        Node::panel("Panel")
                            .with_anchor(vec2(0.5, 1.0))
                            .with_pivot(vec2(0.5, 1.0))
                            .with_position(vec2(0.0, -16.0))
                            .with_child(
                                Node::vbox("Box").with_separation(8.0).with_children([
                                    Node::label("Speaker", "", 20.0, Color::hex(0xffd166)),
                                    text,
                                    Node::label("Hint", "", 16.0, Color::hex(0x9aa5b1))
                                        .with_align(HAlign::Right),
                                ]),
                            ),
                        Node::label("Status", "", 16.0, Color::hex(0x9cff9c))
                            .with_position(vec2(16.0, 12.0)),
                    ]),
                ),
        );
    });
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}
