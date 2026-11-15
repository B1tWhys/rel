# The GUI's Layout is an i3 tree of our own

The GUI window used to be a fixed sidebar beside one Session. It is now a Layout: a tree whose leaves are Content Panels and whose interior nodes are Split Panels and Tab Panels, which the person rearranges with i3's commands. We took the Panel Types and the dropdown that changes one from Blender, and the tree and its commands from i3, because the person already works in i3 and its rules for split, move and focus have their edge cases worked out. The TUI keeps its one Session on screen.

The tree and every operation on it live in a module of `crates/gui` that imports nothing from iced. The view reads the tree to draw it, and turns keys and clicks into operations on it. The operations have enough cases to need many unit tests, and tests that draw a window are slow to write and to run. The same tree is what the GUI saves, so a Rebuild relaunches into the Layout it left.

## Considered options

We rejected iced's `pane_grid`. It is a binary tree of splits that the widget owns, with no node that shows one child at a time and no way to focus an interior node. Tab Panels, a Split Panel with three children and "focus parent" would each have to be kept in a second structure beside it and reconciled with it. The cost of our own tree is that we draw the borders between Panels and handle dragging them ourselves.

We rejected following i3 where it keeps structure the person cannot see. i3 leaves a container with one child in place, which is the usual reason its tree is hard to follow. Here such a Panel is replaced by its child, except the one a split command has just made, which lasts until focus leaves it.

We rejected starting a Session whenever a Session View opens. A Session takes a worktree, so every Session View opened and closed unused would leave one behind, and the GUI would need to delete Sessions to clean up. A Session View can be an Empty Session View instead, and the GUI starts a Session only when the person submits a first prompt.

## Consequences

Whatever one Content Panel shows is either state of the Session, which every Panel showing that Session shares and which outlives them all, or state of the Panel, such as how far it is scrolled. Closing a Panel never changes a Session.

The Layout's keys use Option with the letters of the person's i3 configuration, and Option-Return opens an Empty Session View where i3 would open a terminal. ADR-0010 gives the GUI Command for its actions, and that still holds for actions on a Session. Closing the focused Panel is the exception. It is Command-W, as in other desktop apps, and also Option-Shift-Q. Archiving a Session has no key, so the person archives one from the bar's Session menu or with `/archive`. The Layout keys take Option because they must not collide with those, and they are taken before the prompt or nvim sees them, so those Option combinations can no longer be typed into a prompt.

iced tells widgets apart by their place in what `view` returns (ADR-0014). A Content Panel changes place whenever the Layout is rearranged, so each one needs an identity that moves with it, or its scroll position and prompt reset on every move.
