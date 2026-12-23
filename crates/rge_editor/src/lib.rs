//! The scene editor of RGE: what is behind its windows.
//!
//! - [`document`]: a scene being edited. Every change goes through
//!   [`document::Document::apply`], which refuses what would break the scene.
//! - [`stage`]: the scene as a picture that does not run.
//! - [`text`]: a scene file's own text as a tree, so that comments, layout and
//!   everything the editor does not know stay as they are.
//! - [`file`]: opening, saving and recovery.
//! - [`refs`]: paths between nodes, which follow renamed and moved nodes.
//! - [`literal`]: single values as text.

pub mod document;
pub mod file;
pub mod literal;
pub mod refs;
pub mod stage;
pub mod text;
