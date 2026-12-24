//! `ConfigFile`: sections of key/value settings in Godot's INI-like text format.
//!
//! ```text
//! [audio]
//! music_volume=0.8
//! muted=false
//!
//! [player]
//! name="Mustafa"
//! spawn=Vector2(64, 320)
//! best_times=[41.5, 44.25]
//! ```
//!
//! Godot recommends `ConfigFile` for settings; it is also fine for small game
//! saves. Files Godot writes with `ConfigFile.save()` load here too (for the
//! value types RGE knows: null, bools, ints, floats, strings, `Vector2`,
//! `Vector3`, `Quaternion`, `Color` and arrays).

use std::fmt::Write as _;
use std::path::Path;

use glam::{Quat, Vec2, Vec3};

use crate::{Color, Variant};

/// Errors from [`ConfigFile::load`] and [`ConfigFile::parse`].
#[derive(Debug)]
pub enum ConfigError {
    Io(std::io::Error),
    /// `line` is 1-based.
    Parse {
        line: usize,
        message: String,
    },
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::Io(e) => write!(f, "{e}"),
            ConfigError::Parse { line, message } => write!(f, "line {line}: {message}"),
        }
    }
}

impl std::error::Error for ConfigError {}

/// Settings grouped in sections, kept in insertion order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ConfigFile {
    sections: Vec<(String, Vec<(String, Variant)>)>,
}

impl ConfigFile {
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets a value; `Variant::Nil` removes the key (like Godot).
    pub fn set_value(&mut self, section: &str, key: &str, value: impl Into<Variant>) {
        let value = value.into();
        if value == Variant::Nil {
            self.erase_section_key(section, key);
            return;
        }
        let i = match self.sections.iter().position(|(s, _)| s == section) {
            Some(i) => i,
            None => {
                self.sections.push((section.to_owned(), Vec::new()));
                self.sections.len() - 1
            }
        };
        let keys = &mut self.sections[i].1;
        match keys.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => *v = value,
            None => keys.push((key.to_owned(), value)),
        }
    }

    pub fn get_value(&self, section: &str, key: &str) -> Option<&Variant> {
        self.sections
            .iter()
            .find(|(s, _)| s == section)?
            .1
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    /// The value, or `default` when it is missing.
    pub fn get_or(&self, section: &str, key: &str, default: impl Into<Variant>) -> Variant {
        self.get_value(section, key)
            .cloned()
            .unwrap_or_else(|| default.into())
    }

    pub fn get_f32(&self, section: &str, key: &str, default: f32) -> f32 {
        self.get_value(section, key)
            .and_then(Variant::as_float)
            .map_or(default, |v| v as f32)
    }

    pub fn get_i64(&self, section: &str, key: &str, default: i64) -> i64 {
        self.get_value(section, key)
            .and_then(Variant::as_int)
            .unwrap_or(default)
    }

    pub fn get_bool(&self, section: &str, key: &str, default: bool) -> bool {
        self.get_value(section, key)
            .and_then(Variant::as_bool)
            .unwrap_or(default)
    }

    pub fn get_string(&self, section: &str, key: &str, default: &str) -> String {
        self.get_value(section, key)
            .and_then(Variant::as_str)
            .unwrap_or(default)
            .to_owned()
    }

    pub fn has_section(&self, section: &str) -> bool {
        self.sections.iter().any(|(s, _)| s == section)
    }

    pub fn has_section_key(&self, section: &str, key: &str) -> bool {
        self.get_value(section, key).is_some()
    }

    pub fn sections(&self) -> impl Iterator<Item = &str> {
        self.sections.iter().map(|(s, _)| s.as_str())
    }

    pub fn section_keys(&self, section: &str) -> impl Iterator<Item = &str> {
        self.sections
            .iter()
            .filter(move |(s, _)| s == section)
            .flat_map(|(_, keys)| keys.iter().map(|(k, _)| k.as_str()))
    }

    pub fn erase_section(&mut self, section: &str) {
        self.sections.retain(|(s, _)| s != section);
    }

    pub fn erase_section_key(&mut self, section: &str, key: &str) {
        if let Some((_, keys)) = self.sections.iter_mut().find(|(s, _)| s == section) {
            keys.retain(|(k, _)| k != key);
        }
    }

    /// Reads a file (`user://` paths work, see [`crate::fs`]).
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ConfigError> {
        let text = crate::fs::read_to_string(path).map_err(ConfigError::Io)?;
        Self::parse(&text)
    }

    /// Writes the file (`user://` paths work).
    pub fn save(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        crate::fs::write(path, self.to_text())
    }

    /// The file contents in Godot's format.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        let mut first = true;
        for (section, keys) in &self.sections {
            if !first {
                out.push('\n');
            }
            first = false;
            let _ = writeln!(out, "[{section}]");
            out.push('\n');
            for (key, value) in keys {
                let _ = writeln!(out, "{key}={}", write_value(value));
            }
        }
        out
    }

    /// Parses Godot's `ConfigFile` text. Keys before any section go to section `""`.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let mut cfg = ConfigFile::new();
        let mut section = String::new();
        let mut lines = text.lines().enumerate().peekable();
        while let Some((i, raw)) = lines.next() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
                continue;
            }
            let err = |message: String| ConfigError::Parse {
                line: i + 1,
                message,
            };
            if let Some(rest) = line.strip_prefix('[') {
                let name = rest
                    .strip_suffix(']')
                    .ok_or_else(|| err("missing ']' after the section name".into()))?;
                section = name.trim().to_owned();
                if !cfg.has_section(&section) {
                    cfg.sections.push((section.clone(), Vec::new()));
                }
                continue;
            }
            let (key, value) = line
                .split_once('=')
                .ok_or_else(|| err(format!("expected `key=value`, found `{line}`")))?;
            // Values (strings, arrays) may continue over several lines.
            let mut value_text = value.trim().to_owned();
            let parsed = loop {
                match parse_value(&value_text) {
                    Ok(v) => break v,
                    Err(Incomplete::More) if lines.peek().is_some() => {
                        let (_, next) = lines.next().expect("peeked");
                        value_text.push('\n');
                        value_text.push_str(next);
                    }
                    Err(Incomplete::More) => {
                        return Err(err("value is not closed before the end".into()));
                    }
                    Err(Incomplete::Bad(m)) => return Err(err(m)),
                }
            };
            cfg.set_value(&section, key.trim(), parsed);
        }
        Ok(cfg)
    }
}

