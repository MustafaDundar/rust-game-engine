//! `RichTextLabel`: text with BBCode markup, like Godot's.
//!
//! Supported tags (with Godot's names, parameters and defaults):
//! `[b]`, `[i]`, `[u]`, `[s]`, `[color=red]` / `[color=#ff8800]`,
//! `[bgcolor=...]`, `[font_size=24]`, `[outline_size=2]`, `[outline_color=...]`,
//! `[left]`, `[center]`, `[right]`, `[url]` / `[url=meta]`, `[br]`, `[lb]` / `[rb]`
//! (literal brackets), and the animated effects `[wave amp=20 freq=5]`,
//! `[shake rate=20 level=5]`, `[tornado radius=10 freq=1]`,
//! `[rainbow freq=1 sat=0.8 val=0.8 speed=1]`, `[pulse freq=1 color=#ffffff40 ease=-2]`
//! and `[fade start=0 length=10]`.
//!
//! `visible_characters` / `visible_ratio` reveal the text a character at a
//! time (tween them for a typewriter effect). `[url]` text emits
//! `meta_clicked(meta)`, `meta_hover_started(meta)` and `meta_hover_ended(meta)`.

use glam::Vec2;

use crate::lists::Tag;
use crate::{Color, HAlign};

/// A text effect from a BBCode tag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TextFx {
    Wave {
        amp: f32,
        freq: f32,
    },
    Shake {
        rate: f32,
        level: f32,
    },
    Tornado {
        radius: f32,
        freq: f32,
    },
    Rainbow {
        freq: f32,
        sat: f32,
        val: f32,
        speed: f32,
    },
    Pulse {
        freq: f32,
        color: Color,
        ease: f32,
    },
    /// Fades out over `length` characters, starting `start` characters after
    /// the tag (`at` is where the tag is).
    Fade {
        at: usize,
        start: usize,
        length: usize,
    },
}

/// How a run of characters looks.
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    pub color: Option<Color>,
    pub bg_color: Option<Color>,
    pub font_size: Option<f32>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub outline_size: f32,
    pub outline_color: Color,
    pub align: Option<HAlign>,
    pub url: Option<String>,
    pub effects: Vec<TextFx>,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            color: None,
            bg_color: None,
            font_size: None,
            bold: false,
            italic: false,
            underline: false,
            strikethrough: false,
            outline_size: 0.0,
            outline_color: Color::BLACK,
            align: None,
            url: None,
            effects: Vec::new(),
        }
    }
}

/// Parsed text: the plain characters and the style of each.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RichText {
    pub chars: Vec<char>,
    /// Index into `styles` for each character.
    pub style_of: Vec<u16>,
    pub styles: Vec<TextStyle>,
}

impl RichText {
    /// The text without tags (Godot's `get_parsed_text`).
    pub fn plain(&self) -> String {
        self.chars.iter().collect()
    }

    /// Characters that can be revealed (line breaks don't count).
    pub fn visible_count(&self) -> usize {
        self.chars.iter().filter(|&&c| c != '\n').count()
    }

