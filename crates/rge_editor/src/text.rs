//! A scene file as a tree of its own text. Printing the tree gives the file
//! again, byte for byte; an edit replaces a small piece and shares the rest.

use std::ops::Range;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use rge::PackedScene;
use rge::rge_core::scene_file::NodeDesc;

use crate::literal::{quote, unquote, without_some};

/// Names a node of the document for as long as the editor runs, through edits,
/// moves and undo.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeUid(u64);

impl NodeUid {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

// ---------------------------------------------------------------------------
// Scanning
// ---------------------------------------------------------------------------

/// A piece of RON that is never split.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Token {
    Space,
    /// `// ...`, without the line break.
    LineComment,
    /// `/* ... */`
    BlockComment,
    /// A name or a number.
    Word,
    /// A string or a character.
    Quoted,
    /// Any other character, such as a bracket.
    Punct(char),
}

impl Token {
    fn is_trivia(self) -> bool {
        self == Token::Space || self.is_comment()
    }

    fn is_comment(self) -> bool {
        matches!(self, Token::LineComment | Token::BlockComment)
    }
}

/// White space as RON has it.
fn is_space(c: char) -> bool {
    matches!(
        c,
        ' ' | '\t'
            | '\n'
            | '\r'
            | '\x0B'
            | '\x0C'
            | '\u{85}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{2028}'
            | '\u{2029}'
    )
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | '+' | '-')
}

/// The token at `at` and where it ends. `None` at the end of the text.
pub(crate) fn token(text: &str, at: usize) -> Result<Option<(Token, usize)>, String> {
    let rest = &text[at..];
    let Some(first) = rest.chars().next() else {
        return Ok(None);
    };
    let run = |f: fn(char) -> bool| rest.find(|c| !f(c)).unwrap_or(rest.len());
    let (token, length) = if is_space(first) {
        (Token::Space, run(is_space))
    } else if rest.starts_with("//") {
        let end = rest.find('\n').unwrap_or(rest.len());
        let end = end - usize::from(rest[..end].ends_with('\r'));
        (Token::LineComment, end)
    } else if rest.starts_with("/*") {
        (Token::BlockComment, block_comment(rest)?)
    } else if let Some(length) = quoted(rest)? {
        (Token::Quoted, length)
    } else if rest.starts_with("r#") && rest[2..].starts_with(is_word) {
        let name = &rest[2..];
        let end = name.find(|c| !is_word(c)).unwrap_or(name.len());
        (Token::Word, 2 + end)
    } else if is_word(first) {
        (Token::Word, run(is_word))
    } else {
        (Token::Punct(first), first.len_utf8())
    };
    Ok(Some((token, at + length)))
}

/// The length of a comment that may hold others.
fn block_comment(rest: &str) -> Result<usize, String> {
    let (mut depth, mut at) = (0, 0);
    while at < rest.len() {
        if rest[at..].starts_with("/*") {
            depth += 1;
            at += 2;
        } else if rest[at..].starts_with("*/") {
            depth -= 1;
            at += 2;
            if depth == 0 {
                return Ok(at);
            }
        } else {
            at += rest[at..].chars().next().map_or(1, char::len_utf8);
        }
    }
    Err("a /* comment does not end".to_owned())
}

/// The length of the string or character that `rest` starts with, if it does.
fn quoted(rest: &str) -> Result<Option<usize>, String> {
    let plain = rest.strip_prefix('b').unwrap_or(rest);
    let prefix = rest.len() - plain.len();
    let quote = match plain.chars().next() {
        Some(q @ ('"' | '\'')) => q,
        Some('r') => {
            let hashes = plain[1..].len() - plain[1..].trim_start_matches('#').len();
            let start = 1 + hashes;
            if !plain[start..].starts_with('"') {
                return Ok(None);
            }
            let end = format!("\"{}", "#".repeat(hashes));
            let length = plain[start + 1..]
                .find(&end)
                .ok_or("a string does not end")?;
            return Ok(Some(prefix + start + 1 + length + end.len()));
        }
        _ => return Ok(None),
    };
    let mut chars = plain.char_indices().skip(1);
    while let Some((i, c)) = chars.next() {
        if c == '\\' {
            chars.next();
        } else if c == quote {
            return Ok(Some(prefix + i + 1));
        }
    }
    Err("a string does not end".to_owned())
}

/// All tokens of `text`, as far as they can be told apart.
pub(crate) fn tokens(text: &str) -> impl Iterator<Item = (Token, Range<usize>)> + '_ {
    let mut at = 0;
    std::iter::from_fn(move || {
        let (token, end) = token(text, at).ok()??;
        let range = at..end;
        at = end;
        Some((token, range))
    })
}

/// Skips white space and comments.
pub(crate) fn skip_trivia(text: &str, mut at: usize) -> Result<usize, String> {
    while let Some((t, end)) = token(text, at)? {
        if !t.is_trivia() {
            break;
        }
        at = end;
    }
    Ok(at)
}

/// Where the value that starts at `at` ends.
pub(crate) fn value_end(text: &str, at: usize) -> Result<usize, String> {
    match token(text, at)? {
        Some((Token::Quoted, end)) => Ok(end),
        Some((Token::Word, end)) => {
            // Perhaps the name of what the brackets hold.
            let named = text[at..].starts_with(|c: char| c.is_alphabetic() || c == '_');
            let next = skip_trivia(text, end)?;
            if named && text[next..].starts_with('(') {
                brackets_end(text, next)
            } else {
                Ok(end)
            }
        }
        Some((Token::Punct('(' | '[' | '{'), _)) => brackets_end(text, at),
        _ => Err("a value is missing".to_owned()),
    }
}

fn brackets_end(text: &str, mut at: usize) -> Result<usize, String> {
    let mut open = Vec::new();
    while let Some((t, end)) = token(text, at)? {
        match t {
            Token::Punct('(') => open.push(')'),
            Token::Punct('[') => open.push(']'),
            Token::Punct('{') => open.push('}'),
            Token::Punct(c @ (')' | ']' | '}')) => {
                if open.pop() != Some(c) {
                    return Err(format!("a '{c}' closes nothing"));
                }
                if open.is_empty() {
                    return Ok(end);
                }
            }
            _ => {}
        }
        at = end;
    }
    Err("a bracket is not closed".to_owned())
}

/// `text` without the space around it, if it is exactly one value.
pub fn single_value(text: &str) -> Result<&str, String> {
    let text = text.trim_matches(is_space);
    if text.is_empty() {
        return Err("a value is missing".to_owned());
    }
    match value_end(text, 0)? {
        end if end == text.len() => Ok(text),
        end => Err(format!(
            "there is more than one value: \"{}\" is too much",
            text[end..].trim()
        )),
    }
}

