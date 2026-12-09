//! The file the window's Layout is saved in between runs, and what each Content Panel keeps in
//! it, so that the next launch, a Rebuild's relaunch included, opens on the Layout the person
//! left.
//!
//! There is one file per project, in the data directory of its main checkout, which every
//! window on the project shares. The Layout's own saved form, the tree with its shares and
//! focus, belongs in `layout`. What belongs here is the Content Panels' part of it and the file
//! itself: where it is, its version, and writing it so that a crash leaves the old file or the
//! new one whole, never half of one.
//!
//! What a Content Panel keeps only for this run is not saved: an open menu, the cursor of a
//! Sessions List, the Draft and notices of an Empty Session View, the file a `CodingDemo`
//! had loaded, which the person gets back by submitting its saved path again, and the facts a
//! Build Info panel shows, since the running build already knows them.

use std::collections::HashSet;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sstack::commands::Suggestion;
use sstack::open_session::Place;
use tempfile::NamedTempFile;

use super::StartingConnections;
use super::content::{Content, Demo};
use super::input::Input;
use crate::layout::Saved;

/// The name of the file in the data directory.
const FILE_NAME: &str = "gui-layout.json";

/// The shape of the file this build reads and writes. A file of any other version is ignored as
/// if it were missing, so a change to the shape of the file must change this too.
const VERSION: u32 = 3;

/// What a Content Panel keeps in the saved Layout, which is enough for it to come back as it
/// was: its Panel Type, with the Session a Session View shows, or where and on which Connection
/// an Empty Session View will start its Session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "panel_type")]
pub enum SavedContent {
    /// A Sessions List.
    SessionsList,
    /// A Session View with a Session.
    SessionView {
        /// The id of the Session it shows.
        session: String,
    },
    /// An Empty Session View.
    EmptySessionView {
        /// Where the Session that a first prompt starts works.
        #[serde(with = "SavedPlace")]
        place: Place,
        /// The name of the Connection that a first prompt starts the Session on.
        connection: String,
    },
    /// A `CodingDemo`.
    CodingDemo {
        /// The path typed into it, which comes back ready to submit again.
        path: String,
    },
    /// A Build Info panel.
    BuildInfo,
    /// A Menu Bar.
    MenuBar,
}

/// How the file names where the Session of an Empty Session View will work, since core's
/// [`Place`] has no saved form of its own.
#[derive(Serialize, Deserialize)]
#[serde(remote = "Place", rename_all = "snake_case")]
enum SavedPlace {
    /// In a worktree of its own.
    Worktree,
    /// In the main checkout.
    MainCheckout,
}

/// What is still there for the Content Panels of a saved Layout to come back to, which decides
/// whether and how each comes back.
pub struct StillThere {
    /// The ids of the Sessions a restored Session View may show: those the window has, less
    /// those that a restored Session View already shows, since a Session has at most one
    /// Session View.
    pub sessions: HashSet<String>,
    /// The Connections a restored Empty Session View may start its Session on.
    pub connections: StartingConnections,
    /// Whether the prompt of a restored Empty Session View types into a real nvim.
    pub vim: bool,
    /// Everything the person could run by name in a new Session, which the nvim of a restored
    /// Empty Session View offers while they type a name after `/`.
    pub runnable: Arc<[Suggestion]>,
}

impl StillThere {
    /// Returns the name of the Connection a restored Empty Session View saved with the one
    /// called `saved` starts its Session on: that one if settings still have it, or else the
    /// default.
    fn connection(&self, saved: String) -> String {
        if self.connections.names.contains(&saved) {
            saved
        } else {
            self.connections.default.clone()
        }
    }
}

impl SavedContent {
    /// Returns what the Content Panel showing `content` keeps in the saved Layout.
    pub fn of(content: &Content) -> Self {
        match content {
            Content::SessionsList(_) => Self::SessionsList,
            Content::SessionView(viewing) => Self::SessionView {
                session: viewing.session.clone(),
            },
            Content::EmptySessionView(unstarted) => Self::EmptySessionView {
                place: unstarted.place,
                connection: unstarted.connection.clone(),
            },
            Content::CodingDemo(demo) => Self::CodingDemo {
                path: demo.path.clone(),
            },
            Content::BuildInfo(_) => Self::BuildInfo,
            Content::MenuBar(_) => Self::MenuBar,
        }
    }

