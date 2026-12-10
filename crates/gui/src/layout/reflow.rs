//! Giving the children of a Split Panel the room their Panel Types prefer, when the children
//! change. The window calls this after opening, closing or moving a Content Panel in a Split
//! Panel.
//!
//! Opening a Panel reflows the Split from scratch: the new Panel and any other Panel with a
//! preferred length take that length where the room allows, and the Panels without one share
//! what is left by their shares.
//!
//! Closing a Panel is different: a Panel already on screen never gets smaller because a sibling
//! closed. Each remaining Panel keeps the room it had, preferred Panels may grow up to their
//! preferred length, and the room the closed Panel left goes to the Panels without a preference.

use super::resize::MIN_LENGTH;
use super::{Axis, Layout, Panel, PanelId, Reflow};

/// A child about to leave its Split Panel, and how to reflow the Panels that stay behind.
pub(super) struct Removal<'a, C> {
    /// The Split Panel the child leaves.
    pub(super) parent: PanelId,
    /// The child that leaves.
    pub(super) removed: PanelId,
    /// The room the Split Panel fills and how to ask each remaining Panel its preferred size.
    pub(super) reflow: Reflow<'a, C>,
}

impl<C> Copy for Removal<'_, C> {}

impl<C> Clone for Removal<'_, C> {
    fn clone(&self) -> Self {
        *self
    }
}

/// The children of a Split Panel, as reflow works from them.
#[derive(Clone, Copy)]
struct Children<'a> {
    /// How much room each child takes, as a share of the sum over its siblings.
    shares: &'a [f32],
    /// How long each child would like to be along the Split's axis, in logical pixels. Missing
    /// means no preference.
    preferences: &'a [Option<f32>],
}

/// The bounds each child starts from and may grow to, and the shares that divide what is left.
#[derive(Clone, Copy)]
struct Bounds<'a> {
    /// How much room each child takes, as a share of the sum over its siblings.
    shares: &'a [f32],
    /// The least room each child can have, in logical pixels.
    floors: &'a [f32],
    /// How much more each child may take beyond its floor, in logical pixels. [`f32::INFINITY`]
    /// means no bound.
    capacities: &'a [f32],
}

/// The working state of an allocation: the extras given so far and the bounds that guide them.
struct Working<'a> {
    /// How much more than its floor each child has been given so far.
    extras: &'a mut [f32],
    /// How much room each child takes, as a share of the sum over its siblings.
    shares: &'a [f32],
    /// How much more each child may take beyond its floor. [`f32::INFINITY`] means no bound.
    capacities: &'a [f32],
}

impl<C> Layout<C> {
    /// Reflows the Split Panel directly around `id`, if there is one with a choice of children,
    /// so that every Content Panel in it that has a preferred size along the Split's axis takes
    /// that size where the room allows. Does nothing if `id` is not in a Split Panel, is its only
    /// child, or the Split Panel is not on show.
    pub fn reflow_around(&mut self, id: PanelId, reflow: Reflow<'_, C>) {
        let Some(parent) = self.parent(id).map(Panel::id) else {
            return;
        };
        self.reflow_split(parent, reflow);
    }

    /// Reflows the Split Panel `parent` as it is after a Panel was opened or joined it, as
    /// [`Self::reflow_around`] describes.
    pub(super) fn reflow_split(&mut self, parent: PanelId, reflow: Reflow<'_, C>) {
        let Some((axis, available)) = self.split_room(parent, reflow.room) else {
            return;
        };
        let Some(children) = self.panel(parent).map(Panel::children) else {
            return;
        };
        if children.len() < 2 {
            return;
        }
        let ids: Vec<PanelId> = children.iter().map(Panel::id).collect();
        let shares: Vec<f32> = children.iter().map(Panel::share).collect();
        let preferences: Vec<Option<f32>> = ids
            .iter()
            .map(|id| {
                let content = self.content(*id)?;
                (reflow.preference)(content).along(axis)
            })
            .collect();
        if preferences.iter().all(Option::is_none) {
            return;
        }
        let Some(lengths) = reflowed_lengths(
            Children {
                shares: &shares,
                preferences: &preferences,
            },
            available,
        ) else {
            return;
        };
        self.set_shares(&ids, &lengths);
    }