/// A step from a value to one inside of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Key<'a> {
    Field(&'a str),
    /// The place in a list or tuple.
    Index(usize),
    /// The key in a map, as it is written.
    Entry(&'a str),
}

/// Calls `f` for the value and every value inside of it, with the way to it and
/// where it is.
pub(crate) fn each_value<'a>(
    text: &'a str,
    f: &mut impl FnMut(&[Key<'a>], Range<usize>),
) -> Result<(), String> {
    let at = skip_trivia(text, 0)?;
    visit(text, at, &mut Vec::new(), f)
}

fn visit<'a>(
    text: &'a str,
    start: usize,
    way: &mut Vec<Key<'a>>,
    f: &mut impl FnMut(&[Key<'a>], Range<usize>),
) -> Result<(), String> {
    let end = value_end(text, start)?;
    let mut at = start;
    let mut named = "";
    if let Some((Token::Word, word)) = token(text, at)? {
        named = &text[at..word];
        at = skip_trivia(text, word)?;
        if at >= end {
            f(way, start..end);
            return Ok(());
        }
    }
    if named == "Some" {
        let inner = skip_trivia(text, at + 1)?;
        return visit(text, inner, way, f);
    }
    f(way, start..end);
    let map = match text[at..].chars().next() {
        Some('{') => true,
        Some('(' | '[') => false,
        _ => return Ok(()),
    };
    at = skip_trivia(text, at + 1)?;
    for index in 0.. {
        if at + 1 >= end {
            break;
        }
        let mut key = Key::Index(index);
        let mut value = at;
        let after = value_end(text, at)?;
        let colon = skip_trivia(text, after)?;
        if text[colon..].starts_with(':') {
            let name = &text[at..after];
            key = match map {
                true => Key::Entry(name),
                false => Key::Field(name.strip_prefix("r#").unwrap_or(name)),
            };
            value = skip_trivia(text, colon + 1)?;
        }
        way.push(key);
        visit(text, value, way, f)?;
        way.pop();
        at = skip_trivia(text, value_end(text, value)?)?;
        if text[at..].starts_with(',') {
            at = skip_trivia(text, at + 1)?;
        }
    }
    Ok(())
}

/// The entries of a map with texts as keys, and where their values are.
pub(crate) fn map_entries(text: &str) -> Vec<(String, Range<usize>)> {
    let mut out = Vec::new();
    // The engine has read it, so there are no errors.
    let _ = each_value(text, &mut |way, range| {
        if let [Key::Entry(key)] = way
            && let Some(key) = unquote(key)
        {
            out.push((key, range));
        }
    });
    out
}

/// Replaces ranges of `text`, given in order.
pub(crate) fn replace_ranges(text: &str, changes: &[(Range<usize>, String)]) -> String {
    let mut out = String::new();
    let mut at = 0;
    for (range, new) in changes {
        out.push_str(&text[at..range.start]);
        out.push_str(new);
        at = range.end;
    }
    out + &text[at..]
}

// ---------------------------------------------------------------------------
// The tree
// ---------------------------------------------------------------------------

/// The whole file.
#[derive(Clone, Debug)]
pub struct SceneText {
    /// What comes before the root: comments and `#![enable(...)]`.
    head: Rc<str>,
    root: Rc<NodeText>,
    tail: Rc<str>,
    format: Format,
}

/// How the file is written.
#[derive(Clone, Debug)]
struct Format {
    /// The `#![enable(...)]` lines, which nodes need to be read alone.
    enable: Rc<str>,
    line_break: &'static str,
    tabs: bool,
}

/// One node. All its pieces joined are its text.
#[derive(Clone, Debug)]
pub struct NodeText {
    uid: NodeUid,
    /// `(`, perhaps with a name before it.
    open: Rc<str>,
    fields: Vec<Field>,
    /// `)` with what is before it.
    close: Rc<str>,
    /// The node as the engine reads it, without children.
    desc: Rc<NodeDesc>,
}

#[derive(Clone, Debug)]
struct Field {
    /// Space and comments before it.
    lead: Rc<str>,
    name: Rc<str>,
    /// The name as written (`r#type`).
    name_text: Rc<str>,
    colon: Rc<str>,
    value: Value,
    /// The comma and a comment on the same line.
    trail: Rc<str>,
}

#[derive(Clone, Debug)]
enum Value {
    Raw(Rc<str>),
    Children {
        open: Rc<str>,
        items: Vec<Child>,
        close: Rc<str>,
    },
}

#[derive(Clone, Debug)]
struct Child {
    lead: Rc<str>,
    node: Rc<NodeText>,
    trail: Rc<str>,
}

impl NodeText {
    pub fn uid(&self) -> NodeUid {
        self.uid
    }

    /// The node as the engine reads it, without its children.
    pub fn desc(&self) -> &NodeDesc {
        &self.desc
    }

    pub fn children(&self) -> impl DoubleEndedIterator<Item = &Rc<NodeText>> {
        self.items().iter().map(|c| &c.node)
    }

    pub fn child_count(&self) -> usize {
        self.items().len()
    }

    /// The names of the fields the file sets, in its order, without `children`.
    pub fn field_names(&self) -> impl Iterator<Item = &str> {
        self.fields
            .iter()
            .filter(|f| matches!(f.value, Value::Raw(_)))
            .map(|f| &*f.name)
    }

    /// The value of a field as the file has it.
    pub fn field(&self, name: &str) -> Option<&str> {
        self.fields.iter().find_map(|f| match &f.value {
            Value::Raw(text) if *f.name == *name => Some(&**text),
            _ => None,
        })
    }

    /// The entries of a field that is a map with texts as keys, such as
    /// `properties`, as the file has them.
    pub fn entries(&self, field: &str) -> Vec<(String, &str)> {
        let text = self.field(field).unwrap_or_default();
        let all = map_entries(text).into_iter();
        all.map(|(key, range)| (key, &text[range])).collect()
    }

    /// The value of an entry of such a field. The last one counts.
    pub fn entry(&self, field: &str, key: &str) -> Option<&str> {
        let entries = self.entries(field).into_iter().rev();
        entries.into_iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    fn items(&self) -> &[Child] {
        self.fields
            .iter()
            .find_map(|f| match &f.value {
                Value::Children { items, .. } => Some(&items[..]),
                Value::Raw(_) => None,
            })
            .unwrap_or_default()
    }

    /// Builds the description again after a change of the fields.
    fn read(&mut self, enable: &str) -> Result<(), String> {
        let mut text = Printer::new("\n");
        text.push(enable);
        text.push(&self.open);
        for f in &self.fields {
            // Only that of the root counts, and it was read with the whole file.
            if *f.name == *"format" {
                continue;
            }
            if let Value::Raw(value) = &f.value {
                for piece in [&f.lead, &f.name_text, &f.colon, value, &f.trail] {
                    text.push(piece);
                }
            }
        }
        text.push(&self.close);
        let scene = PackedScene::parse(&text.out, "").map_err(|e| message(&e))?;
        let mut desc = scene.root;
        if let Some(format) = self.field("format").filter(|f| *f != "None") {
            let format = ron::from_str(without_some(format));
            desc.format = Some(format.map_err(|_| "format: must be a whole number")?);
        }
        self.desc = Rc::new(desc);
        Ok(())
    }

    /// Sets the value of field `i`, or makes a field with this name if there is
    /// none. `new_line` is for one on a line of its own.
    fn put(&mut self, i: Option<usize>, name: &str, name_text: &str, value: &str, new_line: &str) {
        if let Some(i) = i {
            let f = &mut self.fields[i];
            if let Value::Raw(old) = &f.value {
                // Comments in the old value, unless the new one has them, perhaps
                // as others that something can follow on the line.
                let mut kept: Vec<String> = comments(value).map(inline_comment).collect();
                let lost = comments(old).filter(|c| {
                    let kept_at = kept.iter().position(|k| *k == inline_comment(c));
                    kept_at.map(|i| kept.remove(i)).is_none()
                });
                let lost = comments_before(lost, line_start(&f.lead));
                f.lead = format!("{}{lost}", f.lead).into();
            }
            f.value = Value::Raw(value.into());
            return;
        }
        let mut field = Field {
            lead: "".into(),
            name: name.into(),
            name_text: name_text.into(),
            colon: ": ".into(),
            value: Value::Raw(value.into()),
            trail: ",".into(),
        };
        let last = self.fields.iter().rposition(|f| *f.name != *"children");
        match last {
            // The version and the name come first.
            _ if matches!(name_text, "format" | "name") && !self.fields.is_empty() => {
                let first = &mut self.fields[0];
                match line_start(&first.lead) {
                    Some(line) => field.lead = line.into(),
                    None => first.lead = format!(" {}", first.lead.trim_start()).into(),
                }
                self.fields.insert(0, field);
            }
            Some(i) => {
                let before = &mut self.fields[i];
                let ends_line = comments(&before.trail).any(|c| c.starts_with("//"));
                field.lead = match line_start(&before.lead) {
                    Some(line) => line.into(),
                    None if ends_line => new_line.into(),
                    None => " ".into(),
                };
                if !has_comma(&before.trail) {
                    before.trail = with_comma(&before.trail);
                    field.trail = "".into();
                }
                self.fields.insert(i + 1, field);
            }
            None => {
                match self.fields.first_mut() {
                    Some(children) if line_start(&children.lead).is_none() => {
                        children.lead = format!(" {}", children.lead.trim_start()).into();
                    }
                    Some(children) => {
                        field.lead = line_start(&children.lead).unwrap_or_default().into();
                    }
                    None => field.trail = "".into(),
                }
                self.fields.insert(0, field);
            }
        }
    }

    /// Takes field `i` away. Its comments stay.
    fn take_out(&mut self, i: usize) {
        let old = self.fields.remove(i);
        let line = line_start(&old.lead);
        let mut stays = String::new();
        if comments(&old.lead).next().is_some() {
            stays.push_str(old.lead.trim_end());
        }
        let Value::Raw(value) = &old.value else {
            unreachable!("children are no such field");
        };
        for c in comments(&old.colon)
            .chain(comments(value))
            .chain(comments(&old.trail))
        {
            match line {
                Some(line) => stays.push_str(&format!("{line}{c}")),
                None => stays.push_str(&format!(" {}", inline_comment(c))),
            }
        }
        if i == self.fields.len() {
            // A bracket on the same line would be a part of the comment.
            let last = tokens(&stays).last();
            if last.is_some_and(|t| t.0 == Token::LineComment) && !self.close.contains('\n') {
                stays.push_str(line.unwrap_or("\n"));
                self.close = self.close.trim_start().into();
            }
            self.close = format!("{stays}{}", self.close).into();
            if !has_comma(&old.trail)
                && let Some(last) = self.fields.last_mut()
            {
                last.trail = without_comma(&last.trail);
            }
        } else {
            let next = &mut self.fields[i];
            // The first one starts right after the bracket.
            next.lead = if i == 0 && line_start(&next.lead).is_none() {
                let space = space_of(&old.lead);
                format!("{stays}{space}{}", next.lead.trim_start()).into()
            } else {
                format!("{stays}{}", next.lead).into()
            };
        }
    }

    /// Changes every piece of the node and what is in it.
    fn each_piece(&mut self, f: &mut impl FnMut(&mut Rc<str>)) {
        f(&mut self.open);
        for field in &mut self.fields {
            f(&mut field.lead);
            f(&mut field.name_text);
            f(&mut field.colon);
            match &mut field.value {
                Value::Raw(text) => f(text),
                Value::Children { open, items, close } => {
                    f(open);
                    for item in items {
                        f(&mut item.lead);
                        Rc::make_mut(&mut item.node).each_piece(f);
                        f(&mut item.trail);
                    }
                    f(close);
                }
            }
            f(&mut field.trail);
        }
        f(&mut self.close);
    }
}

/// Reads a whole scene with the engine, which decides what a scene is.
///
/// This happens on a thread with a large stack: in debug builds the engine's
/// reader needs almost 200 KB for each level of nodes, and the main thread has
/// 1 MB on Windows.
pub fn read_scene(text: &str) -> Result<NodeDesc, String> {
    std::thread::scope(|s| {
        let reader = std::thread::Builder::new().stack_size(32 << 20);
        let read = || PackedScene::parse(text, "").map_err(|e| message(&e));
        let thread = reader.spawn_scoped(s, read).map_err(|e| e.to_string())?;
        let scene = thread.join().map_err(|_| "reading the scene failed")?;
        Ok(scene?.root)
    })
}

/// What a scene error says, without the folder it puts before it.
fn message(e: &rge::SceneError) -> String {
    match e {
        rge::SceneError::Parse { message, .. } => {
            // Not the names of all fields that a node can have.
            let list = message.find(", expected one of");
            let end = list.filter(|i| message.len() - i > 200);
            message[..end.unwrap_or(message.len())].to_owned()
        }
        e => e.to_string(),
    }
}

/// Joins pieces. A `//` comment always ends with its line.
struct Printer<'a> {
    out: String,
    line_break: &'a str,
    in_comment: bool,
}

impl<'a> Printer<'a> {
    fn new(line_break: &'a str) -> Self {
        Self {
            out: String::new(),
            line_break,
            in_comment: false,
        }
    }

    fn push(&mut self, piece: &str) {
        if piece.is_empty() {
            return;
        }
        if self.in_comment && !piece.starts_with('\n') && !piece.starts_with("\r\n") {
            self.out.push_str(self.line_break);
        }
        self.out.push_str(piece);
        self.in_comment = piece.contains("//")
            && tokens(piece)
                .last()
                .is_some_and(|t| t.0 == Token::LineComment);
    }

    /// Prints a node, or stops where `stop` says so.
    fn node(&mut self, n: &NodeText, stop: &impl Fn(Place) -> bool) -> bool {
        if stop(Place::Node(n.uid)) {
            return true;
        }
        self.push(&n.open);
        for f in &n.fields {
            self.push(&f.lead);
            if stop(Place::Field(n.uid, &f.name)) {
                return true;
            }
            self.push(&f.name_text);
            self.push(&f.colon);
            match &f.value {
                Value::Raw(text) => self.push(text),
                Value::Children { open, items, close } => {
                    self.push(open);
                    for item in items {
                        self.push(&item.lead);
                        if self.node(&item.node, stop) {
                            return true;
                        }
                        self.push(&item.trail);
                    }
                    self.push(close);
                }
            }
            self.push(&f.trail);
        }
        self.push(&n.close);
        false
    }
}

/// Where printing can stop.
enum Place<'a> {
    Node(NodeUid),
    Field(NodeUid, &'a str),
}

impl SceneText {
    /// Takes a scene file apart. It must be one the engine can read.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut at = 0;
        let mut enable = String::new();
        loop {
            at = skip_trivia(text, at)?;
            if !text[at..].starts_with('#') {
                break;
            }
            // #![enable(...)]
            let brackets = text[at..].find('[').ok_or("a '#' that enables nothing")?;
            let end = brackets_end(text, at + brackets)?;
            enable.push_str(&text[at..end]);
            enable.push('\n');
            at = end;
        }
        let format = Format {
            enable: enable.into(),
            line_break: if text.contains("\r\n") { "\r\n" } else { "\n" },
            tabs: text.contains("\n\t"),
        };
        let mut parser = Parser {
            text,
            at,
            enable: &format.enable,
            depth: 0,
        };
        let root = parser.node()?;
        let end = parser.at;
        if skip_trivia(text, end)? != text.len() {
            return Err("there is something after the scene".to_owned());
        }
        Ok(Self {
            head: text[..at].into(),
            root,
            tail: text[end..].into(),
            format,
        })
    }

    pub fn root(&self) -> &Rc<NodeText> {
        &self.root
    }

    /// The text of the file.
    pub fn print(&self) -> String {
        let mut p = Printer::new(self.format.line_break);
        p.push(&self.head);
        p.node(&self.root, &|_| false);
        p.push(&self.tail);
        p.out
    }

    /// The scene as the engine reads it.
    pub fn desc(&self) -> NodeDesc {
        fn build(n: &NodeText) -> NodeDesc {
            NodeDesc {
                children: n.children().map(|c| build(c)).collect(),
                ..(*n.desc).clone()
            }
        }
        build(&self.root)
    }

    /// Every node, parents first.
    pub fn nodes(&self) -> impl Iterator<Item = &Rc<NodeText>> {
        let mut stack = vec![&self.root];
        std::iter::from_fn(move || {
            let n = stack.pop()?;
            stack.extend(n.children().rev());
            Some(n)
        })
    }

    pub fn node(&self, uid: NodeUid) -> Option<&Rc<NodeText>> {
        self.nodes().find(|n| n.uid == uid)
    }

    /// Child indexes from the root to a node.
    pub fn path(&self, uid: NodeUid) -> Option<Vec<usize>> {
        fn find(n: &NodeText, uid: NodeUid, path: &mut Vec<usize>) -> bool {
            if n.uid == uid {
                return true;
            }
            n.children().enumerate().any(|(i, c)| {
                path.push(i);
                let found = find(c, uid, path);
                if !found {
                    path.pop();
                }
                found
            })
        }
        let mut path = Vec::new();
        find(&self.root, uid, &mut path).then_some(path)
    }

    /// The node at child indexes from the root.
    pub fn at(&self, path: &[usize]) -> Option<&Rc<NodeText>> {
        let mut n = &self.root;
        for &i in path {
            n = &n.items().get(i)?.node;
        }
        Some(n)
    }

    /// The parent of a node, and the node's place among its children.
    pub fn parent(&self, uid: NodeUid) -> Option<(&Rc<NodeText>, usize)> {
        let path = self.path(uid)?;
        let (index, parent) = path.split_last()?;
        Some((self.at(parent)?, *index))
    }

    /// Whether `node` is `above` or inside of it.
    pub fn is_inside(&self, node: NodeUid, above: NodeUid) -> bool {
        match (self.path(node), self.path(above)) {
            (Some(node), Some(above)) => node.starts_with(&above),
            _ => false,
        }
    }

    /// Nodes as text for the clipboard, which [`Self::pieces`] reads: one node,
    /// or a list of them in brackets.
    pub fn copy(&self, nodes: &[NodeUid]) -> Option<String> {
        let mut texts = nodes.iter().map(|&n| self.copy_one(n));
        if let [_] = nodes {
            return texts.next()?;
        }
        let texts = texts.collect::<Option<Vec<_>>>()?;
        Some(format!("[\n{},\n]", texts.join(",\n")))
    }

    /// A node alone, without the indentation it has in the file.
    fn copy_one(&self, uid: NodeUid) -> Option<String> {
        let mut node = self.node(uid)?.clone();
        dedent(&mut node, &mut [], column(&self.before(Place::Node(uid))));
        let mut p = Printer::new(self.format.line_break);
        p.node(&node, &|_| false);
        Some(p.out)
    }

    /// The text of the file up to a place.
    fn before(&self, place: Place) -> String {
        let mut p = Printer::new(self.format.line_break);
        p.push(&self.head);
        p.node(&self.root, &|at| match (&place, at) {
            (Place::Node(a), Place::Node(b)) => *a == b,
            (Place::Field(a, x), Place::Field(b, y)) => *a == b && *x == y,
            _ => false,
        });
        p.out
    }

    /// Changes a node, leaving other copies of the scene as they are.
    fn change<R>(&mut self, uid: NodeUid, f: impl FnOnce(&mut NodeText) -> R) -> Result<R, String> {
        let path = self.path(uid).ok_or("the node is not there any more")?;
        let mut n = Rc::make_mut(&mut self.root);
        for i in path {
            let items = n.fields.iter_mut().find_map(|f| match &mut f.value {
                Value::Children { items, .. } => Some(items),
                Value::Raw(_) => None,
            });
            n = Rc::make_mut(&mut items.expect("the path goes through it")[i].node);
        }
        Ok(f(n))
    }

    /// One step more of indentation than `indent`.
    fn deeper(&self, indent: &str) -> String {
        if self.format.tabs {
            return format!("{indent}\t");
        }
        // To the next multiple of four, also from the odd column of a field
        // under the first one after a bracket.
        " ".repeat((indent.len() / 4 + 1) * 4)
    }
}

/// Maps inside of each other with these keys, down to the value.
fn new_map(path: &[&str], value: &str) -> String {
    path.iter().rev().fold(value.to_owned(), |value, key| {
        format!("{{{}: {value}}}", quote(key))
    })
}

/// A map with texts as keys, taken apart as if it was a node with these fields.
fn read_map(text: &str) -> Result<NodeText, String> {
    let mut parser = Parser {
        text,
        at: skip_trivia(text, 0)?,
        enable: "",
        depth: 0,
    };
    if !parser.starts_with('{') {
        return Err("a map must start with '{'".to_owned());
    }
    let open = parser.take(parser.at + 1);
    let mut fields = Vec::new();
    let close = loop {
        let start = parser.at;
        let lead = parser.trivia()?;
        if parser.starts_with('}') {
            parser.at = start;
            break parser.take(start + lead.len() + 1);
        }
        let name_text = parser.take(value_end(text, parser.at)?);
        let start = parser.at;
        let colon = skip_trivia(text, start)?;
        if !text[colon..].starts_with(':') {
            return Err(format!("a ':' is missing after {name_text}"));
        }
        let colon = parser.take(skip_trivia(text, colon + 1)?);
        fields.push(Field {
            lead,
            name: unquote(&name_text).ok_or("a key is no text")?.into(),
            name_text,
            colon,
            value: Value::Raw(parser.take(value_end(text, parser.at)?)),
            trail: parser.trail()?,
        });
    };
    Ok(NodeText {
        uid: NodeUid::new(),
        open,
        fields,
        close,
        desc: Rc::default(),
    })
}

struct Parser<'a> {
    text: &'a str,
    at: usize,
    enable: &'a str,
    depth: usize,
}

impl<'a> Parser<'a> {
    fn starts_with(&self, c: char) -> bool {
        self.text[self.at..].starts_with(c)
    }

    /// Takes the text up to `end`.
    fn take(&mut self, end: usize) -> Rc<str> {
        let piece = &self.text[self.at..end];
        self.at = end;
        piece.into()
    }

    fn trivia(&mut self) -> Result<Rc<str>, String> {
        let end = skip_trivia(self.text, self.at)?;
        Ok(self.take(end))
    }

    /// A comma after what was read, and a comment that ends its line.
    fn trail(&mut self) -> Result<Rc<str>, String> {
        let start = self.at;
        let comma = skip_trivia(self.text, start)?;
        let mut end = start;
        if self.text[comma..].starts_with(',') {
            end = comma + 1;
        }
        // The comment, unless something else follows it on the line.
        let mut at = end;
        while let Some((t, next)) = token(self.text, at)? {
            let piece = &self.text[at..next];
            match t {
                Token::LineComment => {
                    end = next;
                    break;
                }
                Token::Space if piece.contains('\n') => {
                    if at > end && !self.text[end..at].trim().is_empty() {
                        end = at;
                    }
                    break;
                }
                Token::Space => {}
                Token::BlockComment if !piece.contains('\n') => {}
                _ => break,
            }
            at = next;
        }
        Ok(self.take(end))
    }

    fn node(&mut self) -> Result<Rc<NodeText>, String> {
        // RON itself does not go deeper.
        self.depth += 1;
        if self.depth > 64 {
            return Err("nodes are nested too deeply".to_owned());
        }
        let mut bracket = self.at;
        if let Some((Token::Word, end)) = token(self.text, self.at)? {
            bracket = skip_trivia(self.text, end)?;
        }
        if !self.text[bracket..].starts_with('(') {
            return Err("a node must start with '('".to_owned());
        }
        let open = self.take(bracket + 1);
        let mut fields = Vec::new();
        let close = loop {
            let start = self.at;
            let lead = self.trivia()?;
            if self.starts_with(')') {
                self.at = start;
                let end = start + lead.len() + 1;
                break self.take(end);
            }
            fields.push(self.field(lead)?);
        };
        self.depth -= 1;
        let mut node = NodeText {
            uid: NodeUid::new(),
            open,
            fields,
            close,
            desc: Rc::default(),
        };
        node.read(self.enable)?;
        Ok(Rc::new(node))
    }

    fn field(&mut self, lead: Rc<str>) -> Result<Field, String> {
        let Some((Token::Word, end)) = token(self.text, self.at)? else {
            let rest: String = self.text[self.at..].chars().take(20).collect();
            return Err(format!("a field's name is missing before \"{rest}\""));
        };
        let name_text = self.take(end);
        let start = self.at;
        let colon = skip_trivia(self.text, start)?;
        if !self.text[colon..].starts_with(':') {
            return Err(format!("a ':' is missing after \"{name_text}\""));
        }
        let end = skip_trivia(self.text, colon + 1)?;
        let colon = self.take(end);
        let name: Rc<str> = name_text.strip_prefix("r#").unwrap_or(&name_text).into();
        let value = if *name == *"children" && self.starts_with('[') {
            let open = self.take(self.at + 1);
            let (items, close) = self.items(Some(']'))?;
            Value::Children { open, items, close }
        } else {
            let end = value_end(self.text, self.at)?;
            Value::Raw(self.take(end))
        };
        Ok(Field {
            lead,
            name,
            name_text,
            colon,
            value,
            trail: self.trail()?,
        })
    }

    /// Nodes up to a bracket, or to the end of the text.
    fn items(&mut self, end: Option<char>) -> Result<(Vec<Child>, Rc<str>), String> {
        let mut items = Vec::new();
        loop {
            let start = self.at;
            let lead = self.trivia()?;
            let closes = match end {
                Some(c) => self.starts_with(c),
                None => self.at == self.text.len(),
            };
            if closes {
                self.at = start;
                let end = start + lead.len() + usize::from(end.is_some());
                return Ok((items, self.take(end)));
            }
            items.push(Child {
                lead,
                node: self.node()?,
                trail: self.trail()?,
            });
        }
    }
}

// ---------------------------------------------------------------------------
// Pieces between things
// ---------------------------------------------------------------------------

fn comments(text: &str) -> impl Iterator<Item = &str> {
    tokens(text)
        .filter(|(t, _)| t.is_comment())
        .map(|(_, r)| &text[r])
}

fn has_comma(trail: &str) -> bool {
    tokens(trail).any(|(t, _)| t == Token::Punct(','))
}

fn without_comma(trail: &str) -> Rc<str> {
    match tokens(trail).find(|(t, _)| *t == Token::Punct(',')) {
        Some((_, r)) => format!("{}{}", &trail[..r.start], &trail[r.end..]).into(),
        None => trail.into(),
    }
}

fn with_comma(trail: &Rc<str>) -> Rc<str> {
    if has_comma(trail) {
        trail.clone()
    } else {
        format!(",{trail}").into()
    }
}

/// The space that puts something where the thing with this `lead` is: a line
/// break with an indentation, or `None` on the same line.
fn line_start(lead: &str) -> Option<&str> {
    let i = lead.rfind('\n')?;
    let start = i - usize::from(lead[..i].ends_with('\r'));
    let indent = lead[i + 1..].find(|c| c != ' ' && c != '\t');
    Some(&lead[start..indent.map_or(lead.len(), |n| i + 1 + n)])
}

/// The space of a `lead` without its comments: a line start, or what is before
/// anything else on the same line.
fn space_of(lead: &str) -> &str {
    let same_line = lead.find(|c| !is_space(c)).unwrap_or(lead.len());
    line_start(lead).unwrap_or(&lead[..same_line])
}

/// A `//` comment as one that others can follow on the line.
fn inline_comment(comment: &str) -> String {
    match comment.strip_prefix("//") {
        Some(text) if !text.contains("*/") && !text.contains("/*") => {
            format!("/*{} */", text.trim_end())
        }
        _ => comment.to_owned(),
    }
}

/// Comments, each followed by `line` (a line break with an indentation) or, on
/// the same line, by a space.
fn comments_before<'a>(comments: impl IntoIterator<Item = &'a str>, line: Option<&str>) -> String {
    let mut out = String::new();
    for c in comments {
        match line {
            Some(line) => out.push_str(&format!("{c}{line}")),
            None => out.push_str(&format!("{} ", inline_comment(c))),
        }
    }
    out
}

