//! Offline search over a Markdown and HTML docs tree.
//!
//! Three pieces: `extract` turns a file into a title and text, `index` stores
//! it in SQLite with an FTS5 table plus a folded copy for Arabic, and `server`
//! answers a search box over HTTP on loopback.

pub mod extract;
pub mod index;
pub mod normalize;
pub mod server;

pub use index::{Hit, IndexStats};
