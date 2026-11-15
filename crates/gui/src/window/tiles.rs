//! The widget that draws a Layout: every Content Panel and every Tab Panel's tab bar, each in the
//! room the Layout gives it.
//!
//! iced tells widgets apart by their place among their siblings, and forgets what a widget
//! remembers, such as how far it is scrolled, once it moves (ADR-0014). A Content Panel moves
//! whenever the Layout is rearranged (ADR-0020), and a tab bar comes and goes with its Tab Panel.
//! So this widget holds the Content Panels and the tab bars side by side, whatever the shape of
//! the Layout, and tells each apart by the [`PanelId`] of the Panel it belongs to. No two Panels
//! share an id, so adding or removing a tab bar never touches what a Content Panel remembers.
//!
//! The widget also lets the person drag the border between two Panels of a Split Panel. A press
//! on a border, and every mouse event after it until the release, goes to the border alone, so
//! no Content Panel hears of it.

use iced::advanced::Renderer as _;
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, overlay, renderer};
use iced::{Color, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme, Vector};

use crate::layout::{self as panels, Axis, Border, PanelId, Placed, Rect};

/// Every Content Panel and tab bar of a Layout, drawn where the Layout puts it.
pub struct Tiles<'a, Message> {
    /// The Panels that `panels` belong to, in their order: a Content Panel, or the Tab Panel of
    /// a tab bar.
    ids: Vec<PanelId>,
    /// What each Content Panel or tab bar draws.
    panels: Vec<Element<'a, Message>>,
    /// Returns where each Content Panel and tab bar on show goes when the Layout fills the
    /// given area.
    place: Box<dyn Fn(Rect) -> Vec<Placed> + 'a>,
    /// Returns the rectangle whose edge the outline of the focused Panel is drawn along when
    /// the Layout fills the given area, if there is a Panel to outline. Missing until
    /// [`Tiles::outlined`] gives one.
    outline: Option<Box<dyn Fn(Rect) -> Option<Rect> + 'a>>,
    /// How the person drags the borders between Panels. Missing until [`Tiles::resizable`]
    /// gives it, and until then no border can be dragged.
    resizing: Option<Resizing<'a, Message>>,
    /// Returns the message that says the person let go of the border they were dragging.
    /// Missing until [`Tiles::on_release`] gives it, and until then letting go says nothing.
    released: Option<Box<dyn Fn() -> Message + 'a>>,
}

/// How thick the outline of the focused Panel is, in logical pixels. The window places the
/// outline this far outside the Panel, so its inner edge sits on the Panel's edge.
pub(super) const OUTLINE_WIDTH: f32 = 1.0;

/// How round the corners of the outline of the focused Panel are, in logical pixels. The outline
/// is [`OUTLINE_WIDTH`] thick and sits outside the Panel, so its corners are that much rounder
/// than the Panel's.
const OUTLINE_RADIUS: f32 = crate::theme::CORNER_RADIUS + OUTLINE_WIDTH;

/// How the person drags the borders between Panels, as [`Tiles::resizable`] describes it.
struct Resizing<'a, Message> {
    /// Returns the border under the given point when the Layout fills the given area, grabbed
    /// there.
    find: Box<dyn Fn(Rect, panels::Point) -> Option<Border> + 'a>,
    /// Returns the message that moves the grabbed border with the pointer, now at the given
    /// point.
    drag: Box<dyn Fn(Border, panels::Point) -> Message + 'a>,
}

/// What a mouse event can do to the borders between Panels, measured in logical pixels from the
/// top left corner of the widget.
#[derive(Debug, Clone, Copy)]
enum Pointer {
    /// The left button went down over the widget.
    Pressed {
        /// Where the pointer is.
        at: panels::Point,
        /// The area the Layout fills.
        area: Rect,
    },
    /// The pointer moved here, which may be outside the widget.
    Moved(panels::Point),
    /// The left button came up, wherever the pointer is.
    Released,
}