/// The last line of `text` with everything but white space turned into spaces:
/// the indentation of what continues at this column.
fn column(text: &str) -> String {
    let line = &text[text.rfind('\n').map_or(0, |i| i + 1)..];
    line.chars()
        .map(|c| if c == '\t' { '\t' } else { ' ' })
        .collect()
}

/// The indentation of the last line of `text`.
fn indentation(text: &str) -> String {
    let line = &text[text.rfind('\n').map_or(0, |i| i + 1)..];
    line.chars()
        .take_while(|c| matches!(c, ' ' | '\t'))
        .collect()
}

/// Changes the indentation of every line that starts in `text`, but not in
/// strings.
pub(crate) fn indent_lines(text: &str, f: &mut impl FnMut(&str) -> String) -> Option<String> {
    if !text.contains('\n') {
        return None;
    }
    let mut out = String::new();
    for (t, range) in tokens(text) {
        let piece = &text[range];
        if t == Token::Quoted {
            out.push_str(piece);
            continue;
        }
        let mut lines = piece.split_inclusive('\n');
        out.push_str(lines.next().unwrap_or_default());
        for line in lines {
            let end = line.find(|c| c != ' ' && c != '\t').unwrap_or(line.len());
            // No spaces on empty lines.
            if !matches!(line[end..].chars().next(), Some('\n' | '\r')) {
                out.push_str(&f(&line[..end]));
            }
            out.push_str(&line[end..]);
        }
        if piece.ends_with('\n') {
            out.push_str(&f(""));
        }
    }
    Some(out)
}