fn write_float(f: f64) -> String {
    if f.is_nan() {
        "nan".into()
    } else if f.is_infinite() {
        if f > 0.0 { "inf".into() } else { "-inf".into() }
    } else if f.fract() == 0.0 && f.abs() < 1e15 {
        format!("{f:.1}") // keep the ".0" so it reads back as a float
    } else {
        format!("{f}")
    }
}

fn write_value(v: &Variant) -> String {
    match v {
        // The ids mean nothing in another run.
        Variant::Nil
        | Variant::Node(_)
        | Variant::Mesh(_)
        | Variant::Material3D(_)
        | Variant::Texture(_) => "null".into(),
        Variant::Bool(b) => b.to_string(),
        Variant::Int(i) => i.to_string(),
        Variant::Float(f) => write_float(*f),
        Variant::Str(s) => {
            let mut out = String::with_capacity(s.len() + 2);
            out.push('"');
            for c in s.chars() {
                match c {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    '\t' => out.push_str("\\t"),
                    '\r' => out.push_str("\\r"),
                    c => out.push(c),
                }
            }
            out.push('"');
            out
        }
        Variant::Vec2(v) => write_numbers("Vector2", &v.to_array()),
        Variant::Vec3(v) => write_numbers("Vector3", &v.to_array()),
        Variant::Quat(q) => write_numbers("Quaternion", &q.to_array()),
        Variant::Color(c) => write_numbers("Color", &[c.r, c.g, c.b, c.a]),
        Variant::Array(items) => {
            let inner: Vec<String> = items.iter().map(write_value).collect();
            format!("[{}]", inner.join(", "))
        }
    }
}

fn write_numbers(name: &str, numbers: &[f32]) -> String {
    let numbers = numbers.iter().map(|&n| trim_float(n as f64));
    format!("{name}({})", numbers.collect::<Vec<_>>().join(", "))
}

/// Godot writes `Vector2(64, 320)` without trailing zeros.
fn trim_float(f: f64) -> String {
    if f.fract() == 0.0 && f.abs() < 1e15 {
        format!("{}", f as i64)
    } else {
        format!("{f}")
    }
}

enum Incomplete {
    /// The value continues on the next line.
    More,
    Bad(String),
}