    /// Parses BBCode. Unknown tags are kept as text, as in Godot.
    pub fn parse(source: &str) -> Self {
        let mut out = Self {
            styles: vec![TextStyle::default()],
            ..Self::default()
        };
        // Open tags: (name, style before it).
        let mut stack: Vec<(String, TextStyle)> = Vec::new();
        let mut style = TextStyle::default();
        let mut style_index = 0u16;
        let push_char = |out: &mut Self, style: &TextStyle, index: &mut u16, c: char| {
            if out.styles[*index as usize] != *style {
                match out.styles.iter().position(|s| s == style) {
                    Some(i) => *index = i as u16,
                    None => {
                        out.styles.push(style.clone());
                        *index = (out.styles.len() - 1) as u16;
                    }
                }
            }
            out.chars.push(c);
            out.style_of.push(*index);
        };
        let mut rest = source;
        while let Some(open) = rest.find('[') {
            for c in rest[..open].chars() {
                push_char(&mut out, &style, &mut style_index, c);
            }
            let after = &rest[open + 1..];
            let Some(close) = after.find(']') else {
                for c in rest[open..].chars() {
                    push_char(&mut out, &style, &mut style_index, c);
                }
                rest = "";
                break;
            };
            let tag = &after[..close];
            let consumed = &rest[open..open + close + 2];
            rest = &after[close + 1..];
            if let Some(name) = tag.strip_prefix('/') {
                // Closing tag: back to the style before the matching opening one.
                if let Some(pos) = stack.iter().rposition(|(n, _)| n == name.trim()) {
                    style = stack[pos].1.clone();
                    stack.truncate(pos);
                } else {
                    for c in consumed.chars() {
                        push_char(&mut out, &style, &mut style_index, c);
                    }
                }
                continue;
            }
            let (name, args) = split_tag(tag);
            let before = style.clone();
            let at = out.chars.len();
            let known = match name {
                "b" => {
                    style.bold = true;
                    true
                }
                "i" => {
                    style.italic = true;
                    true
                }
                "u" => {
                    style.underline = true;
                    true
                }
                "s" => {
                    style.strikethrough = true;
                    true
                }
                "color" => parse_color(&args.value)
                    .map(|c| style.color = Some(c))
                    .is_some(),
                "bgcolor" => parse_color(&args.value)
                    .map(|c| style.bg_color = Some(c))
                    .is_some(),
                "font_size" => args
                    .value
                    .parse::<f32>()
                    .ok()
                    .map(|v| style.font_size = Some(v.max(1.0)))
                    .is_some(),
                "outline_size" => args
                    .value
                    .parse::<f32>()
                    .ok()
                    .map(|v| style.outline_size = v.max(0.0))
                    .is_some(),
                "outline_color" => parse_color(&args.value)
                    .map(|c| style.outline_color = c)
                    .is_some(),
                "left" | "center" | "right" => {
                    style.align = Some(match name {
                        "left" => HAlign::Left,
                        "center" => HAlign::Center,
                        _ => HAlign::Right,
                    });
                    true
                }
                "url" => {
                    // `[url]text[/url]` uses the text itself as the meta.
                    style.url = Some(if args.value.is_empty() {
                        let end = rest.find("[/url]").unwrap_or(rest.len());
                        rest[..end].to_owned()
                    } else {
                        args.value.clone()
                    });
                    true
                }
                "wave" => {
                    style.effects.push(TextFx::Wave {
                        amp: args.float("amp", 20.0),
                        freq: args.float("freq", 5.0),
                    });
                    true
                }
                "shake" => {
                    style.effects.push(TextFx::Shake {
                        rate: args.float("rate", 20.0),
                        level: args.float("level", 5.0),
                    });
                    true
                }
                "tornado" => {
                    style.effects.push(TextFx::Tornado {
                        radius: args.float("radius", 10.0),
                        freq: args.float("freq", 1.0),
                    });
                    true
                }
                "rainbow" => {
                    style.effects.push(TextFx::Rainbow {
                        freq: args.float("freq", 1.0),
                        sat: args.float("sat", 0.8),
                        val: args.float("val", 0.8),
                        speed: args.float("speed", 1.0),
                    });
                    true
                }
                "pulse" => {
                    style.effects.push(TextFx::Pulse {
                        freq: args.float("freq", 1.0),
                        color: args
                            .get("color")
                            .and_then(parse_color)
                            .unwrap_or(Color::rgba(1.0, 1.0, 1.0, 0.25)),
                        ease: args.float("ease", -2.0),
                    });
                    true
                }
                "fade" => {
                    style.effects.push(TextFx::Fade {
                        at,
                        start: args.float("start", 0.0).max(0.0) as usize,
                        length: args.float("length", 10.0).max(1.0) as usize,
                    });
                    true
                }
                // Single tags with no closing pair.
                "br" => {
                    push_char(&mut out, &style, &mut style_index, '\n');
                    continue;
                }
                "lb" => {
                    push_char(&mut out, &style, &mut style_index, '[');
                    continue;
                }
                "rb" => {
                    push_char(&mut out, &style, &mut style_index, ']');
                    continue;
                }
                _ => false,
            };
            if known {
                stack.push((name.to_owned(), before));
            } else {
                style = before;
                for c in consumed.chars() {
                    push_char(&mut out, &style, &mut style_index, c);
                }
            }
        }
        for c in rest.chars() {
            push_char(&mut out, &style, &mut style_index, c);
        }
        out
    }