/// Takes the indentation of the place at `column` away from a node and its
/// comments.
fn dedent(node: &mut Rc<NodeText>, comments: &mut [Rc<str>], column: String) {
    let node = Rc::make_mut(node);
    // A node that starts further to the right than its own later lines.
    let mut least = column.len();
    node.each_piece(&mut |piece| {
        indent_lines(piece, &mut |indent| {
            least = least.min(indent.len());
            String::new()
        });
    });
    let mut cut = |piece: &mut Rc<str>| {
        if let Some(text) = indent_lines(piece, &mut |i| i[least.min(i.len())..].to_owned()) {
            *piece = text.into();
        }
    };
    node.each_piece(&mut cut);
    comments.iter_mut().for_each(cut);
}

fn indent(node: &mut Rc<NodeText>, comments: &mut [Rc<str>], by: &str) {
    let mut add = |piece: &mut Rc<str>| {
        if let Some(text) = indent_lines(piece, &mut |i| format!("{by}{i}")) {
            *piece = text.into();
        }
    };
    if !by.is_empty() {
        Rc::make_mut(node).each_piece(&mut add);
        comments.iter_mut().for_each(add);
    }
}

/// Line breaks as the file has them, but not in strings.
fn convert_breaks(text: &str, line_break: &str) -> String {
    let mut out = String::new();
    for (t, range) in tokens(text) {
        let piece = &text[range];
        if t == Token::Quoted {
            out.push_str(piece);
        } else {
            out.push_str(&piece.replace("\r\n", "\n").replace('\n', line_break));
        }
    }
    out
}

