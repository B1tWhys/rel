//! The questions a Tab Panel's tab bar asks of the tree: which Tab Panels there are, and for
//! each tab, which child it stands for and what is inside that child. Naming a tab after what
//! its Content Panels show is the window's job, since only the window knows what they show.

use super::{Kind, Layout, Panel, PanelId};

/// One tab of a Tab Panel, standing for one of its children.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tab {
    /// The child the tab stands for: a Content Panel, or a Split Panel or Tab Panel.
    pub child: PanelId,
    /// The Content Panel that had focus last among those that are the child or inside it,
    /// which a click on the tab gives focus to and which the tab is named after.
    pub recent: PanelId,
    /// Every Content Panel that is the child or inside it, in the order they are drawn,
    /// `recent` included.
    pub contents: Vec<PanelId>,
    /// Whether the child is the one the Tab Panel shows.
    pub shown: bool,
}

impl<C> Panel<C> {
    /// Returns every Tab Panel that is this Panel or inside it, each before the Panels inside
    /// it.
    fn tab_panels(&self) -> Vec<PanelId> {
        let own = (self.kind() == Some(Kind::Tabs)).then_some(self.id);
        let inside = self.children().iter().flat_map(Self::tab_panels);
        own.into_iter().chain(inside).collect()
    }
}

impl<C> Layout<C> {
    /// Returns every Tab Panel of the Layout, including those in tabs that are not on show,
    /// each before the Panels inside it.
    #[must_use]
    pub fn tab_panels(&self) -> Vec<PanelId> {
        self.root.as_ref().map_or_default(Panel::tab_panels)
    }

    /// Returns the tabs of the Tab Panel `id`, one for each child in order. Returns none if `id`
    /// is no Tab Panel of this Layout.
    #[must_use]
    pub fn tabs(&self, id: PanelId) -> Vec<Tab> {
        let panel = self
            .panel(id)
            .filter(|panel| panel.kind() == Some(Kind::Tabs));
        let shown = self.shown_child(id);
        let children = panel.map_or_default(Panel::children).iter();
        let tab = |(index, child): (usize, &Panel<C>)| Tab {
            child: child.id,
            recent: self.recent_leaf(child.id),
            contents: child.leaves(),
            shown: shown == Some(index),
        };
        children.enumerate().map(tab).collect()
    }
}
