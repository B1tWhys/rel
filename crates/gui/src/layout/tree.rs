//! Finding Panels in the tree and taking it apart and putting it together, which the operations
//! in the neighboring modules are built from. Nothing here keeps the tree tidy or the focus
//! valid: an operation does that once, when it is done.

use std::mem;

use super::{Kind, Layout, Node, Panel, PanelId};

/// A place among the children of a Split Panel or a Tab Panel, for a Panel to be put in.
#[derive(Debug, Clone, Copy)]
pub(super) struct Slot {
    /// The Split Panel or Tab Panel whose child the Panel becomes.
    pub(super) parent: PanelId,
    /// Which child it becomes, counting from 0. Anything past the end means the last.
    pub(super) index: usize,
}

/// The least share of the room in a Split Panel that a Panel can have, which keeps every share
/// above zero.
pub(super) const MIN_SHARE: f32 = 0.01;

/// Returns the share that `panels` have on average, or 1 if there are none.
fn mean_share<C>(panels: &[Panel<C>]) -> f32 {
    let (sum, count) = panels.iter().fold((0.0, 0.0), |(sum, count), panel| {
        (sum + panel.share, count + 1.0)
    });
    if count > 0.0 { sum / count } else { 1.0 }
}

impl<C> Panel<C> {
    /// Returns how much room this Panel takes in a Split Panel, as a share of the sum over its
    /// siblings.
    pub(super) fn share(&self) -> f32 {
        self.share
    }

    /// Returns the Panels directly inside this one, which a Content Panel has none of.
    pub(super) fn children(&self) -> &[Self] {
        match &self.node {
            Node::Children { children, .. } => children,
            Node::Content(_) => &[],
        }
    }

    /// Returns the Panels directly inside this one, to add, remove or reorder them. A Content
    /// Panel gives nothing, since it can hold none.
    pub(super) fn children_mut(&mut self) -> Option<&mut Vec<Self>> {
        match &mut self.node {
            Node::Children { children, .. } => Some(children),
            Node::Content(_) => None,
        }
    }

    /// Returns whether this is a Split Panel or a Tab Panel, and which. A Content Panel is
    /// neither.
    pub(super) fn kind(&self) -> Option<Kind> {
        match &self.node {
            Node::Children { kind, .. } => Some(*kind),
            Node::Content(_) => None,
        }
    }

    /// Returns whether `id` is this Panel or a Panel anywhere inside it.
    pub(super) fn contains(&self, id: PanelId) -> bool {
        self.id == id || self.children().iter().any(|child| child.contains(id))
    }

    /// Returns every Content Panel that is this Panel or inside it, in the order they are drawn.
    pub(super) fn leaves(&self) -> Vec<PanelId> {
        match &self.node {
            Node::Content(_) => vec![self.id],
            Node::Children { children, .. } => children.iter().flat_map(Self::leaves).collect(),
        }
    }

    /// Returns everything shown by this Panel and the Panels inside it, in the order they are
    /// drawn, which is all that is left of a Panel once it is closed.
    pub(super) fn into_contents(self) -> Vec<C> {
        match self.node {
            Node::Content(content) => vec![content],
            Node::Children { children, .. } => {
                children.into_iter().flat_map(Self::into_contents).collect()
            }
        }
    }

    /// Returns the way from this Panel down to `id`: which child to take at each level, counting
    /// from 0. The way to this Panel itself is empty. Returns nothing if `id` is not in here.
    pub(super) fn path_to(&self, id: PanelId) -> Option<Vec<usize>> {
        if self.id == id {
            return Some(Vec::new());
        }
        self.children()
            .iter()
            .enumerate()
            .find_map(|(index, child)| {
                let mut path = child.path_to(id)?;
                path.insert(0, index);
                Some(path)
            })
    }

    /// Returns the Panel at the end of `path`, a way that [`Panel::path_to`] gave for this Panel.
    pub(super) fn at(&self, path: &[usize]) -> &Self {
        path.iter()
            .fold(self, |panel, index| &panel.children()[*index])
    }
}

