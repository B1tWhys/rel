//! Turning files into the kind-tagged spans of [`protocol`](crate::protocol), so that every
//! interface shows code the same way without running a highlighter of its own (ADR-0022). What
//! belongs here is the road from text to [`CodeLine`](crate::protocol::CodeLine)s: recognizing
//! the language and tagging every character with what it is to it.

mod kinds;
mod lines;
mod reading;

pub use lines::highlight;
pub use reading::highlight_file;