    /// Returns the length of each child of the Split Panel that `removal` describes except the
    /// one leaving it, as it is before the leaving, along the Split's axis. The caller keeps this
    /// to reflow the Split after the removal without shrinking any Panel that stayed.
    pub(super) fn lengths_before_removal(
        &self,
        removal: Removal<'_, C>,
    ) -> Option<Vec<(PanelId, f32)>> {
        let (axis, _) = self.split_room(removal.parent, removal.reflow.room)?;
        let placed = self.placer(removal.reflow.room).placed;
        let children = self.panel(removal.parent)?.children();
        let mut lengths = Vec::new();
        for child in children {
            if child.id() == removal.removed {
                continue;
            }
            let rect = placed.iter().find(|placed| placed.id == child.id())?.rect;
            let length = match axis {
                Axis::Horizontal => rect.size.width,
                Axis::Vertical => rect.size.height,
            };
            lengths.push((child.id(), length));
        }
        Some(lengths)
    }

    /// Reflows the Split Panel that `removal` describes after its child left, so no Panel that
    /// stayed shrinks. `current` gives the length each remaining child had before the removal, as
    /// [`Self::lengths_before_removal`] returns it.
    pub(super) fn reflow_after_removal(
        &mut self,
        removal: Removal<'_, C>,
        current: &[(PanelId, f32)],
    ) {
        let Some((axis, available)) = self.split_room(removal.parent, removal.reflow.room) else {
            return;
        };
        let Some(children) = self.panel(removal.parent).map(Panel::children) else {
            return;
        };
        if children.len() < 2 {
            return;
        }
        let ids: Vec<PanelId> = children.iter().map(Panel::id).collect();
        let shares: Vec<f32> = children.iter().map(Panel::share).collect();
        let preferences: Vec<Option<f32>> = ids
            .iter()
            .map(|id| {
                let content = self.content(*id)?;
                (removal.reflow.preference)(content).along(axis)
            })
            .collect();
        if preferences.iter().all(Option::is_none) {
            return;
        }
        let lengths: Vec<f32> = ids
            .iter()
            .map(|id| {
                current
                    .iter()
                    .find(|(kept, _)| kept == id)
                    .map_or(MIN_LENGTH, |(_, length)| *length)
            })
            .collect();
        let Some(lengths) = reflowed_lengths_after_removal(
            Children {
                shares: &shares,
                preferences: &preferences,
            },
            &lengths,
            available,
        ) else {
            return;
        };
        self.set_shares(&ids, &lengths);
    }

    /// Gives each Panel in `ids` its length in `lengths`, which are shares of the Split's room.
    fn set_shares(&mut self, ids: &[PanelId], lengths: &[f32]) {
        for (id, length) in ids.iter().zip(lengths) {
            self.set_share(*id, *length);
        }
    }
}

/// Returns the lengths `children` should have along a Split's axis, in logical pixels, or nothing
/// if the room cannot hold every child's floor. The room `available` is already clear of gaps.
fn reflowed_lengths(children: Children<'_>, available: f32) -> Option<Vec<f32>> {
    let Children {
        shares,
        preferences,
    } = children;
    let floors: Vec<f32> = preferences
        .iter()
        .map(|preferred| match preferred {
            Some(preferred) => preferred.clamp(0.0, MIN_LENGTH),
            None => MIN_LENGTH,
        })
        .collect();
    let capacities: Vec<f32> = preferences
        .iter()
        .zip(&floors)
        .map(|(preferred, floor)| match preferred {
            Some(preferred) => (preferred.max(0.0) - floor).max(0.0),
            None => f32::INFINITY,
        })
        .collect();
    allocate(
        Bounds {
            shares,
            floors: &floors,
            capacities: &capacities,
        },
        available,
    )
}

