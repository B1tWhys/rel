//! A throwaway panel that exercises the code display on screen: a path box over the lines of
//! one file of the Workspace of the Session on screen, drawn from the kind-tagged spans core
//! serves (ADR-0022). It goes away once a real panel shows code; how a file is loaded into it
//! is the window's business, not this module's.

use iced::alignment::Horizontal;
use iced::widget::text::{Span, Wrapping};
use iced::widget::{
    Column, column, opaque, rich_text, row, scrollable, span, stack, text, text_input,
};
use iced::{Color, Element, Fill, Font};
use sstack::protocol::{CodeLine, SpanKind};

use super::content::{Demo, Shown};
use super::menu::{self, Menu};
use super::{Message, SPACING, click_outside};
use crate::theme;

/// What the path box offers before anything is typed.
const PATH_HINT: &str = "a path in the Workspace of the Session on screen";

/// What the panel says under the path box before anything is loaded.
const NOTHING_HINT: &str = "Submit a path to see the file.";

/// How wide the room for a line number is, in logical pixels: enough for files thousands of
/// lines long.
const GUTTER_WIDTH: f32 = 40.0;

/// Draws the `CodingDemo` that keeps `demo`: its bar, the path box, and under them whatever was
/// loaded last, with any open part of its menu hanging from the bar. A click outside an open
/// menu closes it.
pub fn view(demo: &Demo) -> Element<'_, Message> {
    let open = demo.menu != Menu::Closed;
    let path = text_input(PATH_HINT, &demo.path)
        .font(Font::MONOSPACE)
        .on_input(Message::DemoPath)
        .on_submit(Message::DemoOpen);
    let body = stack![
        shown(&demo.shown),
        click_outside(open),
        opaque(menu::demo_dropdown(&demo.menu)),
    ]
    .width(Fill)
    .height(Fill);
    column![menu::demo_bar(&demo.menu), path, body]
        .spacing(SPACING)
        .width(Fill)
        .height(Fill)
        .into()
}

/// Draws what sits under the path box: a hint before anything is loaded, the loaded file, or
/// why there is none.
fn shown(shown: &Shown) -> Element<'_, Message> {
    match shown {
        Shown::Nothing => text(NOTHING_HINT).style(theme::muted).into(),
        Shown::Lines(lines) => file(lines),
        Shown::Failed(why) => text(why).style(text::danger).into(),
    }
}

/// Draws the lines of the loaded file, scrolling both ways, since code reads best unwrapped.
fn file(lines: &[CodeLine]) -> Element<'_, Message> {
    let drawn = Column::with_children(lines.iter().map(line));
    let both = scrollable::Direction::Both {
        vertical: scrollable::Scrollbar::default(),
        horizontal: scrollable::Scrollbar::default(),
    };
    scrollable(drawn)
        .style(theme::scrollbar)
        .direction(both)
        .width(Fill)
        .height(Fill)
        .into()
}

/// Draws one line of the file: its number in the gutter, then its spans, each in its kind's
/// color, in one unwrapped row of the code's font.
fn line(line: &CodeLine) -> Element<'_, Message> {
    let spans: Vec<Span<'_>> = drawn_spans(line)
        .into_iter()
        .map(|(text, color)| span(text).color(color))
        .collect();
    let code = rich_text(spans)
        .font(Font::MONOSPACE)
        .wrapping(Wrapping::None);
    row![number(line.number), code].spacing(SPACING).into()
}

/// Returns the text and color of each span drawn for `line`. A blank line becomes one space, so
/// that it keeps its height among the others.
fn drawn_spans(line: &CodeLine) -> Vec<(&str, Color)> {
    if line.spans.is_empty() {
        return vec![(" ", theme::code(SpanKind::Plain))];
    }
    (line.spans.iter())
        .map(|span| (span.text.as_str(), theme::code(span.kind)))
        .collect()
}

/// Draws `number` in the gutter: muted and right-aligned, so the code lines up beside it.
fn number(number: usize) -> Element<'static, Message> {
    text(number.to_string())
        .font(Font::MONOSPACE)
        .style(theme::muted)
        .width(GUTTER_WIDTH)
        .align_x(Horizontal::Right)
        .into()
}

#[cfg(test)]
mod tests {
    use iced::{Point, mouse};
    use sstack::protocol::CodeSpan;

    use super::super::menu::MenuEvent;
    use super::*;

    #[test]
    fn spans_are_drawn_in_their_order_and_their_kinds_colors() {
        let line = CodeLine {
            number: 1,
            spans: vec![
                CodeSpan {
                    text: "let".to_owned(),
                    kind: SpanKind::Keyword,
                    start: 0,
                },
                CodeSpan {
                    text: " n".to_owned(),
                    kind: SpanKind::Plain,
                    start: 3,
                },
            ],
        };
        let drawn = drawn_spans(&line);
        let expected = [
            ("let", theme::code(SpanKind::Keyword)),
            (" n", theme::code(SpanKind::Plain)),
        ];
        assert_eq!(drawn, expected);
    }

    #[test]
    fn a_blank_line_is_drawn_as_one_space_so_it_keeps_its_height() {
        let blank = CodeLine {
            number: 2,
            spans: Vec::new(),
        };
        assert_eq!(drawn_spans(&blank), [(" ", theme::code(SpanKind::Plain))]);
    }

    #[test]
    fn a_click_outside_an_open_menu_asks_to_close_it() {
        let demo = Demo {
            menu: Menu::PanelTypes,
            ..Demo::default()
        };
        let mut ui = iced_test::simulator(view(&demo));
        ui.point_at(Point::new(400.0, 400.0));

        let _ = ui.simulate([
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);

        let messages: Vec<_> = ui.into_messages().collect();
        assert!(
            (messages.iter()).any(|message| matches!(message, Message::Menu(MenuEvent::Close))),
            "the click should ask to close the menu: {messages:?}"
        );
    }

    #[test]
    fn a_click_on_the_body_says_nothing_while_the_menu_is_closed() {
        let demo = Demo::default();
        let mut ui = iced_test::simulator(view(&demo));
        ui.point_at(Point::new(400.0, 400.0));

        let _ = ui.simulate([
            iced::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)),
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
        ]);

        let messages: Vec<_> = ui.into_messages().collect();
        assert!(messages.is_empty(), "{messages:?}");
    }

    #[test]
    fn the_panel_hints_before_a_load_and_says_why_one_failed() {
        let mut ui = iced_test::simulator(shown(&Shown::Nothing));
        assert!(ui.find(NOTHING_HINT).is_ok());
        let failed = Shown::Failed("could not read gone.rs".to_owned());
        let mut ui = iced_test::simulator(shown(&failed));
        assert!(ui.find("could not read gone.rs").is_ok());
    }
}
