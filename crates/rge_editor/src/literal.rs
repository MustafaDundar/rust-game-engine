//! Single values as RON text: what property fields show and what they accept.

use rge::rge_core::scene_file::{ColorValue, PropertyValue};
use rge::rge_core::{
    Property3D, Property3DKind, PropertyInfo, PropertyKind, ResourceKind3D, resource_type_3d,
    resource_types_3d,
};
use rge::{Color, Vec2};

use crate::text::{Token, indent_lines, map_entries, replace_ranges, single_value, tokens};

/// `text` as a string in RON, with quotes.
pub fn quote(text: &str) -> String {
    ron::to_string(text).unwrap_or_else(|_| format!("{text:?}"))
}

/// The text of a string in RON, whatever way it is written.
pub fn unquote(value: &str) -> Option<String> {
    ron::from_str(value).ok()
}

/// A number the way scene files have it: `0.5`, `12`, `-3`.
pub fn number(value: f32) -> String {
    // No "-0".
    format!("{}", if value == 0.0 { 0.0 } else { value })
}

pub fn vec2(v: Vec2) -> String {
    format!("({}, {})", number(v.x), number(v.y))
}

/// The numbers of a value such as `5`, `(1, 2)` or `(0, 0, 1, 1)`.
pub fn numbers(value: &str) -> Option<Vec<f64>> {
    let value = single_value(value).ok()?;
    let mut out = Vec::new();
    for (i, (token, range)) in tokens(value).enumerate() {
        match token {
            Token::Word => out.push(to_number(&value[range])?),
            Token::Punct('(') if i == 0 => {}
            Token::Punct(',' | ')') if i > 0 => {}
            Token::Space | Token::LineComment | Token::BlockComment => {}
            _ => return None,
        }
    }
    Some(out)
}

pub fn to_vec2(value: &str) -> Option<Vec2> {
    match numbers(value)?[..] {
        [x, y] => Some(Vec2::new(x as f32, y as f32)),
        _ => None,
    }
}

pub fn to_color(value: &str) -> Option<Color> {
    ron::from_str::<ColorValue>(value).ok()?.color()
}

/// The shortest way to write a color.
pub fn color(c: Color) -> String {
    match ColorValue::from_color(c) {
        ColorValue::Hex(hex) => quote(&hex),
        _ => {
            let [r, g, b, a] = [c.r, c.g, c.b, c.a].map(number);
            format!("({r}, {g}, {b}, {a})")
        }
    }
}

/// Takes away the indentation that all later lines of a value have. Returns
/// the value and that indentation.
pub fn outdent(value: &str) -> (String, String) {
    let mut least: Option<String> = None;
    indent_lines(value, &mut |indent| {
        if least.as_ref().is_none_or(|l| indent.len() < l.len()) {
            least = Some(indent.to_owned());
        }
        String::new()
    });
    let least = least.unwrap_or_default();
    let cut = |indent: &str| indent.strip_prefix(&*least).unwrap_or(indent).to_owned();
    let out = indent_lines(value, &mut |i| cut(i));
    (out.unwrap_or_else(|| value.to_owned()), least)
}

/// Indents all lines of a value but the first one.
pub fn indent(value: &str, by: &str) -> String {
    let out = indent_lines(value, &mut |indent| format!("{by}{indent}"));
    out.unwrap_or_else(|| value.to_owned())
}

fn to_number(word: &str) -> Option<f64> {
    if word.starts_with("0x") || word.starts_with("0b") || word.starts_with("0o") {
        return ron::from_str::<i64>(word).ok().map(|n| n as f64);
    }
    word.replace('_', "").parse().ok()
}

/// Says no to numbers that are too large, infinite or no numbers at all.
pub(crate) fn check_finite(value: &str) -> Result<(), String> {
    for (token, range) in tokens(value) {
        let word = &value[range];
        let starts = word.trim_start_matches(['+', '-']);
        let special = matches!(starts, "inf" | "NaN");
        if token != Token::Word || !(special || starts.starts_with(|c: char| c.is_ascii_digit())) {
            continue;
        }
        if !to_number(word).is_some_and(|n| (n as f32).is_finite()) {
            return Err(format!("{word} is not a number that can be used"));
        }
    }
    Ok(())
}

/// Checks a new value of a property beyond what reading the scene does.
/// Returns another value to use if this one is out of range.
pub(crate) fn check(property: &PropertyInfo, value: &str) -> Result<Option<String>, String> {
    let value = without_some(value);
    let one_of = |names: &[&str], found: &str| match names.contains(&found) {
        true => Ok(None),
        false => Err(format!("must be one of {}", names.join(", "))),
    };
    match property.kind {
        PropertyKind::Int { min, max } => {
            let n: i64 = ron::from_str(value).map_err(|_| "must be a whole number")?;
            Ok((n.clamp(min, max) != n).then(|| n.clamp(min, max).to_string()))
        }
        PropertyKind::Float { min, max, .. } => {
            let n = match numbers(value).as_deref() {
                Some([n]) => *n,
                _ => return Err("must be a number".to_owned()),
            };
            Ok((n.clamp(min, max) != n).then(|| n.clamp(min, max).to_string()))
        }
        PropertyKind::Color => match to_color(value) {
            Some(_) => Ok(None),
            None => Err(
                "is not a color: write \"#rrggbb\", \"#rrggbbaa\", (r, g, b) or \
                         (r, g, b, a)"
                    .to_owned(),
            ),
        },
        PropertyKind::Enum(names) => one_of(names, value),
        PropertyKind::Choice(names) => {
            let text = unquote(value).ok_or("must be a text in quotes")?;
            one_of(names, &text)
        }
        _ => Ok(None),
    }
}

