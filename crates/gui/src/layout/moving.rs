//! Moving the focused Panel through the tree, as i3's `move` does.

use super::focus::Crossing;
use super::tree::Slot;
use super::{Direction, Kind, Layout, Node, Panel, PanelId};

impl<C> Layout<C> {
    /// Moves the focused Panel, with everything inside it, one place in `direction`.
    ///
    /// Beside a Content Panel, the two change places. Beside a Split Panel or Tab Panel, it goes
    /// inside that Panel. At the end of the Panel around it, it leaves that Panel and becomes a
    /// child of the Panel around that one, next to the Panel it left, so each move takes it one
    /// level further out. At the end of the outermost Panel, it takes the whole edge of the
    /// window. The outermost Panel itself does not move.
    pub fn move_toward(&mut self, direction: Direction) {
        let Some(id) = self.focused else {
            return;
        };
        let Some(slot) = self.toward(id, direction) else {
            return;
        };
        self.relocate(id, slot);
        self.tidy();
    }

    /// Returns where the Panel `id` lands when it moves one place in `direction`, or nothing if
    /// it is the outermost Panel, which has nowhere to land.
    fn toward(&mut self, id: PanelId, direction: Direction) -> Option<Slot> {
        let parent = self.parent(id).map(Panel::id)?;
        let from = self.index_in(parent, id)?;
        if let Some(to) = self
            .panel(parent)
            .and_then(|panel| panel.step(from, direction))
        {
            let crossing = Crossing {
                direction,
                parent,
                to,
            };
            return Some(self.across(&crossing));
        }
        let Some(around) = self.parent(parent).map(Panel::id) else {
            return self.edge(id, direction);
        };
        let beside = self.index_in(around, parent)?;
        let index = beside + usize::from(direction.forward());
        Some(Slot {
            parent: around,
            index,
        })
    }

    /// Takes the Panel `id` from where it is and puts it at `slot`, which counts the children
    /// left once `id` is gone. A Panel that only changes places among its siblings keeps the
    /// share of the room it had, so swapping two siblings leaves both the sizes they had.
    fn relocate(&mut self, id: PanelId, slot: Slot) {
        let parent = self.parent(id).map(Panel::id);
        let Some(panel) = self.detach(id) else {
            return;
        };
        let share = panel.share();
        self.attach(slot, panel);
        if Some(slot.parent) == parent {
            self.set_share(id, share);
        }
    }

    /// Returns where the Panel lands when it moves over `crossing`, which leads to its neighbor
    /// in the same Panel.
    fn across(&self, crossing: &Crossing) -> Slot {
        let Crossing {
            direction,
            parent,
            to,
        } = *crossing;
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
