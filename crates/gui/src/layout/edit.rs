//! Opening and closing Panels, and changing how a Panel shows its children.

use super::reflow::Removal;
use super::tree::Slot;
use super::{Axis, Kind, Layout, Node, Panel, PanelId, Reflow};

impl<C> Layout<C> {
    /// Opens a Content Panel showing `content` as the next sibling of the Panel `beside`, or of
    /// the focused Panel if `beside` is missing or gone, and gives it focus. It takes as much
    /// room as the Panel it opens beside. It lands in
    /// whatever Panel is around `beside`: a new tab in a Tab Panel, a new column or row in a
    /// Split Panel. The first Panel of an empty Layout fills it.
    pub fn open(&mut self, content: C, beside: Option<PanelId>) -> PanelId {
        let id = self.fresh_id();
        let panel = Panel {
            id,
            share: 1.0,
            node: Node::Content(content),
        };
        let beside = beside
            .filter(|beside| self.panel(*beside).is_some())
            .or(self.focused);
        match beside {
            Some(beside) => self.put_beside(beside, panel),
            None => self.root = Some(panel),
        }
        self.recency.push(id);
        self.focus(id);
        id
    }

    /// Puts `panel` in as the next sibling of the Panel `beside`, with as much room as `beside`
    /// has. If `beside` is the outermost Panel, a horizontal Split Panel goes around the two.
    fn put_beside(&mut self, beside: PanelId, panel: Panel<C>) {
        let id = panel.id;
        let parent = self.parent(beside).map(Panel::id);
        let parent = parent.or_else(|| self.wrap(beside, Kind::Split(Axis::Horizontal)));
        let Some(parent) = parent else {
            return;
        };
        let index = self
            .index_in(parent, beside)
            .map_or(usize::MAX, |at| at + 1);
        self.attach(Slot { parent, index }, panel);
        let share = self.panel(beside).map_or(1.0, Panel::share);
        self.set_share(id, share);
    }

    /// Closes the Panel `id` with everything inside it, and returns what its Content Panels
    /// showed, in the order they were drawn. If focus was inside, it goes to the Content Panel
    /// that had it last among those left in the Panel around `id`, or else in the whole Layout,
    /// and that Content Panel comes on show. Returns nothing if the Layout has no such Panel.
    pub fn close(&mut self, id: PanelId) -> Vec<C> {
        self.close_with(id, None)
    }

    /// Closes the Panel `id` as [`Self::close`] does, then reflows the Split Panel around it if
    /// its children still have a choice of room, so a Panel with a preferred size does not grow
    /// past it because a sibling closed.
    pub fn close_in_room(&mut self, id: PanelId, reflow: Reflow<'_, C>) -> Vec<C> {
        self.close_with(id, Some(reflow))
    }

    /// Closes the Panel `id`, reflowing the Split Panel around it with `reflow` if it still has
    /// more than one child. The preference function says how large each Content Panel would like
    /// to be.
    fn close_with(&mut self, id: PanelId, reflow: Option<Reflow<'_, C>>) -> Vec<C> {
        let parent = self.parent(id).map(Panel::id);
        let removal = reflow.and_then(|reflow| {
            parent.map(|parent| Removal {
                parent,
                removed: id,
                reflow,
            })
        });
        let current = removal.and_then(|removal| self.lengths_before_removal(removal));
        let Some(panel) = self.detach(id) else {
            return Vec::new();
        };
        if self.focused.is_some_and(|focused| panel.contains(focused)) {
            let next = parent.map(|parent| self.recent_leaf(parent));
            self.focused = next;
            if let Some(next) = next {
                self.touch(next);
            }
        }
        if let Some(removal) = removal {
            self.reflow_after_removal(removal, current.as_deref().unwrap_or(&[]));
        }
        self.tidy();
        panel.into_contents()
    }

    /// Prepares the focused Panel to share its place with the next Panel opened beside it, along
    /// `axis`, as i3's `split` does. A Split Panel with that one child goes around it, and the
    /// person sees no change until the next Panel opens. The Split Panel stays until it is empty.
    pub fn split(&mut self, axis: Axis) {
        let around = self.focused.and_then(|id| self.parent(id));
        let alone = around
            .filter(|parent| parent.children().len() == 1)
            .map(Panel::id);
        self.give_kind(alone, Kind::Split(axis));
    }

    /// Makes the Panel around the focused Panel a Split Panel or a Tab Panel as `kind` says,
    /// keeping its children, as i3's `layout` does. If the focused Panel is the outermost, a
    /// Panel of `kind` goes around it; a Split Panel stays until it is empty, and a Tab Panel
    /// waits for a second child until focus leaves it.
    pub fn arrange(&mut self, kind: Kind) {
        let around = self.focused.and_then(|id| self.parent(id));
        self.give_kind(around.map(Panel::id), kind);
    }

    /// Turns the Panel around the focused Panel into a Split Panel along the other axis, as
    /// i3's `layout toggle split` does. A Tab Panel becomes a horizontal Split Panel.
    pub fn toggle_split(&mut self) {
        let around = self.focused.and_then(|id| self.parent(id));
        let axis = match around.and_then(Panel::kind) {
            Some(Kind::Split(axis)) => axis.other(),
            Some(Kind::Tabs) | None => Axis::Horizontal,
        };
        self.arrange(Kind::Split(axis));
    }

    /// Makes `around` a Panel of `kind`, or, if there is no `around`, puts a new Panel of `kind`
    /// around the focused Panel. A new Tab Panel waits for a second child until focus leaves it;
    /// a new Split Panel stays until it is empty.
    fn give_kind(&mut self, around: Option<PanelId>, kind: Kind) {
        if let Some(around) = around {
            self.set_kind(around, kind);
        } else {
            let around = self.focused.and_then(|id| self.wrap(id, kind));
            if kind == Kind::Tabs {
                self.waiting = around;
            }
        }
        self.tidy();
    }
}
