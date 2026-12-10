//! Moving the focused Panel through the tree, as i3's `move` does.

use super::focus::Crossing;
use super::reflow::Removal;
use super::tree::Slot;
use super::{Direction, Kind, Layout, Node, Panel, PanelId, Reflow};

impl<C> Layout<C> {
    /// Moves the focused Panel, with everything inside it, one place in `direction`.
    ///
    /// Beside a Content Panel, the two change places. Beside a Split Panel or Tab Panel, it goes
    /// inside that Panel. At the end of the Panel around it, it leaves that Panel and becomes a
    /// child of the Panel around that one, next to the Panel it left, so each move takes it one
    /// level further out. At the end of the outermost Panel, a new Split Panel along `direction`
    /// goes around it, and the moving Panel lands beside it at the edge of the window. The
    /// outermost Panel itself does not move.
    pub fn move_toward(&mut self, direction: Direction) {
        self.move_toward_with(direction, None);
    }

    /// Moves the focused Panel as [`Self::move_toward`] does, then reflows the Split Panels it
    /// left and joined, so Panels with preferred sizes keep them through the move.
    pub fn move_toward_in_room(&mut self, direction: Direction, reflow: Reflow<'_, C>) {
        self.move_toward_with(direction, Some(reflow));
    }

    /// Moves the focused Panel, and reflows the Split Panels it left and joined if `reflow` gives
    /// a room and the preferences of the Content Panels.
    fn move_toward_with(&mut self, direction: Direction, reflow: Option<Reflow<'_, C>>) {
        let Some(id) = self.focused else {
            return;
        };
        let source = self.parent(id).map(Panel::id);
        let Some(slot) = self.toward(id, direction) else {
            return;
        };
        let destination = slot.parent;
        let same_parent = source == Some(destination);
        let source_removal = if same_parent {
            None
        } else {
            reflow.and_then(|reflow| {
                source.map(|source| Removal {
                    parent: source,
                    removed: id,
                    reflow,
                })
            })
        };
        let source_lengths =
            source_removal.and_then(|removal| self.lengths_before_removal(removal));
        self.relocate(id, slot);
        if let Some(reflow) = reflow {
            if let Some(removal) = source_removal {
                self.reflow_after_removal(removal, source_lengths.as_deref().unwrap_or(&[]));
            }
            self.reflow_split(destination, reflow);
        }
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
    /// is beside it that way. A new Split Panel along `direction` goes around the outermost
    /// Panel, and `id` lands at the edge of it, beside the Panel it left. The outermost Panel
    /// itself has nowhere to land.
    fn edge(&mut self, id: PanelId, direction: Direction) -> Option<Slot> {
        let root = self.root.as_ref().filter(|root| root.id != id)?.id;
        let parent = self.wrap(root, Kind::Split(direction.axis()))?;
        let index = if direction.forward() { usize::MAX } else { 0 };
        Some(Slot { parent, index })
    }

    /// Returns whether the Panel `id` is a Split Panel or a Tab Panel, which another Panel can
    /// move into.
    fn has_children(&self, id: PanelId) -> bool {
        matches!(self.panel(id).map(Panel::node), Some(Node::Children { .. }))
    }
}