    /// Text without markup, as one style.
    pub fn plain_text(text: &str) -> Self {
        let chars: Vec<char> = text.chars().collect();
        Self {
            style_of: vec![0; chars.len()],
            chars,
            styles: vec![TextStyle::default()],
        }
    }
}

/// A tag's `=value` and `key=value` options.
struct TagArgs {
    value: String,
    options: Vec<(String, String)>,
}

impl TagArgs {
    fn get(&self, key: &str) -> Option<&str> {
        self.options
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }

    fn float(&self, key: &str, default: f32) -> f32 {
        self.get(key)
            .and_then(|v| v.parse().ok())
            .unwrap_or(default)
    }
}

fn split_tag(tag: &str) -> (&str, TagArgs) {
    let tag = tag.trim();
    let name_end = tag.find(['=', ' ']).unwrap_or(tag.len());
    let name = &tag[..name_end];
    let mut rest = &tag[name_end..];
    let mut value = String::new();
    if let Some(v) = rest.strip_prefix('=') {
        let end = v.find(' ').unwrap_or(v.len());
        value = unquote(&v[..end]).to_owned();
        rest = &v[end..];
    }
    let options = rest
        .split_whitespace()
        .filter_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            Some((k.to_owned(), unquote(v).to_owned()))
        })
        .collect();
    (name, TagArgs { value, options })
}

fn unquote(s: &str) -> &str {
    s.trim_matches('"')
}

/// A color by `#hex` or by one of Godot's common color names.
pub(crate) fn parse_color(s: &str) -> Option<Color> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#') {
        return hex_color(hex);
    }
    Some(match s.to_ascii_lowercase().as_str() {
        "white" => Color::WHITE,
        "black" => Color::BLACK,
        "red" => Color::rgb(1.0, 0.0, 0.0),
        "green" => Color::rgb(0.0, 1.0, 0.0),
        "blue" => Color::rgb(0.0, 0.0, 1.0),
        "yellow" => Color::rgb(1.0, 1.0, 0.0),
        "cyan" | "aqua" => Color::rgb(0.0, 1.0, 1.0),
        "magenta" | "fuchsia" => Color::rgb(1.0, 0.0, 1.0),
        "orange" => Color::rgb(1.0, 0.647, 0.0),
        "purple" => Color::rgb(0.627, 0.125, 0.941),
        "pink" => Color::rgb(1.0, 0.753, 0.796),
        "gray" | "grey" => Color::rgb(0.745, 0.745, 0.745),
        "gold" => Color::rgb(1.0, 0.843, 0.0),
        "lime" => Color::rgb(0.0, 1.0, 0.0),
        "transparent" => Color::TRANSPARENT,
        _ => hex_color(s)?,
    })
}

fn hex_color(hex: &str) -> Option<Color> {
    let v = |i: usize| {
        u8::from_str_radix(hex.get(i..i + 2)?, 16)
            .ok()
            .map(|b| b as f32 / 255.0)
    };
    let short = |i: usize| {
        u8::from_str_radix(hex.get(i..i + 1)?, 16)
            .ok()
            .map(|b| (b * 17) as f32 / 255.0)
    };
    match hex.len() {
        6 => Some(Color::rgba(v(0)?, v(2)?, v(4)?, 1.0)),
        8 => Some(Color::rgba(v(0)?, v(2)?, v(4)?, v(6)?)),
        3 => Some(Color::rgba(short(0)?, short(1)?, short(2)?, 1.0)),
        4 => Some(Color::rgba(short(0)?, short(1)?, short(2)?, short(3)?)),
        _ => None,
    }
}

/// Godot's `ease()` curve.
pub(crate) fn godot_ease(x: f32, c: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    if c > 0.0 {
        if c < 1.0 {
            1.0 - (1.0 - x).powf(1.0 / c)
        } else {
            x.powf(c)
        }
    } else if c < 0.0 {
        if x < 0.5 {
            (x * 2.0).powf(-c) * 0.5
        } else {
            (1.0 - (1.0 - (x - 0.5) * 2.0).powf(-c)) * 0.5 + 0.5
        }
    } else {
        0.0
    }
}

