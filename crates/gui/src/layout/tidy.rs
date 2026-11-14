//! Putting the Layout back in order after an operation, so that the tree the person sees is the
//! tree there is. Every operation that changes the tree or the focus ends by calling
//! [`Layout::tidy`], and none of them keeps the rules itself.

use super::{Layout, Node, Panel, PanelId};

impl<C> Panel<C> {
    /// Returns this Panel without the Split Panels and Tab Panels the person cannot see: those
    /// with no children are gone, and those with one child are replaced by it, except the Panel
    /// `waiting`. The child takes over the share of the room that the Panel it replaces had.
    /// Returns nothing if no Content Panel is left.
    fn tidied(self, waiting: Option<PanelId>) -> Option<Self> {
        let Node::Children { kind, children } = self.node else {
            return Some(self);
        };
        let mut children: Vec<Self> = children
            .into_iter()
            .filter_map(|child| child.tidied(waiting))
            .collect();
        match children.len() {
            0 => None,
            1 if waiting != Some(self.id) => children.pop().map(|child| Self {
                share: self.share,
                ..child
            }),
            _ => Some(Self {
                id: self.id,
                share: self.share,
                node: Node::Children { kind, children },
            }),
        }
    }
}

impl<C> Layout<C> {
    /// Restores what every operation may count on: no Split Panel or Tab Panel is empty or has
    /// a single child unless it is waiting for a second, only existing Content Panels are
    /// remembered as having had focus, and a Layout with any Panel has a focused one.
    pub(super) fn tidy(&mut self) {
        self.stop_waiting();
        let waiting = self.waiting;
        self.root = self.root.take().and_then(|root| root.tidied(waiting));
        let leaves = self.root.as_ref().map_or_default(Panel::leaves);
        self.recency.retain(|id| leaves.contains(id));
        if self.focused.is_none_or(|id| self.panel(id).is_none()) {
            self.focused = self.recency.first().copied();
        }
    }

    /// Forgets the Panel waiting for a second child once it has one, or once focus has left it.
    fn stop_waiting(&mut self) {
        let focused = self.focused;
        let still = self
            .waiting
            .and_then(|id| self.panel(id))
            .is_some_and(|panel| {
                panel.children().len() == 1 && focused.is_some_and(|id| panel.contains(id))
            });
        if !still {
            self.waiting = None;
        }
    }
}
