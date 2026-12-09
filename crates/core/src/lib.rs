//! The UI-free core of rel: Sessions, Providers, the tool port and the agent loop.
//!
//! The terminal front end is in [`rel_cli`](../rel_cli/index.html), the windowed one in
//! [`rel_gui`](../rel_gui/index.html), and the tools in
//! [`rel_tools`](../rel_tools/index.html). Each depends on this crate, never the reverse.
//!
//! The modules import only downwards through these layers:
//!
//! 1. [`running_harness`]
//! 2. [`open_session`]
//! 3. [`agent`]
//! 4. [`tools`], the port the agent calls tools through
//! 5. [`session`], [`connection`], [`commands`], [`workspace`], [`highlight`] and [`vim`],
//!    which may import each other
//! 6. [`protocol`], which imports nothing else in core
//!
//! `docs/adr/0016-core-is-the-inside-and-everything-else-depends-on-it.md` says why.

pub mod agent;
pub mod commands;
pub mod connection;
pub mod highlight;
pub mod open_session;
pub mod protocol;
pub mod running_harness;
pub mod session;
pub mod tools;
pub mod vim;
pub mod workspace;