/// What the widget does with a mouse event, as the border the person may be dragging decides.
enum Grip<Message> {
    /// The event has nothing to do with a border, so it goes on to the Content Panels.
    Untouched,
    /// The event grabbed a border, and goes no further.
    Held,
    /// The event dragged a border, so the widget publishes this message, and the event goes no
    /// further.
    Dragged(Message),
    /// The event let go of a border, so the widget says so if it was asked to, and the event
    /// goes no further.
    LetGo,
}

impl<Message> Resizing<'_, Message> {
    /// Returns what `pointer` does, given `grabbed`, the border the person is dragging if any,
    /// and changes `grabbed` to the border the person drags after it. A press grabs the border
    /// under the pointer, if there is one, and a release lets go of any border.
    fn grip(&self, grabbed: &mut Option<Border>, pointer: Pointer) -> Grip<Message> {
        match (pointer, *grabbed) {
            (Pointer::Pressed { at, area }, None) => {
                *grabbed = (self.find)(area, at);
                grabbed.map_or(Grip::Untouched, |_| Grip::Held)
            }
            (Pointer::Moved(to), Some(border)) => Grip::Dragged((self.drag)(border, to)),
            (Pointer::Released, Some(_)) => {
                *grabbed = None;
                Grip::LetGo
            }
            _ => Grip::Untouched,
        }
    }
}

/// Returns what `event` can do to the borders between Panels of the widget laid out at
/// `bounds`, with the pointer at `cursor`. Returns nothing for anything but a press, move or
/// release of the mouse, and for a press outside the widget.
fn pointer(event: &Event, cursor: mouse::Cursor, bounds: Rectangle) -> Option<Pointer> {
    let Event::Mouse(event) = event else {
        return None;
    };
    match event {
        mouse::Event::ButtonPressed(mouse::Button::Left) => Some(Pointer::Pressed {
            at: point(cursor.position_in(bounds)?),
            area: area(bounds),
        }),
        mouse::Event::CursorMoved { position } => Some(Pointer::Moved(point(Point::new(
            position.x - bounds.x,
            position.y - bounds.y,
        )))),
        mouse::Event::ButtonReleased(mouse::Button::Left) => Some(Pointer::Released),
        _ => None,
    }
}

/// Returns `at`, a point measured from the top left corner of the widget, as the Layout
/// measures it.
fn point(at: Point) -> panels::Point {
    euclid::point2(at.x, at.y)
}

/// Returns the area the Layout fills when the widget is laid out at `bounds`, measured from the
/// widget's top left corner.
fn area(bounds: Rectangle) -> Rect {
    euclid::rect(0.0, 0.0, bounds.width, bounds.height)
}

/// Returns the shape the pointer takes over a border that moves along `axis`.
fn resize_cursor(axis: Axis) -> mouse::Interaction {
    match axis {
        Axis::Horizontal => mouse::Interaction::ResizingHorizontally,
        Axis::Vertical => mouse::Interaction::ResizingVertically,
    }
}

impl<'a, Message> Tiles<'a, Message> {
    /// Draws one outline in the theme's main color over the Content Panels, along the inside
    /// of the rectangle `outline` returns for the area the Layout fills. The rectangle may
    /// reach outside that area, and takes no room from any Panel.
    #[must_use]
    pub fn outlined(mut self, outline: impl Fn(Rect) -> Option<Rect> + 'a) -> Self {
        self.outline = Some(Box::new(outline));
        self
    }

    /// Lets the person drag the border between two Panels of a Split Panel. `find` returns the
    /// border under a point when the Layout fills an area, grabbed at that point. `drag` returns
    /// the message that moves a grabbed border with the pointer, now at a point. Both measure
    /// from the top left corner of the area the Layout fills.
    #[must_use]
    pub fn resizable(
        mut self,
        find: impl Fn(Rect, panels::Point) -> Option<Border> + 'a,
        drag: impl Fn(Border, panels::Point) -> Message + 'a,
    ) -> Self {
        self.resizing = Some(Resizing {
            find: Box::new(find),
            drag: Box::new(drag),
        });
        self
    }