/// Splits the lead of a node: what stays when the node goes, and the comments
/// that belong to it, which are those directly above.
fn split_lead(lead: &str, line_break: &str) -> (String, Vec<Rc<str>>) {
    let mut stays = String::new();
    let mut own: Vec<Rc<str>> = Vec::new();
    let mut first_line = true;
    for (t, range) in tokens(lead) {
        if t.is_comment() {
            own.push(lead[range].into());
            continue;
        }
        let breaks = lead[range.clone()].matches('\n').count();
        if !own.is_empty() && (breaks > 1 || (breaks == 1 && first_line)) {
            stays = lead[..range.start].to_owned();
            if breaks > 1 {
                stays.push_str(line_break);
            }
            own.clear();
        }
        first_line &= breaks == 0;
    }
    (stays, own)
}

// ---------------------------------------------------------------------------
// Edits
// ---------------------------------------------------------------------------

/// A node on its way to a new place, with the comments that belong to it.
/// Without indentation.
#[derive(Clone, Debug)]
pub struct Piece {
    comments: Vec<Rc<str>>,
    node: Rc<NodeText>,
    /// The comment at the end of its line, with the space before it.
    after: Rc<str>,
}

impl Piece {
    pub fn uid(&self) -> NodeUid {
        self.node.uid
    }