/// Godot's `pingpong()`.
fn pingpong(value: f32, length: f32) -> f32 {
    if length == 0.0 {
        return 0.0;
    }
    (((value - length) / (length * 2.0)).rem_euclid(1.0) * length * 2.0 - length).abs()
}

/// A color from hue (turns), saturation and value.
fn hsv(h: f32, s: f32, v: f32, a: f32) -> Color {
    let h = h.rem_euclid(1.0) * 6.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    Color::rgba(r + m, g + m, b + m, a)
}

/// A stable pseudo-random angle for character `i` in shake cycle `cycle`.
fn shake_angle(i: usize, cycle: u64) -> f32 {
    let mut z =
        (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ cycle.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^= z >> 31;
    (z >> 40) as f32 / (1u64 << 24) as f32 * std::f32::consts::TAU
}

/// Offset and color of character `index` (drawn at `x` in the label) after
/// its effects, `time` seconds in, as Godot's RichTextLabel computes them.
pub(crate) fn apply_effects(
    effects: &[TextFx],
    index: usize,
    x: f32,
    time: f32,
    mut color: Color,
) -> (Vec2, Color) {
    let mut offset = Vec2::ZERO;
    for fx in effects {
        match *fx {
            TextFx::Wave { amp, freq } => {
                offset.y += (freq * time + x / 50.0).sin() * (amp / 10.0);
            }
            TextFx::Tornado { radius, freq } => {
                let a = freq * time + x / 50.0;
                offset += Vec2::new(a.sin(), a.cos()) * radius;
            }
            TextFx::Shake { rate, level } => {
                // Every 1/rate s each character moves toward a new random
                // direction, over the first half of the cycle.
                let rate = rate.max(0.001);
                let cycle = (time * rate).floor();
                let in_cycle = time - cycle / rate;
                let n = (in_cycle / (0.5 / rate)).min(1.0);
                let (prev, cur) = (
                    shake_angle(index, cycle as u64),
                    shake_angle(index, cycle as u64 + 1),
                );
                let dir =
                    Vec2::new(prev.sin(), prev.cos()).lerp(Vec2::new(cur.sin(), cur.cos()), n);
                offset += dir * level / 10.0;
            }
            TextFx::Rainbow {
                freq,
                sat,
                val,
                speed,
            } => {
                let h = freq.max(0.0) * (time * speed + x / 50.0).abs();
                color = hsv(h, sat, val, color.a);
            }
            TextFx::Pulse {
                freq,
                color: c,
                ease,
            } => {
                let freq = freq.max(0.001);
                let t = godot_ease(pingpong(time, 1.0 / freq) * freq, ease);
                color = color.lerp(color * c, t);
            }
            TextFx::Fade { at, start, length } => {
                let from = at + start;
                if index >= from {
                    let v = 1.0 - (index - from) as f32 / length as f32;
                    color.a *= v.max(0.0);
                }
            }
        }
    }
    (offset, color)
}

/// State of a [`crate::NodeKind::RichTextLabel`] (Godot's `RichTextLabel`).
#[derive(Clone, Debug, PartialEq)]
pub struct RichTextLabel {
    /// Width the text wraps at; with `fit_content` the height follows the text.
    pub size: Vec2,
    pub(crate) text: String,
    pub bbcode_enabled: bool,
    /// Grow to the text's height (Godot's `fit_content`); otherwise the text
    /// is clipped to `size`.
    pub fit_content: bool,
    /// Wrap lines at word boundaries (off: only at line breaks).
    pub autowrap: bool,
    pub font: crate::FontId,
    pub font_size: f32,
    pub default_color: Color,
    pub horizontal_alignment: HAlign,
    /// Extra space between lines.
    pub line_separation: f32,
    /// How many characters show (-1: all), Godot's `visible_characters`.
    pub(crate) visible_characters: i32,
    pub(crate) parsed: RichText,
    /// Seconds the effects have run.
    pub(crate) time: f32,
    /// Height of the laid-out text (from the last frame).
    pub(crate) content_height: f32,
    /// Link areas from the last frame: (min, max, meta), in local space.
    pub(crate) links: Vec<(Vec2, Vec2, String)>,
    pub(crate) hovered_meta: Option<String>,
}

impl RichTextLabel {
    pub fn new(text: &str, size: Vec2) -> Self {
        let mut l = Self {
            size,
            text: String::new(),
            bbcode_enabled: true,
            fit_content: false,
            autowrap: true,
            font: crate::FontId::DEFAULT,
            font_size: 16.0,
            default_color: Color::WHITE,
            horizontal_alignment: HAlign::Left,
            line_separation: 0.0,
            visible_characters: -1,
            parsed: RichText::default(),
            time: 0.0,
            content_height: 0.0,
            links: Vec::new(),
            hovered_meta: None,
        };
        l.set_text(text);
        l
    }

    /// The BBCode source.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Replaces the text (Godot's `text` property / `parse_bbcode`).
    pub fn set_text(&mut self, text: &str) {
        self.text = text.to_owned();
        self.reparse();
    }

    /// Adds BBCode at the end (Godot's `append_text`).
    pub fn append_text(&mut self, bbcode: &str) {
        self.text.push_str(bbcode);
        self.reparse();
    }

    pub(crate) fn reparse(&mut self) {
        self.parsed = if self.bbcode_enabled {
            RichText::parse(&self.text)
        } else {
            RichText::plain_text(&self.text)
        };
    }

    /// The text without markup (Godot's `get_parsed_text`).
    pub fn parsed_text(&self) -> String {
        self.parsed.plain()
    }

    /// Godot's `get_total_character_count`.
    pub fn total_character_count(&self) -> usize {
        self.parsed.visible_count()
    }

    pub fn visible_characters(&self) -> i32 {
        self.visible_characters
    }

    /// -1 shows everything.
    pub fn set_visible_characters(&mut self, n: i32) {
        self.visible_characters = n.max(-1);
    }

    /// The shown fraction of the text (Godot's `visible_ratio`).
    pub fn visible_ratio(&self) -> f32 {
        let total = self.total_character_count();
        if self.visible_characters < 0 || total == 0 {
            1.0
        } else {
            (self.visible_characters as f32 / total as f32).min(1.0)
        }
    }

    pub fn set_visible_ratio(&mut self, ratio: f32) {
        self.visible_characters = if ratio >= 1.0 {
            -1
        } else {
            (ratio.max(0.0) * self.total_character_count() as f32) as i32
        };
    }

    /// Whether every character shows.
    pub fn is_fully_visible(&self) -> bool {
        self.visible_characters < 0
            || self.visible_characters as usize >= self.total_character_count()
    }

    /// Height of the laid-out text (Godot's `get_content_height`), from the last frame drawn.
    pub fn content_height(&self) -> f32 {
        self.content_height
    }

    /// Areas of `[url]` text from the last frame drawn: (min, max, meta) in local space.
    pub fn links(&self) -> &[(Vec2, Vec2, String)] {
        &self.links
    }

    /// The size it takes in a layout.
    pub(crate) fn min_size(&self) -> Vec2 {
        if self.fit_content {
            Vec2::new(self.size.x, self.content_height)
        } else {
            self.size
        }
    }
}

/// One laid-out character.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LaidChar {
    /// Index in the parsed text.
    pub index: usize,
    /// Number among the characters that can be revealed.
    pub visible_index: usize,
    pub ch: char,
    /// Pen position: left end of the character on its baseline.
    pub pen: Vec2,
    pub advance: f32,
    pub size: f32,
    pub style: u16,
    /// Top and height of its line.
    pub line_top: f32,
    pub line_height: f32,
}