impl<C> Layout<C> {
    /// Returns a number no Panel of this Layout has been told apart by.
    pub(super) fn fresh_id(&mut self) -> PanelId {
        let id = PanelId(self.next_id);
        self.next_id += 1;
        id
    }

    /// Returns the Panel `id`, or nothing if the Layout has none.
    pub(super) fn panel(&self, id: PanelId) -> Option<&Panel<C>> {
        let root = self.root.as_ref()?;
        Some(root.at(&root.path_to(id)?))
    }

    /// Returns the Panel `id` to change it, or nothing if the Layout has none.
    pub(super) fn panel_mut(&mut self, id: PanelId) -> Option<&mut Panel<C>> {
        let root = self.root.as_mut()?;
        let path = root.path_to(id)?;
        let mut panel = root;
        for index in path {
            panel = panel.children_mut()?.get_mut(index)?;
        }
        Some(panel)
    }

    /// Returns the Panel directly around `id`, or nothing if `id` is the outermost Panel or not
    /// in the Layout.
    pub(super) fn parent(&self, id: PanelId) -> Option<&Panel<C>> {
        let root = self.root.as_ref()?;
        let path = root.path_to(id)?;
        let (_, above) = path.split_last()?;
        Some(root.at(above))
    }

    /// Returns whether `id` is the outermost Panel, the one that holds every other.
    pub(super) fn is_outermost(&self, id: PanelId) -> bool {
        self.root.as_ref().is_some_and(|root| root.id == id)
    }

    /// Returns where `id` is among the Panels directly inside `parent`, counting from 0.
    pub(super) fn index_in(&self, parent: PanelId, id: PanelId) -> Option<usize> {
        let children = self.panel(parent)?.children();
        children.iter().position(|child| child.id == id)
    }

    /// Takes the Panel `id` out of the tree with everything inside it, leaving the Panel around
    /// it one child short.
    pub(super) fn detach(&mut self, id: PanelId) -> Option<Panel<C>> {
        let Some(parent) = self.parent(id).map(Panel::id) else {
            return self.root.take_if(|root| root.id == id);
        };
        let index = self.index_in(parent, id)?;
        Some(self.panel_mut(parent)?.children_mut()?.remove(index))
    }

    /// Puts `panel` into the tree at `slot`, with as much room as its new siblings have on
    /// average.
    pub(super) fn attach(&mut self, slot: Slot, mut panel: Panel<C>) {
        let children = self.panel_mut(slot.parent).and_then(Panel::children_mut);
        if let Some(children) = children {
            panel.share = mean_share(children);
            children.insert(slot.index.min(children.len()), panel);
        }
    }

    /// Gives the Panel `id` `share` of the room in the Split Panel around it, as a share of the
    /// sum over its siblings, which all start at 1. A share of zero or less is taken as a very
    /// small one.
    pub fn set_share(&mut self, id: PanelId, share: f32) {
        if let Some(panel) = self.panel_mut(id) {
            panel.share = share.max(MIN_SHARE);
        }
    }

    /// Puts a new Panel of `kind` around the Panel `id`, in its place and with its share of the
    /// room, and returns the new Panel. The Panel `id` keeps its identity and becomes the new
    /// one's only child.
    pub(super) fn wrap(&mut self, id: PanelId, kind: Kind) -> Option<PanelId> {
        let around = self.fresh_id();
        let panel = self.panel_mut(id)?;
        let children = Node::Children {
            kind,
            children: Vec::new(),
        };
        let inside = Panel {
            id: mem::replace(&mut panel.id, around),
            share: 1.0,
            node: mem::replace(&mut panel.node, children),
        };
        panel.children_mut()?.push(inside);
        Some(around)
    }

    /// Makes the Panel `id` a Split Panel or a Tab Panel as `kind` says, keeping its children. A
    /// Content Panel stays what it is.
    pub(super) fn set_kind(&mut self, id: PanelId, kind: Kind) {
        if let Some(Node::Children { kind: old, .. }) =
            self.panel_mut(id).map(|panel| &mut panel.node)
        {
            *old = kind;
        }
    }
}