    /// Publishes the message `released` returns each time the person lets go of a border they
    /// were dragging, after the last message that moved it.
    #[must_use]
    pub fn on_release(mut self, released: impl Fn() -> Message + 'a) -> Self {
        self.released = Some(Box::new(released));
        self
    }

    /// Does what `grip` says to the event it came from, publishing any message it calls for,
    /// and returns whether the event goes no further.
    fn handled(&self, grip: Grip<Message>, shell: &mut Shell<'_, Message>) -> bool {
        let message = match grip {
            Grip::Untouched => return false,
            Grip::Held => None,
            Grip::Dragged(message) => Some(message),
            Grip::LetGo => self.released.as_ref().map(|released| released()),
        };
        if let Some(message) = message {
            shell.publish(message);
        }
        shell.capture_event();
        true
    }

    /// Returns the border the pointer at `cursor` is over when the widget is laid out at
    /// `bounds`, if the person can drag it.
    fn border_over(&self, cursor: mouse::Cursor, bounds: Rectangle) -> Option<Border> {
        let at = point(cursor.position_in(bounds)?);
        (self.resizing.as_ref()?.find)(area(bounds), at)
    }

    /// Returns what `pointer` does to the borders between Panels, changing which border `state`
    /// remembers the person dragging.
    fn grip(&self, state: &mut Remembered, pointer: Option<Pointer>) -> Grip<Message> {
        match (&self.resizing, pointer) {
            (Some(resizing), Some(pointer)) => resizing.grip(&mut state.grabbed, pointer),
            _ => Grip::Untouched,
        }
    }

    /// Returns the outline to draw when the widget is laid out at `bounds`, if there is one.
    fn outline_quad(&self, bounds: Rectangle, theme: &Theme) -> Option<renderer::Quad> {
        let outline = self.outline.as_ref()?(area(bounds))?;
        Some(renderer::Quad {
            bounds: Rectangle {
                x: bounds.x + outline.origin.x,
                y: bounds.y + outline.origin.y,
                width: outline.size.width,
                height: outline.size.height,
            },
            border: iced::Border {
                color: theme.palette().primary,
                width: OUTLINE_WIDTH,
                radius: OUTLINE_RADIUS.into(),
            },
            ..renderer::Quad::default()
        })
    }

