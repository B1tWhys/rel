//! The form a Layout takes to be saved between runs, and putting a Layout back together from it.
//!
//! What is saved is what the person arranged: the tree, each Panel's share of the room, which
//! Panel has focus, and which Content Panels had focus last, which decides the tab each Tab
//! Panel shows. Panels are saved without their [`PanelId`]s, and a restored Layout gives them
//! new ones. A Tab Panel waiting for a second child is saved as an ordinary Tab Panel, so it is
//! replaced by its child on restore like any other Tab Panel with one child. A Split Panel with
//! one child is saved and comes back as it was. What each Content Panel shows is saved in a form
//! the caller chooses, which is also where it decides which Content Panels still have something
//! to show.

use serde::{Deserialize, Serialize};

use super::tree::MIN_SHARE;
use super::{Axis, Kind, Layout, Node, Panel, PanelId};

/// A Layout as it is saved between runs, with what each Content Panel shows as `S`, the
/// caller's own saved form of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saved<S> {
    /// The Panel that holds every other. Missing for an empty Layout.
    root: Option<SavedPanel<S>>,
    /// The way from the outermost Panel down to the focused one: which child to take at each
    /// level, counting from 0. Empty when the outermost Panel has focus and no Panels inside it,
    /// or the Layout is empty.
    focus: Vec<usize>,
    /// Every Content Panel, starting with the one that had focus last, each by its place among
    /// the Content Panels in the order they are drawn, counting from 0.
    recency: Vec<usize>,
}

/// One Panel of a saved Layout, with every Panel inside it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SavedPanel<S> {
    /// How much room the Panel takes in a Split Panel, as a share of the sum over its siblings.
    share: f32,
    /// What the Panel shows or holds.
    node: SavedNode<S>,
}

/// What a Panel of a saved Layout is made of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SavedNode<S> {
    /// A Content Panel, showing this.
    Content(S),
    /// A Split Panel.
    Split {
        /// The line it places its children along.
        axis: Axis,
        /// The Panels inside it, from left to right or from top to bottom.
        children: Vec<SavedPanel<S>>,
    },
    /// A Tab Panel, with the Panels inside it in the order of their tabs.
    Tabs(Vec<SavedPanel<S>>),
}

impl<C> Panel<C> {
    /// Returns this Panel and every Panel inside it in their saved form, with `save` giving what
    /// each Content Panel shows.
    fn saved<S>(&self, save: &dyn Fn(&C) -> S) -> SavedPanel<S> {
        let all = |children: &[Self]| children.iter().map(|child| child.saved(save)).collect();
        let node = match &self.node {
            Node::Content(content) => SavedNode::Content(save(content)),
            Node::Children {
                kind: Kind::Split(axis),
                children,
            } => SavedNode::Split {
                axis: *axis,
                children: all(children),
            },
            Node::Children {
                kind: Kind::Tabs,
                children,
            } => SavedNode::Tabs(all(children)),
        };
        SavedPanel {
            share: self.share,
            node,
        }
    }
}

/// Returns what is left of `focus`, the way to the focused Panel from some Panel, once it goes
/// on into child number `index` of that Panel. Returns nothing if the way does not lead through
/// that child.
fn into_child(focus: Option<&[usize]>, index: usize) -> Option<&[usize]> {
    let (first, rest) = focus?.split_first()?;
    (*first == index).then_some(rest)
}

/// A Layout being put back together from its saved form, one Panel at a time.
struct Restoring<'r, S, C> {
    /// The Layout so far, which gives each Panel its new [`PanelId`].
    layout: Layout<C>,
    /// Makes what a Content Panel shows from its saved form, or gives nothing for a Content
    /// Panel that is to be left out.
    restore: &'r mut dyn FnMut(S) -> Option<C>,
    /// The new id of every saved Content Panel, in the order they are drawn, or nothing for one
    /// that was left out. The saved recency names Content Panels by their place in this order.
    leaves: Vec<Option<PanelId>>,
}

impl<S, C> Restoring<'_, S, C> {
    /// Returns the Panel that `saved` describes, with every Panel inside it, or nothing if it is
    /// a Content Panel that is left out. `focus` is the way from this Panel down to the focused
    /// one, if the focused Panel is in here, and the Panel it ends at takes focus. A share of
    /// zero or less is taken as a very small one.
    fn build(&mut self, saved: SavedPanel<S>, focus: Option<&[usize]>) -> Option<Panel<C>> {
        let id = self.layout.fresh_id();
        if focus.is_some_and(<[usize]>::is_empty) {
            self.layout.focused = Some(id);
        }
        let share = saved.share.max(MIN_SHARE);
        let (kind, children) = match saved.node {
            SavedNode::Content(content) => {
                let node = self.leaf(id, content)?;
                return Some(Panel { id, share, node });
            }
            SavedNode::Split { axis, children } => (Kind::Split(axis), children),
            SavedNode::Tabs(children) => (Kind::Tabs, children),
        };
        let built = children.into_iter().enumerate();
        let children = built
            .filter_map(|(index, child)| self.build(child, into_child(focus, index)))
            .collect();
        let node = Node::Children { kind, children };
        Some(Panel { id, share, node })
    }

    /// Returns what the Content Panel `id` is made of, showing what `content` restores to, or
    /// nothing if it is left out.
    fn leaf(&mut self, id: PanelId, content: S) -> Option<Node<C>> {
        let content = (self.restore)(content);
        self.leaves.push(content.is_some().then_some(id));
        content.map(Node::Content)
    }
}

impl<C> Layout<C> {
    /// Returns the Layout in the form it is saved in, with `save` giving what each Content Panel
    /// shows.
    pub fn saved<S>(&self, save: impl Fn(&C) -> S) -> Saved<S> {
        let Some(root) = &self.root else {
            return Saved {
                root: None,
                focus: Vec::new(),
                recency: Vec::new(),
            };
        };
        let leaves = root.leaves();
        let place = |id: &PanelId| leaves.iter().position(|leaf| leaf == id);
        Saved {
            root: Some(root.saved(&save)),
            focus: self
                .focused
                .and_then(|id| root.path_to(id))
                .unwrap_or_default(),
            recency: self.recency.iter().filter_map(place).collect(),
        }
    }

    /// Creates the Layout that `saved` describes, with `restore` making what each Content Panel
    /// shows from its saved form, and new [`PanelId`]s.
    ///
    /// A Content Panel that `restore` gives nothing for is left out, and the Layout is then put
    /// in order as after a close: a Split Panel or Tab Panel left with no children is dropped,
    /// and a Tab Panel left with a single child is replaced by it. A Split Panel left with a
    /// single child stays. A saved Layout that a person edited by hand is put in order the same
    /// way, and focus that leads nowhere goes to the Content Panel that had focus last.
    pub fn restored<S>(saved: Saved<S>, mut restore: impl FnMut(S) -> Option<C>) -> Self {
        let Saved {
            root,
            focus,
            recency,
        } = saved;
        let mut restoring = Restoring {
            layout: Self::new(),
            restore: &mut restore,
            leaves: Vec::new(),
        };
        let root = root.and_then(|root| restoring.build(root, Some(&focus)));
        let Restoring {
            mut layout, leaves, ..
        } = restoring;
        let named = recency.iter().filter_map(|place| *leaves.get(*place)?);
        for leaf in named.chain(leaves.iter().flatten().copied()) {
            if !layout.recency.contains(&leaf) {
                layout.recency.push(leaf);
            }
        }
        if focus.is_empty() {
            layout.focused = None;
        }
        layout.root = root;
        layout.tidy();
        layout
    }
}
