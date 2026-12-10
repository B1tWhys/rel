//! Moving focus between Panels, and the questions about which Panel had focus last that the
//! other operations ask.

use super::{Direction, Layout, Panel, PanelId};

/// Where a Panel's nearest neighbor in some direction is.
#[derive(Debug, Clone, Copy)]
pub(super) struct Crossing {
    /// The direction the neighbor is in.
    pub(super) direction: Direction,
    /// The Split Panel or Tab Panel in which the neighbor is found.
    pub(super) parent: PanelId,
    /// Which child of `parent` the neighbor is, counting from 0.
    pub(super) to: usize,
}

impl<C> Panel<C> {
    /// Returns which child comes next after child number `index` in `direction`, counting from
    /// 0. Returns nothing if the children are not placed along `direction`, or `index` is the
    /// last that way.
    pub(super) fn step(&self, index: usize, direction: Direction) -> Option<usize> {
        let along = self
            .kind()
            .is_some_and(|kind| kind.axis() == direction.axis());
        let next = if direction.forward() {
            index + 1
        } else {
            index.checked_sub(1)?
        };
        (along && next < self.children().len()).then_some(next)
    }
}

impl<C> Layout<C> {
    /// Gives focus to the Panel `id`, which also brings it on show if it is in a tab that is
    /// not. Does nothing if the Layout has no such Panel, or if `id` is the outermost Panel and
    /// has Panels inside it: focus never rests on the whole tree.
    pub fn focus(&mut self, id: PanelId) {
        let Some(panel) = self.panel(id) else {
            return;
        };
        if self.is_outermost(id) && !panel.children().is_empty() {
            return;
        }
        self.keep_fullscreen_with_focus(id);
        self.focused = Some(id);
        self.touch(id);
        self.tidy();
    }

    /// Notes that the Content Panel `id` is the one that had focus last, which puts it on show
    /// in every Tab Panel around it. Does nothing for any other Panel.
    pub(super) fn touch(&mut self, id: PanelId) {
        if let Some(at) = self.recency.iter().position(|leaf| *leaf == id) {
            self.recency.remove(at);
            self.recency.insert(0, id);
        }
    }

    /// Gives focus to the Panel directly around the focused one, so that the next operation acts
    /// on all of it. Does nothing at the outermost Panel, or where the next Panel around is the
    /// outermost one, since focus never rests on the whole tree.
    pub fn focus_parent(&mut self) {
        let parent = self.focused.and_then(|id| self.parent(id)).map(Panel::id);
        if let Some(parent) = parent {
            self.focus(parent);
        }
    }

    /// Gives focus to the Content Panel next to the focused Panel in `direction`. Where a Split
    /// Panel or Tab Panel is next, the Content Panel inside it that had focus last gets it. Does
    /// nothing if no Panel is that way.
    pub fn focus_toward(&mut self, direction: Direction) {
        let crossing = self.focused.and_then(|id| self.crossing(id, direction));
        let neighbor = crossing.and_then(|crossing| self.child(&crossing));
        if let Some(neighbor) = neighbor {
            self.focus(self.recent_leaf(neighbor));
        }
    }

    /// Finds the nearest neighbor of the Panel `id` in `direction`, looking first among the
    /// Panels beside it and then beside each Panel around it in turn.
    pub(super) fn crossing(&self, id: PanelId, direction: Direction) -> Option<Crossing> {
        let root = self.root.as_ref()?;
        let path = root.path_to(id)?;
        (0..path.len()).rev().find_map(|depth| {
            let parent = root.at(&path[..depth]);
            let from = path[depth];
            let to = parent.step(from, direction)?;
            Some(Crossing {
                direction,
                parent: parent.id,
                to,
            })
        })
    }

    /// Returns the neighbor that `crossing` leads to.
    pub(super) fn child(&self, crossing: &Crossing) -> Option<PanelId> {
        let children = self.panel(crossing.parent)?.children();
        children.get(crossing.to).map(Panel::id)
    }

    /// Returns the Content Panel that had focus last among those that are the Panel `id` or
    /// inside it. Returns `id` itself if there are none.
    pub(super) fn recent_leaf(&self, id: PanelId) -> PanelId {
        let leaves = self.panel(id).map_or_default(Panel::leaves);
        let recent = self.recency.iter().find(|leaf| leaves.contains(leaf));
        recent.copied().unwrap_or(id)
    }
}