impl crate::SceneTree {
    /// Lays out a rich text label's characters within its width.
    pub(crate) fn layout_rich_text(&mut self, l: &RichTextLabel) -> (Vec<LaidChar>, f32) {
        let text = &l.parsed;
        let width = if l.autowrap {
            l.size.x.max(1.0)
        } else {
            f32::INFINITY
        };
        // Characters with their advances, then split into lines.
        struct Item {
            index: usize,
            ch: char,
            advance: f32,
            size: f32,
            style: u16,
        }
        let mut items: Vec<Item> = Vec::with_capacity(text.chars.len());
        let mut prev: Option<(char, f32)> = None;
        for (index, (&ch, &style)) in text.chars.iter().zip(&text.style_of).enumerate() {
            let size = text.styles[style as usize].font_size.unwrap_or(l.font_size);
            let mut advance = if ch == '\n' {
                0.0
            } else {
                self.fonts.char_glyph(l.font, ch, size, 1.0).0
            };
            if let Some((p, ps)) = prev
                && ps == size
                && ch != '\n'
            {
                // Kerning goes on the previous character's advance.
                let k = self.fonts.kerning(l.font, p, ch, size);
                if let Some(last) = items.last_mut() {
                    last.advance += k;
                }
            }
            if text.styles[style as usize].bold {
                advance += 1.0;
            }
            items.push(Item {
                index,
                ch,
                advance,
                size,
                style,
            });
            prev = (ch != '\n').then_some((ch, size));
        }
        // Lines: index ranges into `items`.
        let mut lines: Vec<(usize, usize)> = Vec::new();
        let mut start = 0;
        let mut x = 0.0;
        let mut last_space: Option<usize> = None;
        let mut i = 0;
        while i < items.len() {
            let it = &items[i];
            if it.ch == '\n' {
                lines.push((start, i));
                start = i + 1;
                x = 0.0;
                last_space = None;
                i += 1;
                continue;
            }
            if x + it.advance > width && i > start && !it.ch.is_whitespace() {
                // Break after the last space, or here if the word is too long.
                let at = match last_space {
                    Some(s) if s > start => s + 1,
                    _ => i,
                };
                lines.push((start, at));
                start = at;
                x = items[start..=i].iter().map(|it| it.advance).sum();
                last_space = None;
                i += 1;
                continue;
            }
            if it.ch.is_whitespace() {
                last_space = Some(i);
            }
            x += it.advance;
            i += 1;
        }
        lines.push((start, items.len()));

        let mut out = Vec::with_capacity(items.len());
        let mut top = 0.0;
        let mut visible_index = 0;
        for (a, b) in lines {
            let line = &items[a..b];
            let max_size = if line.is_empty() {
                l.font_size
            } else {
                line.iter().map(|it| it.size).fold(0.0, f32::max)
            };
            let max_size = if self.fonts.is_msdf(l.font) {
                max_size
            } else {
                max_size.round()
            };
            let height = self.fonts.line_height(l.font, max_size);
            let ascent = self.fonts.ascent(l.font, max_size);
            // Trailing spaces don't count for alignment.
            let trimmed: f32 = {
                let mut end = line.len();
                while end > 0 && line[end - 1].ch.is_whitespace() {
                    end -= 1;
                }
                line[..end].iter().map(|it| it.advance).sum()
            };
            let align = line
                .first()
                .and_then(|it| text.styles[it.style as usize].align)
                .unwrap_or(l.horizontal_alignment);
            let mut x = match align {
                HAlign::Left => 0.0,
                HAlign::Center => ((l.size.x - trimmed) * 0.5).max(0.0),
                HAlign::Right => (l.size.x - trimmed).max(0.0),
            };
            for it in line {
                out.push(LaidChar {
                    index: it.index,
                    visible_index,
                    ch: it.ch,
                    pen: Vec2::new(x, top + ascent),
                    advance: it.advance,
                    size: it.size,
                    style: it.style,
                    line_top: top,
                    line_height: height,
                });
                x += it.advance;
                visible_index += 1;
            }
            top += height + l.line_separation;
        }
        (out, (top - l.line_separation).max(0.0))
    }
}