    pub fn node(&self) -> &NodeText {
        &self.node
    }

    /// How many comments it took along.
    pub fn comment_count(&self) -> usize {
        self.comments.len() + comments(&self.after).count()
    }
}

/// What can go wrong with an edit of the text.
pub type TextResult<T = ()> = Result<T, String>;

impl SceneText {
    /// Sets a field to a value in RON, or takes it away. `children` is not one
    /// of these fields.
    pub fn set_field(&mut self, node: NodeUid, name: &str, value: Option<&str>) -> TextResult {
        if name == "children" {
            return Err("children are not a value".to_owned());
        }
        let value = match value {
            Some(v) => convert_breaks(single_value(v)?, self.format.line_break),
            None => return self.remove_field(node, name),
        };
        let enable = self.format.enable.clone();
        let there = self.node(node).ok_or("the node is not there any more")?;
        let found = there.fields.iter().position(|f| *f.name == *name);
        if found.is_some() && there.field(name) == Some(&value) {
            return Ok(());
        }
        let new_line = self.new_line(node);
        self.change(node, |n| {
            n.put(found, name, name, &value, &new_line);
            n.read(&enable)
        })?
    }

    /// Sets an entry of a field that is a map with texts as keys, or takes it
    /// away, and the field with the last one. The other entries and all comments
    /// stay.
    pub fn set_entry(
        &mut self,
        node: NodeUid,
        field: &str,
        key: &str,
        value: Option<&str>,
    ) -> TextResult {
        self.set_in_entry(node, field, &[key], value)
    }