fn parse_value(text: &str) -> Result<Variant, Incomplete> {
    let mut p = Parser {
        chars: text.chars().collect(),
        pos: 0,
    };
    let v = p.value()?;
    p.skip_ws();
    if p.pos < p.chars.len() {
        return Err(Incomplete::Bad(format!(
            "unexpected `{}` after the value",
            p.chars[p.pos..].iter().collect::<String>()
        )));
    }
    Ok(v)
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, c: char) -> Result<(), Incomplete> {
        self.skip_ws();
        match self.peek() {
            Some(x) if x == c => {
                self.pos += 1;
                Ok(())
            }
            Some(x) => Err(Incomplete::Bad(format!("expected `{c}`, found `{x}`"))),
            None => Err(Incomplete::More),
        }
    }

    fn word(&mut self) -> String {
        let start = self.pos;
        while self
            .peek()
            .is_some_and(|c| c.is_alphanumeric() || "_.+-".contains(c))
        {
            self.pos += 1;
        }
        self.chars[start..self.pos].iter().collect()
    }

    fn number(&mut self) -> Result<f64, Incomplete> {
        self.skip_ws();
        let w = self.word();
        match w.as_str() {
            "inf" => Ok(f64::INFINITY),
            "-inf" | "inf_neg" => Ok(f64::NEG_INFINITY),
            "nan" => Ok(f64::NAN),
            _ => w
                .parse()
                .map_err(|_| Incomplete::Bad(format!("`{w}` is not a number"))),
        }
    }

    /// The numbers of a vector: `(1, 2.5)`.
    fn numbers<const N: usize>(&mut self) -> Result<[f32; N], Incomplete> {
        let mut out = [0.0; N];
        for (i, n) in out.iter_mut().enumerate() {
            self.expect(if i == 0 { '(' } else { ',' })?;
            *n = self.number()? as f32;
        }
        self.expect(')')?;
        Ok(out)
    }

    fn value(&mut self) -> Result<Variant, Incomplete> {
        self.skip_ws();
        match self.peek() {
            None => Err(Incomplete::More),
            Some('"') => self.string().map(Variant::Str),
            Some('[') => {
                self.pos += 1;
                let mut items = Vec::new();
                loop {
                    self.skip_ws();
                    match self.peek() {
                        None => return Err(Incomplete::More),
                        Some(']') => {
                            self.pos += 1;
                            return Ok(Variant::Array(items));
                        }
                        _ => {}
                    }
                    items.push(self.value()?);
                    self.skip_ws();
                    match self.peek() {
                        Some(',') => self.pos += 1,
                        Some(']') => {}
                        None => return Err(Incomplete::More),
                        Some(c) => {
                            return Err(Incomplete::Bad(format!(
                                "expected `,` or `]` in the array, found `{c}`"
                            )));
                        }
                    }
                }
            }
            Some(_) => {
                let w = self.word();
                match w.as_str() {
                    "null" => Ok(Variant::Nil),
                    "true" => Ok(Variant::Bool(true)),
                    "false" => Ok(Variant::Bool(false)),
                    "inf" => Ok(Variant::Float(f64::INFINITY)),
                    "inf_neg" | "-inf" => Ok(Variant::Float(f64::NEG_INFINITY)),
                    "nan" => Ok(Variant::Float(f64::NAN)),
                    "Vector2" | "Vector2i" => {
                        self.numbers().map(|n| Variant::Vec2(Vec2::from_array(n)))
                    }
                    "Vector3" | "Vector3i" => {
                        self.numbers().map(|n| Variant::Vec3(Vec3::from_array(n)))
                    }
                    "Quaternion" => self.numbers().map(|n| Variant::Quat(Quat::from_array(n))),
                    "Color" => self
                        .numbers()
                        .map(|[r, g, b, a]| Variant::Color(Color::rgba(r, g, b, a))),
                    "" => Err(Incomplete::Bad(format!(
                        "unexpected `{}`",
                        self.peek().unwrap_or(' ')
                    ))),
                    w if w.contains(['.', 'e', 'E']) && !w.starts_with("0x") => w
                        .parse()
                        .map(Variant::Float)
                        .map_err(|_| Incomplete::Bad(format!("`{w}` is not a number"))),
                    w => w.parse().map(Variant::Int).map_err(|_| {
                        Incomplete::Bad(format!("unknown value `{w}` (types RGE reads: null, bool, int, float, \"string\", Vector2(x, y), Vector3(x, y, z), Quaternion(x, y, z, w), Color(r, g, b, a), [arrays])"))
                    }),
                }
            }
        }
    }

    fn string(&mut self) -> Result<String, Incomplete> {
        self.pos += 1; // opening quote
        let mut out = String::new();
        loop {
            let Some(c) = self.peek() else {
                return Err(Incomplete::More);
            };
            self.pos += 1;
            match c {
                '"' => return Ok(out),
                '\\' => {
                    let Some(e) = self.peek() else {
                        return Err(Incomplete::More);
                    };
                    self.pos += 1;
                    out.push(match e {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        other => other,
                    });
                }
                c => out.push(c),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_every_type() {
        let mut cfg = ConfigFile::new();
        cfg.set_value("audio", "music_volume", 0.8);
        cfg.set_value("audio", "muted", false);
        cfg.set_value("player", "name", "Mus\"tafa\n");
        cfg.set_value("player", "spawn", Vec2::new(64.0, 320.5));
        cfg.set_value("player", "level", 3);
        cfg.set_value("player", "best", 41.0);
        cfg.set_value("scores", "top", vec![100, 50, 20]);
        let text = cfg.to_text();
        assert!(text.contains("best=41.0\n"), "{text}");
        assert!(text.contains("spawn=Vector2(64, 320.5)\n"), "{text}");
        assert!(text.contains("top=[100, 50, 20]\n"), "{text}");
        let back = ConfigFile::parse(&text).unwrap();
        assert_eq!(back, cfg);
        assert_eq!(
            back.get_value("player", "best"),
            Some(&Variant::Float(41.0))
        );
        assert_eq!(back.get_i64("player", "level", 0), 3);
        assert_eq!(back.get_string("player", "name", ""), "Mus\"tafa\n");
    }

    #[test]
    fn reads_files_written_by_godot() {
        // As written by Godot 4's ConfigFile.save().
        let text = "[display]\n\nfullscreen=true\nsize=Vector2i(1280, 720)\n\n\
                    [hiscores]\n\nnames=[\"ada\", \"linus\"]\npoints=[1500,\n900]\n";
        let cfg = ConfigFile::parse(text).unwrap();
        assert!(cfg.get_bool("display", "fullscreen", false));
        assert_eq!(
            cfg.get_value("display", "size"),
            Some(&Variant::Vec2(Vec2::new(1280.0, 720.0)))
        );
        assert_eq!(
            cfg.get_value("hiscores", "points"),
            Some(&Variant::Array(vec![Variant::Int(1500), Variant::Int(900)]))
        );
        assert_eq!(cfg.sections().collect::<Vec<_>>(), ["display", "hiscores"]);
    }

    #[test]
    fn keeps_positions_and_rotations_in_3d() {
        let mut cfg = ConfigFile::new();
        let turn = Quat::from_rotation_y(0.3);
        cfg.set_value("a", "at", Vec3::new(64.0, -0.1, 1e-9));
        cfg.set_value("a", "turn", turn);
        cfg.set_value("a", "none", Quat::IDENTITY);
        cfg.set_value("a", "tint", Color::rgba(1.0, 0.45, 0.0, 0.5));
        let text = cfg.to_text();
        assert!(text.contains("none=Quaternion(0, 0, 0, 1)\n"), "{text}");
        assert!(text.contains("at=Vector3(64, -0.1"), "{text}");
        assert!(text.contains("tint=Color(1, 0.4"), "{text}");
        assert_eq!(ConfigFile::parse(&text).unwrap(), cfg);
        // Godot's own for whole numbers.
        let cfg = ConfigFile::parse("cell=Vector3i(1, -2, 3)\n").unwrap();
        let cell = cfg.get_value("", "cell").and_then(Variant::as_vec3);
        assert_eq!(cell, Some(Vec3::new(1.0, -2.0, 3.0)));
        for bad in [
            "Vector3(1, 2)",
            "Vector3(1, 2, 3, 4)",
            "Quaternion(1, 2, 3)",
            "Color(1, 2, 3)",
        ] {
            let e = ConfigFile::parse(&format!("x={bad}\n")).unwrap_err();
            assert!(matches!(e, ConfigError::Parse { line: 1, .. }), "{e}");
        }
        let e = ConfigFile::parse("x=Basis(1)\n").unwrap_err();
        assert!(e.to_string().contains("Quaternion(x, y, z, w)"), "{e}");
    }

    #[test]
    fn defaults_erasing_and_errors() {
        let mut cfg = ConfigFile::new();
        assert_eq!(cfg.get_f32("a", "b", 2.5), 2.5);
        assert_eq!(cfg.get_or("a", "b", "x"), Variant::from("x"));
        cfg.set_value("a", "b", 1);
        cfg.set_value("a", "b", Variant::Nil);
        assert!(!cfg.has_section_key("a", "b"));
        assert!(cfg.has_section("a"));
        cfg.erase_section("a");
        assert!(!cfg.has_section("a"));

        let err = ConfigFile::parse("[ok]\nx=1\ny=Rect2(1, 0, 0, 1)\n").unwrap_err();
        assert!(matches!(err, ConfigError::Parse { line: 3, .. }), "{err}");
        assert!(ConfigFile::parse("x=\"open").is_err());
        assert!(ConfigFile::parse("[broken\n").is_err());
    }

    #[test]
    fn saves_to_user_storage() {
        let mut cfg = ConfigFile::new();
        cfg.set_value("game", "coins", 12);
        cfg.save("user://config_test/settings.cfg").unwrap();
        let back = ConfigFile::load("user://config_test/settings.cfg").unwrap();
        assert_eq!(back.get_i64("game", "coins", 0), 12);
        assert!(matches!(
            ConfigFile::load("user://config_test/missing.cfg"),
            Err(ConfigError::Io(_))
        ));
    }
}