    /// Returns what the Content Panel saved as this shows again, with its menu closed, as far
    /// as what is `still_there` lets it come back. A Session View whose Session the window no
    /// longer has, or that another restored Session View already shows, gives nothing, so that
    /// it is left out. An Empty Session View starts with an empty prompt.
    pub fn restored(self, still_there: &mut StillThere) -> Option<Content> {
        match self {
            Self::SessionsList => Some(Content::sessions_list()),
            Self::SessionView { session } => {
                let known = still_there.sessions.remove(&session);
                known.then(|| Content::view_of(session))
            }
            Self::EmptySessionView { place, connection } => {
                let connection = still_there.connection(connection);
                let mut prompt = Input::new(still_there.vim);
                prompt.offer(Arc::clone(&still_there.runnable));
                Some(Content::empty_view(place, connection, prompt))
            }
            Self::CodingDemo { path } => Some(Content::CodingDemo(Demo {
                path,
                ..Demo::default()
            })),
            Self::BuildInfo => Some(Content::build_info()),
            Self::MenuBar => Some(Content::menu_bar()),
        }
    }
}

/// Everything the file holds.
#[derive(Serialize, Deserialize)]
struct Contents<L> {
    /// The shape of the file, as [`VERSION`] says.
    version: u32,
    /// The saved Layout.
    layout: L,
}

/// The file a project's Layout is saved in, which is written only when the Layout differs from
/// what the file was last known to hold.
#[derive(Debug)]
pub struct LayoutFile {
    /// The data directory the file is in, which is made if it is missing.
    directory: PathBuf,
    /// The Layout the file holds, or that the window opened with, for which there is nothing to
    /// write. Missing until the window has opened.
    written: Option<Saved<SavedContent>>,
}

impl LayoutFile {
    /// Creates the file a project's Layout is saved in, in its data directory `directory`,
    /// without reading or writing it.
    pub fn in_directory(directory: &Path) -> Self {
        Self {
            directory: directory.to_owned(),
            written: None,
        }
    }

    /// Returns where the file is.
    pub fn path(&self) -> PathBuf {
        self.directory.join(FILE_NAME)
    }

    /// Returns the Layout the file holds, or nothing if the file is missing, cannot be read as
    /// a saved Layout, or has a version other than this build's.
    pub fn read(&self) -> Option<Saved<SavedContent>> {
        let text = fs::read_to_string(self.path()).ok()?;
        let contents: Contents<Saved<SavedContent>> = serde_json::from_str(&text).ok()?;
        (contents.version == VERSION).then_some(contents.layout)
    }

    /// Notes that there is nothing to write while the Layout stays `layout`, as when the window
    /// has just opened on it, whatever the file holds.
    pub fn settle(&mut self, layout: Saved<SavedContent>) {
        self.written = Some(layout);
    }

    /// Writes `layout` to the file, unless it is what the file was last known to hold.
    ///
    /// # Errors
    /// Fails if the file could not be written, which leaves it as it was, and tries again on
    /// the next call.
    pub fn save(&mut self, layout: Saved<SavedContent>) -> io::Result<()> {
        if self.written.as_ref() == Some(&layout) {
            return Ok(());
        }
        self.write(&layout)?;
        self.written = Some(layout);
        Ok(())
    }

    /// Writes `layout` in place of whatever the file holds, all at once: it goes to a new file
    /// beside it first, which then takes the file's name.
    fn write(&self, layout: &Saved<SavedContent>) -> io::Result<()> {
        fs::create_dir_all(&self.directory)?;
        let mut file = NamedTempFile::new_in(&self.directory)?;
        let contents = Contents {
            version: VERSION,
            layout,
        };
        serde_json::to_writer_pretty(&mut file, &contents)?;
        file.write_all(b"\n")?;
        file.as_file().sync_all()?;
        file.persist(self.path())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