impl crate::SceneTree {
    pub fn rich_text(&self, id: crate::NodeId) -> Option<&RichTextLabel> {
        match &self.node(id)?.kind {
            crate::NodeKind::RichTextLabel(l) => Some(l),
            _ => None,
        }
    }

    pub fn rich_text_mut(&mut self, id: crate::NodeId) -> Option<&mut RichTextLabel> {
        match &mut self.node_mut(id)?.kind {
            crate::NodeKind::RichTextLabel(l) => Some(l),
            _ => None,
        }
    }

    /// Effects time, and hovering and clicking `[url]` links.
    pub(crate) fn update_rich_texts(&mut self, delta: f32) {
        let ids: Vec<crate::NodeId> = self
            .nodes_of(Tag::RichTextLabel)
            .iter()
            .copied()
            .filter(|&id| self.rich_text(id).is_some())
            .collect();
        let screen = self.input.mouse_position();
        let world = self.screen_to_world(screen);
        let down = self
            .input
            .is_mouse_button_just_pressed(crate::MouseButton::Left)
            && !self.press_consumed;
        for id in ids {
            let visible = self.is_visible_in_tree(id);
            let mouse = if self.is_in_canvas_layer(id) {
                screen
            } else {
                world
            };
            let local = self.global_transform(id).inverse().transform_point2(mouse);
            let inside_view = self.visible_at(id, mouse);
            let Some(l) = self.rich_text_mut(id) else {
                continue;
            };
            l.time += delta;
            let over = if visible && inside_view {
                l.links
                    .iter()
                    .find(|(a, b, _)| local.cmpge(*a).all() && local.cmplt(*b).all())
                    .map(|(_, _, meta)| meta.clone())
            } else {
                None
            };
            let before = std::mem::replace(&mut l.hovered_meta, over.clone());
            if before != over {
                if let Some(m) = before {
                    self.emit_signal(id, "meta_hover_ended", [crate::Variant::from(m.as_str())]);
                }
                if let Some(m) = &over {
                    self.emit_signal(id, "meta_hover_started", [crate::Variant::from(m.as_str())]);
                }
            }
            if down && let Some(m) = over {
                self.press_consumed = true;
                self.emit_signal(id, "meta_clicked", [crate::Variant::from(m.as_str())]);
            }
        }
    }

