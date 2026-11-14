//! Moving the focused Panel through the tree, as i3's `move` does.

use super::focus::Crossing;
use super::tree::Slot;
use super::{Direction, Kind, Layout, Node, Panel, PanelId};

impl<C> Layout<C> {
    /// Moves the focused Panel, with everything inside it, one place in `direction`.
    ///
    /// Beside a Content Panel, the two change places. Beside a Split Panel or Tab Panel, it goes
    /// inside that Panel. At the end of the Panel around it, it leaves that Panel and lands
    /// beside it. With nothing at all that way, it takes the whole edge of the window. The
    /// outermost Panel does not move.
    pub fn move_toward(&mut self, direction: Direction) {
        let Some(id) = self.focused else {
            return;
        };
        let slot = match self.crossing(id, direction) {
            Some(crossing) => Some(self.across(id, &crossing)),
            None => self.edge(id, direction),
        };
        if let Some(slot) = slot {
            self.relocate(id, slot);
        }
        self.tidy();
    }

    /// Takes the Panel `id` from where it is and puts it at `slot`, which counts the children
    /// left once `id` is gone.
    fn relocate(&mut self, id: PanelId, slot: Slot) {
        if let Some(panel) = self.detach(id) {
            self.attach(slot, panel);
        }
    }

    /// Returns where the Panel `id` lands when it moves over `crossing`, which leads to its
    /// nearest neighbor.
    fn across(&self, id: PanelId, crossing: &Crossing) -> Slot {
        let Crossing {
            direction,
            parent,
            from,
            to,
        } = *crossing;
        if self.index_in(parent, id).is_none() {
            let index = from + usize::from(direction.forward());
            return Slot { parent, index };
        }
        match self.child(crossing).filter(|to| self.has_children(*to)) {
            Some(neighbor) => self.entrance(neighbor, direction),
            None => Slot { parent, index: to },
        }
    }

    /// Returns where a Panel lands when it moves into the Split Panel or Tab Panel `into` from
    /// the side opposite `direction`: first if that is the side it comes in by, and last
    /// otherwise.
    fn entrance(&self, into: PanelId, direction: Direction) -> Slot {
        let axis = self.panel(into).and_then(Panel::kind).map(Kind::axis);
        let first = axis == Some(direction.axis()) && direction.forward();
        let index = if first { 0 } else { usize::MAX };
        Slot {
            parent: into,
            index,
        }
    }

    /// Returns where the Panel `id` lands at the edge of the window in `direction`, when nothing
    /// is beside it that way. If the outermost Panel does not place its children along
    /// `direction`, a new Split Panel that does goes around it. The outermost Panel itself has
    /// nowhere to land.
    fn edge(&mut self, id: PanelId, direction: Direction) -> Option<Slot> {
        let root = self.root.as_ref().filter(|root| root.id != id)?;
        let along = root.kind().map(Kind::axis) == Some(direction.axis());
        let root = root.id;
        let parent = if along {
            root
        } else {
            self.wrap(root, Kind::Split(direction.axis()))?
        };
        let index = if direction.forward() { usize::MAX } else { 0 };
        Some(Slot { parent, index })
    }

    /// Returns whether the Panel `id` is a Split Panel or a Tab Panel, which another Panel can
    /// move into.
    fn has_children(&self, id: PanelId) -> bool {
        matches!(self.panel(id).map(Panel::node), Some(Node::Children { .. }))
    }
}