/// Checks a new value of a property of a 3D node. Returns another value to use
/// if this one is out of range.
pub(crate) fn check_3d(property: &Property3D, value: &str) -> Result<Option<String>, String> {
    let read = ron::from_str::<PropertyValue>(value);
    match (property.kind, read) {
        (Property3DKind::Bool, Ok(PropertyValue::Bool(_)))
        | (Property3DKind::Vec3 { .. }, Ok(PropertyValue::Vec3(_)))
        | (Property3DKind::Vec2 { .. }, Ok(PropertyValue::Vec2(_)))
        | (Property3DKind::Quat, Ok(PropertyValue::Quat(_))) => Ok(None),
        (Property3DKind::Color, Ok(_)) if to_color(value).is_some() => Ok(None),
        (Property3DKind::Texture, Ok(PropertyValue::Str(file))) if !file.is_empty() => Ok(None),
        (Property3DKind::Int { min, max }, Ok(PropertyValue::Int(n))) => {
            Ok((n.clamp(min, max) != n).then(|| n.clamp(min, max).to_string()))
        }
        (Property3DKind::Resource(_), Ok(PropertyValue::Str(name)))
            if name.len() > 1 && name.starts_with('#') =>
        {
            Ok(None)
        }
        (Property3DKind::Resource(of), Ok(PropertyValue::Map(_))) => check_resource(of, value),
        (
            Property3DKind::Float { min, max, .. },
            Ok(PropertyValue::Int(_) | PropertyValue::Float(_)),
        ) => {
            let n = numbers(value).and_then(|n| n.first().copied());
            let n = n.ok_or("must be a number")? as f32;
            Ok((n.clamp(min, max) != n).then(|| number(n.clamp(min, max))))
        }
        (Property3DKind::Enum(names), Ok(PropertyValue::Str(text)))
            if names.contains(&text.as_str()) =>
        {
            Ok(None)
        }
        (kind, _) => Err(match kind {
            Property3DKind::Bool => "must be true or false".to_owned(),
            Property3DKind::Float { .. } => "must be a number".to_owned(),
            Property3DKind::Vec3 { .. } => "must be three numbers: (x, y, z)".to_owned(),
            Property3DKind::Quat => "must be a quaternion: (x, y, z, w)".to_owned(),
            Property3DKind::Enum(names) => {
                format!("must be one of \"{}\"", names.join("\", \""))
            }
            Property3DKind::Color => {
                "must be a color: \"#rrggbb\", \"#rrggbbaa\", (r, g, b) or (r, g, b, a)".to_owned()
            }
            Property3DKind::Int { .. } => "must be a whole number".to_owned(),
            Property3DKind::Vec2 { .. } => "must be two numbers: (x, y)".to_owned(),
            Property3DKind::Texture => "must be the path of a picture in quotes".to_owned(),
            Property3DKind::Resource(_) => {
                "must be \"#name\" or a map with a \"type\": {\"type\": \"...\"}".to_owned()
            }
            _ => "has another kind of value".to_owned(),
        }),
    }
}

/// The name of a mesh or material type in a map, as [`check_resource`] wants it.
pub(crate) fn resource_type_name(value: &str) -> Option<String> {
    let entries = map_entries(value).into_iter().rev();
    let (_, range) = entries.into_iter().find(|(name, _)| name == "type")?;
    unquote(&value[range])
}

/// The same as [`check_3d`] for a map that is a mesh or a material.
pub(crate) fn check_resource(of: ResourceKind3D, value: &str) -> Result<Option<String>, String> {
    let name = resource_type_name(value);
    let known = name.as_deref().and_then(resource_type_3d);
    let Some(resource_type) = known.filter(|t| t.of == of) else {
        let fitting = resource_types_3d().iter().filter(|t| t.of == of);
        let names: Vec<&str> = fitting.map(|t| t.name).collect();
        let names = names.join("\", \"");
        return Err(format!("needs a \"type\" that is one of \"{names}\""));
    };
    let type_name = resource_type.name;
    let mut changes = Vec::new();
    for (name, range) in map_entries(value) {
        if name == "type" {
            continue;
        }
        let property = resource_type.property(&name);
        let property = property.ok_or_else(|| format!("{name}: a {type_name} does not have it"))?;
        let other = check_3d(property, &value[range.clone()]);
        if let Some(other) = other.map_err(|e| format!("{name}: {e}"))? {
            changes.push((range, other));
        }
    }
    Ok((!changes.is_empty()).then(|| replace_ranges(value, &changes)))
}

/// The value in `Some(value)`, which scene files may leave out.
pub(crate) fn without_some(value: &str) -> &str {
    let inner = value.strip_prefix("Some").map(|v| v.trim_start());
    inner
        .and_then(|v| v.strip_prefix('(')?.strip_suffix(')'))
        .map_or(value, str::trim)
}

/// `"5:12: message"` without the position, which is one in a text that nobody
/// sees.
pub(crate) fn without_position(message: &str) -> &str {
    let rest = message.trim_start_matches(|c: char| c.is_ascii_digit() || matches!(c, ':' | '-'));
    match rest.strip_prefix(' ') {
        Some(rest) if rest.len() < message.len() - 3 => rest,
        _ => message,
    }
}