    /// Draw items (glyphs, outlines, lines, backgrounds), link areas and the
    /// text's height for a rich text label.
    #[allow(clippy::type_complexity)]
    pub(crate) fn draw_rich_text(
        &mut self,
        l: &RichTextLabel,
        global: glam::Affine2,
        oversample: f32,
    ) -> (Vec<crate::DrawItem>, Vec<(Vec2, Vec2, String)>, f32) {
        use crate::DrawShape;
        use glam::Affine2;
        let (laid, height) = self.layout_rich_text(l);
        let msdf = self.fonts.is_msdf(l.font);
        let mut backgrounds = Vec::new();
        let mut outlines = Vec::new();
        let mut glyphs = Vec::new();
        let mut links = Vec::new();
        let rect = |pos: Vec2, size: Vec2, color: Color| crate::DrawItem {
            transform: global * Affine2::from_scale_angle_translation(size, 0.0, pos),
            color,
            texture: crate::TextureId::WHITE,
            shape: DrawShape::Rect,
            uv: [0.0, 0.0, 1.0, 1.0],
            z: 0,
            layer: 0,
            screen_space: false,
            clip: None,
            material: crate::MaterialId::NONE,
        };
        let shown = |c: &LaidChar| {
            l.visible_characters < 0 || (c.visible_index as i32) < l.visible_characters
        };
        for c in &laid {
            if c.ch == '\n' || !shown(c) {
                continue;
            }
            let style = &l.parsed.styles[c.style as usize];
            let base = style.color.unwrap_or(l.default_color);
            let (off, color) = apply_effects(&style.effects, c.index, c.pen.x, l.time, base);
            if let Some(bg) = style.bg_color {
                backgrounds.push(rect(
                    Vec2::new(c.pen.x, c.line_top),
                    Vec2::new(c.advance, c.line_height),
                    bg,
                ));
            }
            if let Some(url) = &style.url {
                links.push((
                    Vec2::new(c.pen.x, c.line_top),
                    Vec2::new(c.pen.x + c.advance, c.line_top + c.line_height),
                    url.clone(),
                ));
            }
            // Like glyphs, lines sit on whole pixels, except with MSDF fonts.
            let snap = |v: f32| if msdf { v } else { v.round() };
            let line = snap((c.size / 16.0).max(1.0));
            if style.underline || style.url.is_some() {
                glyphs.push(rect(
                    c.pen + off + Vec2::new(0.0, snap(c.size * 0.12)),
                    Vec2::new(c.advance, line),
                    color,
                ));
            }
            if style.strikethrough {
                glyphs.push(rect(
                    c.pen + off - Vec2::new(0.0, snap(c.size * 0.3)),
                    Vec2::new(c.advance, line),
                    color,
                ));
            }
            let (_, Some(q)) = self.fonts.char_glyph(l.font, c.ch, c.size, oversample) else {
                continue;
            };
            let (texture, shape) = self.fonts.glyph_source(&q, &mut self.textures);
            let mut pos = c.pen + off + q.position;
            if !msdf {
                pos = pos.round();
            }
            // Italic leans glyphs right above the baseline.
            let lean = if style.italic { 0.2 } else { 0.0 };
            let baseline = c.pen.y + off.y;
            let quad = |q: &crate::PlacedGlyph, texture, shape, at: Vec2, color: Color| {
                let t = Affine2::from_cols(
                    Vec2::new(q.size.x, 0.0),
                    Vec2::new(-lean * q.size.y, q.size.y),
                    Vec2::new(at.x - lean * (at.y - baseline), at.y),
                );
                crate::DrawItem {
                    transform: global * t,
                    color,
                    texture,
                    shape,
                    uv: q.uv,
                    z: 0,
                    layer: 0,
                    screen_space: false,
                    clip: None,
                    material: crate::MaterialId::NONE,
                }
            };
            let glyph = |at: Vec2, color: Color| quad(&q, texture, shape, at, color);
            if style.outline_size > 0.0 {
                let o = style.outline_size;
                let oc = style
                    .outline_color
                    .with_alpha(style.outline_color.a * color.a);
                if msdf {
                    // The distance field knows where it is.
                    if let Some((q, shape)) = self.fonts.char_outline(l.font, c.ch, c.size, o) {
                        let (texture, _) = self.fonts.glyph_source(&q, &mut self.textures);
                        let at = c.pen + off + q.position;
                        outlines.push(quad(&q, texture, shape, at, oc));
                    }
                } else {
                    for k in 0..8 {
                        let a = k as f32 * std::f32::consts::FRAC_PI_4;
                        outlines.push(glyph(pos + Vec2::new(a.cos(), a.sin()) * o, oc));
                    }
                }
            }
            glyphs.push(glyph(pos, color));
            if style.bold {
                // Drawn twice, a pixel apart.
                glyphs.push(glyph(pos + Vec2::X, color));
            }
        }
        backgrounds.extend(outlines);
        backgrounds.extend(glyphs);
        (backgrounds, links, height)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tags_like_godot() {
        let t = RichText::parse("a[b]b[color=red]c[/color][/b]d [lb]x[rb] [unknown]e[/i]");
        assert_eq!(t.plain(), "abcd [x] [unknown]e[/i]");
        let style = |i: usize| &t.styles[t.style_of[i] as usize];
        assert!(!style(0).bold);
        assert!(style(1).bold && style(1).color.is_none());
        assert_eq!(style(2).color, Some(Color::rgb(1.0, 0.0, 0.0)));
        assert!(style(2).bold);
        assert!(!style(3).bold && style(3).color.is_none());

        let t = RichText::parse("[wave amp=50 freq=2]hi[/wave][url=shop]buy[/url][url]x.org[/url]");
        assert_eq!(
            t.styles[t.style_of[0] as usize].effects,
            [TextFx::Wave {
                amp: 50.0,
                freq: 2.0
            }]
        );
        assert_eq!(
            t.styles[t.style_of[2] as usize].url.as_deref(),
            Some("shop")
        );
        assert_eq!(
            t.styles[t.style_of[5] as usize].url.as_deref(),
            Some("x.org")
        );
        assert_eq!(
            parse_color("#f80"),
            Some(Color::rgba(1.0, 0.53333336, 0.0, 1.0))
        );
    }

    #[test]
    fn effects_follow_godots_formulas() {
        let (o, _) = apply_effects(
            &[TextFx::Wave {
                amp: 20.0,
                freq: 5.0,
            }],
            0,
            0.0,
            0.1,
            Color::WHITE,
        );
        assert!((o.y - (0.5f32).sin() * 2.0).abs() < 1e-5);
        let fade = [TextFx::Fade {
            at: 2,
            start: 1,
            length: 4,
        }];
        let alpha = |i| apply_effects(&fade, i, 0.0, 0.0, Color::WHITE).1.a;
        assert_eq!(
            (alpha(2), alpha(3), alpha(5), alpha(9)),
            (1.0, 1.0, 0.5, 0.0)
        );
        assert_eq!(godot_ease(0.25, -2.0), 0.125);
        assert_eq!(pingpong(1.5, 1.0), 0.5);
    }
}