    /// The same for an entry of a map inside of such a map, and so on: `path` has
    /// the key of each. Maps on the way that are not there are made.
    pub fn set_in_entry(
        &mut self,
        node: NodeUid,
        field: &str,
        path: &[&str],
        value: Option<&str>,
    ) -> TextResult {
        let there = self.node(node).ok_or("the node is not there any more")?;
        let Some(old) = there.field(field) else {
            let Some(value) = value else {
                return Ok(());
            };
            return self.set_field(node, field, Some(&new_map(path, single_value(value)?)));
        };
        let value = value.map(single_value).transpose()?;
        let value = value.map(|v| convert_breaks(v, self.format.line_break));
        let new = self.set_in_map(old, path, value.as_deref(), self.new_line(node))?;
        self.set_field(node, field, new.as_deref())
    }

    /// A map with the entry at `path` set or taken away. `None`: nothing is left
    /// of it. `line` is a line break with the indentation of the field it is in.
    fn set_in_map(
        &self,
        map: &str,
        path: &[&str],
        value: Option<&str>,
        line: String,
    ) -> TextResult<Option<String>> {
        let [key, inside @ ..] = path else {
            return Err("a key is missing".to_owned());
        };
        let mut map = read_map(map)?;
        let place = |map: &NodeText| map.fields.iter().rposition(|f| *f.name == **key);
        let line = line + if self.format.tabs { "\t" } else { "    " };
        let value = match (inside, place(&map).map(|i| &map.fields[i].value), value) {
            ([], _, value) => value.map(str::to_owned),
            (_, Some(Value::Raw(old)), _) => self.set_in_map(old, inside, value, line.clone())?,
            (_, _, value) => value.map(|v| new_map(inside, v)),
        };
        if let Some(value) = value {
            map.put(place(&map), key, &quote(key), &value, &line);
        } else {
            // It may be there twice.
            while let Some(i) = place(&map) {
                if map.fields.len() == 1 {
                    return Ok(None);
                }
                map.take_out(i);
            }
        }
        Ok(Some(self.print_map(&map)))
    }

    /// Adds entries with keys that are not there yet, each on a line of its own if
    /// the field is new. Their values have no indentation.
    pub(crate) fn add_entries(
        &mut self,
        node: NodeUid,
        field: &str,
        entries: &[(String, String)],
    ) -> TextResult {
        let end = self.new_line(node);
        let line = format!("{end}{}", if self.format.tabs { "\t" } else { "    " });
        let by = line.trim_start_matches(['\r', '\n']);
        let there = self.node(node).is_some_and(|n| n.field(field).is_some());
        let mut map = "{".to_owned();
        for (key, value) in entries {
            let value = crate::literal::indent(value, by);
            let value = convert_breaks(&value, self.format.line_break);
            match there {
                true => self.set_in_entry(node, field, &[key], Some(&value))?,
                false => map += &format!("{line}{}: {value},", quote(key)),
            }
        }
        match there || entries.is_empty() {
            true => Ok(()),
            false => self.set_field(node, field, Some(&format!("{map}{end}}}"))),
        }
    }

    fn print_map(&self, map: &NodeText) -> String {
        let mut p = Printer::new(self.format.line_break);
        p.node(map, &|_| false);
        p.out
    }

    /// A map with another `"type"`, and only those other entries that `keeps`
    /// says yes to. Its comments stay.
    pub(crate) fn with_type(
        &self,
        map: &str,
        name: &str,
        keeps: impl Fn(&str, &str) -> bool,
    ) -> TextResult<String> {
        let mut map = read_map(map)?;
        let goes = |f: &Field| match &f.value {
            Value::Raw(value) => *f.name != *"type" && !keeps(&f.name, value),
            Value::Children { .. } => false,
        };
        while let Some(i) = map.fields.iter().position(goes) {
            map.take_out(i);
        }
        let place = map.fields.iter().rposition(|f| *f.name == *"type");
        map.put(place, "type", &quote("type"), &quote(name), " ");
        Ok(self.print_map(&map))
    }

    /// A line break with the indentation for a field on a line of its own.
    fn new_line(&self, node: NodeUid) -> String {
        let own = self.node(node).and_then(|n| {
            let mut lines = n.fields.iter().filter_map(|f| line_start(&f.lead));
            lines.next_back().map(str::to_owned)
        });
        own.unwrap_or_else(|| {
            let indent = indentation(&self.before(Place::Node(node)));
            format!("{}{}", self.format.line_break, self.deeper(&indent))
        })
    }

    /// Takes a field away. Its comments stay.
    fn remove_field(&mut self, node: NodeUid, name: &str) -> TextResult {
        let enable = self.format.enable.clone();
        let there = self.node(node).ok_or("the node is not there any more")?;
        let Some(i) = there.fields.iter().position(|f| *f.name == *name) else {
            return Ok(());
        };
        self.change(node, |n| {
            n.take_out(i);
            n.read(&enable)
        })?
    }