    /// Creates the widget from what each Content Panel and tab bar draws, each with the id of
    /// the Panel it belongs to, and from `place`, which says where those on show go in a given
    /// area. One that `place` leaves out is not drawn and hears of nothing, and keeps what its
    /// widgets remember for when it is on show again.
    pub fn new(
        panels: impl IntoIterator<Item = (PanelId, Element<'a, Message>)>,
        place: impl Fn(Rect) -> Vec<Placed> + 'a,
    ) -> Self {
        let (ids, panels) = panels.into_iter().unzip();
        Self {
            ids,
            panels,
            place: Box::new(place),
            outline: None,
            resizing: None,
            released: None,
        }
    }
}

/// What the widget remembers from one frame to the next.
struct Remembered {
    /// Which Panel each remembered child belongs to, in the order of the children.
    ids: Vec<PanelId>,
    /// The border the person is dragging, from the press that grabbed it to the release.
    grabbed: Option<Border>,
}

/// Returns whether a Content Panel or tab bar laid out at `layout` is on show, which one given
/// no room is not.
fn on_show(layout: Layout<'_>) -> bool {
    let bounds = layout.bounds();
    bounds.width > 0.0 && bounds.height > 0.0
}

impl<Message> Widget<Message, Theme, Renderer> for Tiles<'_, Message> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Remembered>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Remembered {
            ids: self.ids.clone(),
            grabbed: None,
        })
    }

    fn children(&self) -> Vec<Tree> {
        self.panels.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        let Remembered { ids, .. } = tree.state.downcast_mut();
        let mut old: Vec<(PanelId, Tree)> = ids.drain(..).zip(tree.children.drain(..)).collect();
        for (id, panel) in self.ids.iter().zip(&self.panels) {
            let child = match old.iter().position(|(old, _)| old == id) {
                Some(kept) => {
                    let (_, mut child) = old.swap_remove(kept);
                    child.diff(panel);
                    child
                }
                None => Tree::new(panel),
            };
            tree.children.push(child);
        }
        ids.clone_from(&self.ids);
    }

    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let size = limits.max();
        let placed = (self.place)(euclid::rect(0.0, 0.0, size.width, size.height));
        let panels = self.ids.iter().zip(&mut self.panels);
        let nodes = panels.zip(&mut tree.children).map(|((id, panel), tree)| {
            let Some(Placed { rect, .. }) = placed.iter().find(|placed| placed.id == *id) else {
                return layout::Node::new(Size::ZERO);
            };
            let room = Size::new(rect.size.width, rect.size.height);
            let limits = layout::Limits::new(Size::ZERO, room);
            let node = panel.as_widget_mut().layout(tree, renderer, &limits);
            node.move_to(Point::new(rect.origin.x, rect.origin.y))
        });
        layout::Node::with_children(size, nodes.collect())
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            let panels = self.panels.iter_mut().zip(&mut tree.children);
            for ((panel, tree), layout) in panels.zip(layout.children()) {
                if on_show(layout) {
                    panel
                        .as_widget_mut()
                        .operate(tree, layout, renderer, operation);
                }
            }
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let pointer = pointer(event, cursor, layout.bounds());
        let grip = self.grip(tree.state.downcast_mut(), pointer);
        if self.handled(grip, shell) {
            return;
        }
        let panels = self.panels.iter_mut().zip(&mut tree.children);
        for ((panel, tree), layout) in panels.zip(layout.children()) {
            if on_show(layout) {
                panel.as_widget_mut().update(
                    tree, event, layout, cursor, renderer, clipboard, shell, viewport,
                );
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let Remembered { grabbed, .. } = tree.state.downcast_ref();
        let border = grabbed.or_else(|| self.border_over(cursor, layout.bounds()));
        if let Some(border) = border {
            return resize_cursor(border.axis());
        }
        let panels = self.panels.iter().zip(&tree.children);
        let interactions = panels
            .zip(layout.children())
            .filter(|&((_, _), layout)| on_show(layout))
            .map(|((panel, tree), layout)| {
                panel
                    .as_widget()
                    .mouse_interaction(tree, layout, cursor, viewport, renderer)
            });
        interactions.max().unwrap_or_default()
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        let panels = self.panels.iter().zip(&tree.children);
        for ((panel, tree), layout) in panels.zip(layout.children()) {
            if on_show(layout) {
                panel
                    .as_widget()
                    .draw(tree, renderer, theme, style, layout, cursor, viewport);
            }
        }
        if let Some(quad) = self.outline_quad(layout.bounds(), theme) {
            renderer.fill_quad(quad, Color::TRANSPARENT);
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, Renderer>> {
        let overlays = self
            .panels
            .iter_mut()
            .zip(&mut tree.children)
            .zip(layout.children())
            .filter_map(|((panel, tree), layout)| {
                if on_show(layout) {
                    panel
                        .as_widget_mut()
                        .overlay(tree, layout, renderer, viewport, translation)
                } else {
                    None
                }
            })
            .collect::<Vec<_>>();
        (!overlays.is_empty()).then(|| overlay::Group::with_children(overlays).overlay())
    }
}

impl<'a, Message: 'a> From<Tiles<'a, Message>> for Element<'a, Message> {
    fn from(tiles: Tiles<'a, Message>) -> Self {
        Self::new(tiles)
    }
}
