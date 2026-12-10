//! Expanding the focused Panel to fill the window and putting it back, as i3's `fullscreen
//! toggle` does.
//!
//! Full-screen changes only how the Layout is placed. The Panel keeps its place in the tree, its
//! share of the room and its focus, so that ending full-screen restores the Layout exactly as it
//! was. Focus leaving the full-screen Panel ends it, because what the person sees would otherwise
//! no longer be what has focus.

use super::{Layout, PanelId};

impl<C> Layout<C> {
    /// Makes the focused Panel fill the window, or puts it back if it already does. Does nothing
    /// while the Layout is empty.
    pub fn toggle_fullscreen(&mut self) {
        let Some(focused) = self.focused else {
            return;
        };
        if self.fullscreen == Some(focused) {
            self.fullscreen = None;
        } else {
            self.fullscreen = Some(focused);
        }
    }

    /// Ends full-screen if focus has left the full-screen Panel, so that what is drawn is always
    /// where focus is.
    pub(super) fn keep_fullscreen_with_focus(&mut self, focused: PanelId) {
        let Some(fullscreen) = self.fullscreen else {
            return;
        };
        let inside = self
            .panel(fullscreen)
            .is_some_and(|panel| panel.contains(focused));
        if !inside {
            self.fullscreen = None;
        }
    }
}