    /// Reads nodes to add: one or more, or a list of them in brackets.
    pub fn pieces(&self, text: &str) -> TextResult<Vec<Piece>> {
        let text = convert_breaks(text, self.format.line_break);
        let start = skip_trivia(&text, 0)?;
        let mut parser = Parser {
            text: &text,
            at: 0,
            enable: &self.format.enable,
            depth: 0,
        };
        let items = if text[start..].starts_with('[') {
            parser.at = start + 1;
            let (items, _) = parser.items(Some(']'))?;
            if skip_trivia(&text, parser.at)? != text.len() {
                return Err("there is something after the nodes".to_owned());
            }
            items
        } else {
            parser.items(None)?.0
        };
        if items.is_empty() {
            return Err("there is no node".to_owned());
        }
        let pieces = items.into_iter().map(|item| {
            let comments = comments(&item.lead).map(Rc::from).collect();
            let column = column(&item.lead);
            Piece::new(comments, item, column)
        });
        Ok(pieces.collect())
    }

    /// Puts a node among the children of `parent`, as number `index` (or last).
    pub fn insert(&mut self, parent: NodeUid, index: usize, piece: Piece) -> TextResult {
        let there = self
            .node(parent)
            .ok_or("the parent is not there any more")?;
        let line_break = self.format.line_break;
        if !there.fields.iter().any(|f| *f.name == *"children") {
            let lead = if there.fields.is_empty() {
                String::new()
            } else {
                self.new_line(parent)
            };
            self.change(parent, |n| {
                let mut trail = ",".into();
                if let Some(last) = n.fields.last_mut()
                    && !has_comma(&last.trail)
                {
                    last.trail = with_comma(&last.trail);
                    trail = "".into();
                } else if n.fields.is_empty() {
                    trail = "".into();
                }
                n.fields.push(Field {
                    lead: lead.into(),
                    name: "children".into(),
                    name_text: "children".into(),
                    colon: ": ".into(),
                    value: Value::Children {
                        open: "[".into(),
                        items: Vec::new(),
                        close: "]".into(),
                    },
                    trail,
                });
            })?;
        }
        let there = self
            .node(parent)
            .ok_or("the parent is not there any more")?;
        let items = there.items();
        let index = index.min(items.len());
        let around = indentation(&self.before(Place::Field(parent, "children")));

        // Where the new node goes, and the one after it if that one was first.
        let mut next_lead = None;
        let line: Option<String> = match items {
            [] => Some(format!("{line_break}{}", self.deeper(&around))),
            [only] if line_start(&only.lead).is_none() => {
                // Below or above it, at the same column.
                let column = column(&self.before(Place::Node(only.node.uid)));
                let below = Some(format!("{line_break}{column}"));
                if index == 0 {
                    next_lead = below;
                    None
                } else {
                    below
                }
            }
            items => {
                let beside = &items[index.min(items.len() - 1)];
                let line = line_start(&beside.lead).map(str::to_owned);
                if index == 0 && line.is_none() {
                    let second = line_start(&items[1].lead);
                    next_lead = Some(second.unwrap_or(" ").to_owned());
                }
                line
            }
        };
        let column = match &line {
            Some(line) => line[line.rfind('\n').map_or(0, |i| i + 1)..].to_owned(),
            // On the line of a sibling: at the end of the one before it, which
            // is near enough.
            None => match items.get(index).or(items.last()) {
                Some(item) => column(&self.before(Place::Node(item.node.uid))),
                None => around.clone(),
            },
        };

        let mut piece = piece;
        indent(&mut piece.node, &mut piece.comments, &column);
        let own = comments_before(piece.comments.iter().map(|c| &**c), line.as_deref());
        let lead = match &line {
            Some(line) => format!("{line}{own}"),
            None if index == 0 => own,
            None => format!(" {own}"),
        };
        self.change(parent, |n| {
            let children = n.fields.iter_mut().find_map(|f| match &mut f.value {
                Value::Children { items, close, .. } => Some((items, close)),
                Value::Raw(_) => None,
            });
            let (items, close) = children.expect("made above");
            let mut trail = with_comma(&piece.after);
            if index == items.len() {
                match items.last_mut() {
                    Some(last) if !has_comma(&last.trail) => {
                        last.trail = with_comma(&last.trail);
                        trail = piece.after;
                    }
                    Some(_) => {}
                    None if close.trim() == "]" => {
                        *close = format!("{line_break}{around}]").into();
                    }
                    None => {}
                }
            }
            if let (Some(lead), Some(next)) = (next_lead, items.get_mut(index)) {
                next.lead = format!("{lead}{}", next.lead.trim_start()).into();
            }
            let lead = lead.into();
            let node = piece.node;
            items.insert(index, Child { lead, node, trail });
        })
    }

    /// Takes a node out, with the comments that belong to it.
    pub fn remove(&mut self, node: NodeUid) -> TextResult<Piece> {
        let line_break = self.format.line_break;
        let column = column(&self.before(Place::Node(node)));
        let (parent, index) = self.parent(node).ok_or("the root stays")?;
        let parent = parent.uid;
        let (item, own) = self.change(parent, |n| {
            let children = n.fields.iter_mut().find_map(|f| match &mut f.value {
                Value::Children { items, close, .. } => Some((items, close)),
                Value::Raw(_) => None,
            });
            let (items, close) = children.expect("it has this child");
            let item = items.remove(index);
            let (stays, own) = split_lead(&item.lead, line_break);
            if let Some(next) = items.get_mut(index) {
                if !stays.is_empty() {
                    next.lead = format!("{stays}{}", next.lead).into();
                } else if index == 0 && line_start(&next.lead).is_none() {
                    let space = space_of(&item.lead);
                    next.lead = format!("{space}{}", next.lead.trim_start()).into();
                }
            } else {
                *close = format!("{stays}{close}").into();
                match items.last_mut() {
                    Some(last) if !has_comma(&item.trail) => {
                        last.trail = without_comma(&last.trail);
                    }
                    None if close.trim() == "]" => *close = "]".into(),
                    _ => {}
                }
            }
            (item, own)
        })?;
        Ok(Piece::new(own, item, column))
    }
}

impl Piece {
    fn new(mut comments: Vec<Rc<str>>, item: Child, column: String) -> Self {
        let mut node = item.node;
        dedent(&mut node, &mut comments, column);
        Self {
            comments,
            node,
            after: without_comma(&item.trail),
        }
    }
}