/// Returns the lengths `children` should have along a Split's axis after a sibling left, or
/// nothing if the room cannot hold every child's floor. `current` gives the length each child had
/// before the sibling left, and no child gets less.
fn reflowed_lengths_after_removal(
    children: Children<'_>,
    current: &[f32],
    available: f32,
) -> Option<Vec<f32>> {
    let Children {
        shares,
        preferences,
    } = children;
    let floors: Vec<f32> = preferences
        .iter()
        .zip(current)
        .map(|(preferred, current)| match preferred {
            Some(_) => (*current).max(0.0),
            None => (*current).max(MIN_LENGTH),
        })
        .collect();
    let capacities: Vec<f32> = preferences
        .iter()
        .zip(&floors)
        .map(|(preferred, floor)| match preferred {
            Some(preferred) => (preferred.max(0.0) - floor).max(0.0),
            None => f32::INFINITY,
        })
        .collect();
    allocate(
        Bounds {
            shares,
            floors: &floors,
            capacities: &capacities,
        },
        available,
    )
}

/// Returns lengths that sum to `available`, starting from `bounds`' floors and sharing what is
/// left first to children with a finite capacity up to that capacity, then to the other children
/// by their shares. Returns nothing if `available` cannot hold the floors.
fn allocate(bounds: Bounds<'_>, available: f32) -> Option<Vec<f32>> {
    let Bounds {
        shares,
        floors,
        capacities,
    } = bounds;
    let (mut extras, remaining) = base_extras(floors, available)?;
    let preferred = finite_indices(capacities);
    {
        let mut working = Working {
            extras: &mut extras,
            shares,
            capacities,
        };
        let remaining = give_preferred(&mut working, &preferred, remaining);
        give_rest(&mut working, remaining);
    }
    Some(
        floors
            .iter()
            .zip(extras)
            .map(|(floor, extra)| floor + extra)
            .collect(),
    )
}

/// Returns the zero extras every child starts with and the room left above the floors, or
/// nothing if the room cannot hold the floors.
fn base_extras(floors: &[f32], available: f32) -> Option<(Vec<f32>, f32)> {
    let floor_sum: f32 = floors.iter().sum();
    if available < floor_sum {
        return None;
    }
    Some((vec![0.0; floors.len()], available - floor_sum))
}

/// Returns the indices of `values` that are finite.
fn finite_indices(values: &[f32]) -> Vec<usize> {
    let mut indices = Vec::new();
    for (index, value) in values.iter().enumerate() {
        if value.is_finite() {
            indices.push(index);
        }
    }
    indices
}

/// Returns the indices of `values` that are infinite.
fn infinite_indices(values: &[f32]) -> Vec<usize> {
    let mut indices = Vec::new();
    for (index, value) in values.iter().enumerate() {
        if value.is_infinite() {
            indices.push(index);
        }
    }
    indices
}

/// Gives the children at `indices` as much of `remaining` as their capacities allow, in
/// proportion to those capacities, and returns what is left.
fn give_preferred(working: &mut Working<'_>, indices: &[usize], remaining: f32) -> f32 {
    if indices.is_empty() {
        return remaining;
    }
    let caps: Vec<f32> = indices
        .iter()
        .map(|index| working.capacities[*index])
        .collect();
    let total_cap: f32 = caps.iter().sum();
    let take = remaining.min(total_cap);
    let given = proportional(&caps, take);
    for (index, extra) in indices.iter().zip(given) {
        working.extras[*index] += extra;
    }
    remaining - take
}

/// Gives what is left of the room to the children without a preference, by their shares, or to
/// every child if there is none without a preference.
fn give_rest(working: &mut Working<'_>, remaining: f32) {
    if remaining <= 0.0 {
        return;
    }
    let mut targets = infinite_indices(working.capacities);
    if targets.is_empty() {
        targets = (0..working.shares.len()).collect();
    }
    let weights: Vec<f32> = targets.iter().map(|index| working.shares[*index]).collect();
    let given = proportional(&weights, remaining);
    for (index, extra) in targets.iter().zip(given) {
        working.extras[*index] += extra;
    }
}

/// Returns how `amount` is shared among children with `weights`, in proportion to them.
fn proportional(weights: &[f32], amount: f32) -> Vec<f32> {
    let total: f32 = weights.iter().sum();
    if total == 0.0 {
        return vec![0.0; weights.len()];
    }
    weights
        .iter()
        .map(|weight| amount * weight / total)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns the children of a Split Panel with `shares` and `preferences`.
    fn children<'a>(shares: &'a [f32], preferences: &'a [Option<f32>]) -> Children<'a> {
        Children {
            shares,
            preferences,
        }
    }

    #[test]
    fn a_preferred_panel_takes_its_length_and_the_rest_is_shared() {
        let shares = [1.0, 1.0];
        let preferences = [Some(260.0), None];
        assert_eq!(
            reflowed_lengths(children(&shares, &preferences), 990.0),
            Some(vec![260.0, 730.0])
        );
    }

    #[test]
    fn a_small_preference_is_not_raised_to_the_drag_minimum() {
        let shares = [1.0, 1.0];
        let preferences = [Some(30.0), None];
        assert_eq!(
            reflowed_lengths(children(&shares, &preferences), 200.0),
            Some(vec![30.0, 170.0])
        );
    }

    #[test]
    fn siblings_keep_the_least_room_when_the_preference_cannot_all_fit() {
        let shares = [1.0, 1.0];
        let preferences = [Some(260.0), None];
        assert_eq!(
            reflowed_lengths(children(&shares, &preferences), 140.0),
            Some(vec![92.0, 48.0])
        );
    }

    #[test]
    fn too_little_room_leaves_the_shares_alone() {
        let shares = [1.0, 1.0];
        let preferences = [Some(30.0), None];
        assert_eq!(
            reflowed_lengths(children(&shares, &preferences), 40.0),
            None
        );
    }

    #[test]
    fn a_room_that_exactly_holds_the_floors_is_enough() {
        let shares = [1.0, 1.0];
        let preferences = [Some(30.0), None];
        assert_eq!(
            reflowed_lengths(children(&shares, &preferences), 78.0),
            Some(vec![30.0, 48.0])
        );
    }

    #[test]
    fn preferred_children_take_their_preferences_when_there_is_room() {
        let shares = [1.0, 1.0];
        let preferences = [Some(100.0), Some(200.0)];
        assert_eq!(
            reflowed_lengths(children(&shares, &preferences), 300.0),
            Some(vec![100.0, 200.0])
        );
    }

    #[test]
    fn preferred_children_share_a_shortfall_in_proportion_to_their_preferences() {
        let shares = [1.0, 1.0];
        let preferences = [Some(100.0), Some(200.0)];
        let lengths = reflowed_lengths(children(&shares, &preferences), 200.0).unwrap();
        assert!((lengths[0] - (48.0 + 104.0 * 52.0 / 204.0)).abs() < 0.001);
        assert!((lengths[1] - (48.0 + 104.0 * 152.0 / 204.0)).abs() < 0.001);
    }

    #[test]
    fn preferred_children_share_leftover_when_all_have_preferences() {
        let shares = [1.0, 1.0];
        let preferences = [Some(100.0), Some(100.0)];
        assert_eq!(
            reflowed_lengths(children(&shares, &preferences), 400.0),
            Some(vec![200.0, 200.0])
        );
    }

    #[test]
    fn a_panel_that_was_wider_than_its_preference_keeps_its_room_after_a_close() {
        let shares = [1.0, 1.0];
        let preferences = [Some(260.0), None];
        assert_eq!(
            reflowed_lengths_after_removal(
                children(&shares, &preferences),
                &[400.0, 590.0],
                1400.0
            ),
            Some(vec![400.0, 1000.0])
        );
    }
}
