//! The colors the window is drawn in. They come from one palette of five, plus a red for errors,
//! so changing the constants here recolors the whole window.
//!
//! Widgets left to iced's own styles take their colors from [`theme`]. The styles here cover the
//! parts that use a palette color iced has no role for.

// Colors are written as the hex codes color pickers show, so they can be pasted in and out.
#![expect(clippy::unreadable_literal)]

use iced::overlay::menu;
use iced::theme::Palette;
use iced::theme::palette::{Pair, deviate, mix};
use iced::widget::{button, container, pick_list, scrollable, text};
use iced::{Border, Color, Shadow, Theme, color};
use sstack::protocol::SpanKind;

/// The window's background, near black.
const BACKGROUND: Color = color!(0x000505);

/// The color of text, near white.
const TEXT: Color = color!(0xfefcfd);

/// The color of buttons, of the Session on screen in the Sessions List and of anything else iced draws
/// as the main action, a muted violet.
const PRIMARY: Color = color!(0x5d5d81);

/// The background of panels that stand apart from the window's background, such as the prompt's
/// box, what the person said in the transcript, and the Sessions in the Sessions List other than the
/// one on screen, a deep purple.
const SURFACE: Color = color!(0x3b3355);

/// The color of the prompt's cursor and of selected text, a pale blue. Drawn see-through, so the
/// text under it stays readable.
pub const HIGHLIGHT: Color = color!(0xbfcde0);

/// The color of errors and of Sessions that need the person, a light red. The palette has no
/// red, and this one is light enough to read on the background and on a panel.
const DANGER: Color = color!(0xff7b7b);

/// How far muted text fades toward the background, as a fraction of the way. The fade is in
/// linear light, so it looks less faded than the number suggests.
const MUTED_FADE: f32 = 0.7;

/// How round the corners of a panel are, in logical pixels.
pub(crate) const CORNER_RADIUS: f32 = 4.0;

/// How much lighter a panel-colored button turns while the pointer is over it, as a fraction
/// toward white.
const HOVER_LIFT: f32 = 0.1;

/// Returns the theme the window is drawn in: a dark one built from the palette. It does not
/// follow the system's light or dark setting.
pub fn theme() -> Theme {
    Theme::custom(
        "sstack",
        Palette {
            background: BACKGROUND,
            text: TEXT,
            primary: PRIMARY,
            danger: DANGER,
            ..Palette::DARK
        },
    )
}

/// Returns the style of a panel with round corners that stands apart from the window's
/// background, such as the prompt's box and what the person said in the transcript.
pub fn panel(_: &Theme) -> container::Style {
    let pair = Pair::new(SURFACE, TEXT);
    container::Style::default()
        .background(pair.color)
        .color(pair.text)
        .border(Border::default().rounded(CORNER_RADIUS))
}

/// Returns the style of a Content Panel: a rounded card that fills its room in the Layout. Its
/// background is nearer the window's than [`panel`] is, so the smaller panels drawn on it keep
/// their edge.
pub fn content_panel(_: &Theme) -> container::Style {
    let pair = Pair::new(content_panel_color(), TEXT);
    container::Style::default()
        .background(pair.color)
        .color(pair.text)
        .border(Border::default().rounded(CORNER_RADIUS))
}

/// Returns the background of a Content Panel, as [`content_panel`] draws it.
fn content_panel_color() -> Color {
    mix(SURFACE, BACKGROUND, 0.45)
}

/// Returns the style of a scrollbar: iced's own, but drawn in the palette's violet instead of
/// the green iced derives from the near-black background. The scroller takes the main color, as
/// buttons do, and its rail takes the Content Panel's background, so the rail disappears into the
/// Panel the scrollbar sits in.
pub fn scrollbar(theme: &Theme, status: scrollable::Status) -> scrollable::Style {
    let palette = theme.extended_palette();
    let (vertical_hovered, horizontal_hovered) = match status {
        scrollable::Status::Hovered {
            is_vertical_scrollbar_hovered,
            is_horizontal_scrollbar_hovered,
            ..
        } => (
            is_vertical_scrollbar_hovered,
            is_horizontal_scrollbar_hovered,
        ),
        scrollable::Status::Active { .. } | scrollable::Status::Dragged { .. } => (false, false),
    };
    let rail = |rail: scrollable::Rail, hovered: bool| {
        let scroller = if hovered {
            palette.primary.strong.color
        } else {
            palette.primary.base.color
        };
        scrollable::Rail {
            background: Some(content_panel_color().into()),
            scroller: scrollable::Scroller {
                background: scroller.into(),
                ..rail.scroller
            },
            ..rail
        }
    };
    let style = scrollable::default(theme, status);
    scrollable::Style {
        vertical_rail: rail(style.vertical_rail, vertical_hovered),
        horizontal_rail: rail(style.horizontal_rail, horizontal_hovered),
        ..style
    }
}

/// Returns the style of an open menu: a panel with an edge in the main color, so that it stands
/// apart from the bar it hangs from, which shares its color.
pub fn menu(theme: &Theme) -> container::Style {
    panel(theme).border(
        Border::default()
            .rounded(CORNER_RADIUS)
            .width(1)
            .color(PRIMARY),
    )
}

/// Returns the style of a tool call in the transcript: a box with an edge in the main color, so
/// that tool use stands apart from the model's prose around it.
pub fn tool(_: &Theme) -> container::Style {
    container::Style::default().border(
        Border::default()
            .rounded(CORNER_RADIUS)
            .width(1)
            .color(PRIMARY),
    )
}

/// How thick the edge around the row under a Sessions List's cursor is, in logical pixels.
const CURSOR_EDGE: f32 = 2.0;

/// Returns `style`, the style of a row of a Sessions List, with an edge in the highlight color,
/// as the row under the list's cursor is drawn. The edge shows on the main color of the Session
/// on screen and on the panel color of any other, so the cursor stays apart from the highlight.
pub fn under_cursor(style: &button::Style) -> button::Style {
    let edge = Border::default()
        .rounded(CORNER_RADIUS)
        .width(CURSOR_EDGE)
        .color(HIGHLIGHT);
    button::Style {
        border: edge,
        ..*style
    }
}

/// Returns the style of text that matters less than what is around it, such as what the model
/// thought or said on its way to an answer. It is dimmer than other text but still readable.
pub fn muted(_: &Theme) -> text::Style {
    text::Style {
        color: Some(muted_color()),
    }
}

/// Returns the style of a container whose text is all muted, for text drawn by a widget that
/// takes no text style of its own, such as Markdown.
pub fn faded(_: &Theme) -> container::Style {
    container::Style::default().color(muted_color())
}

/// Returns the color of muted text.
fn muted_color() -> Color {
    mix(TEXT, BACKGROUND, MUTED_FADE)
}

/// Returns the color a span of code is drawn in for its `kind` (ADR-0022). Kinds left out of
/// the table, such as plain text, operators and variables, take the ordinary text color. All of
/// them are pale, so they read on a Content Panel's background as text does.
pub fn code(kind: SpanKind) -> Color {
    let colors = [
        (SpanKind::Comment, muted_color()),
        (SpanKind::String, color!(0xa9d8a7)),
        (SpanKind::Number, color!(0xf2c28f)),
        (SpanKind::Constant, color!(0xf2c28f)),
        (SpanKind::Keyword, HIGHLIGHT),
        (SpanKind::Punctuation, mix(TEXT, BACKGROUND, 0.45)),
        (SpanKind::Type, color!(0x9fd8d8)),
        (SpanKind::Function, color!(0xe8e0a8)),
        (SpanKind::Attribute, color!(0xd8b0d8)),
    ];
    let found = colors.iter().find(|(colored, _)| *colored == kind);
    found.map_or(TEXT, |(_, color)| *color)
}

/// Returns the style of a button that is available but not the focus, in its `status`, such as a
/// Session in the Sessions List other than the one on screen. It is drawn in the panel color.
pub fn quiet(theme: &Theme, status: button::Status) -> button::Style {
    let color = if status == button::Status::Hovered {
        deviate(SURFACE, HOVER_LIFT)
    } else {
        SURFACE
    };
    let pair = Pair::new(color, TEXT);
    button::Style {
        background: Some(pair.color.into()),
        text_color: pair.text,
        ..button::secondary(theme, status)
    }
}

/// Returns the style of a Menu Bar's pick list in its `status`, which matches the quiet buttons
/// of the other bars. Its text and handle use the ordinary text color, and its placeholder is
/// muted.
pub fn menu_bar_pick_list(_theme: &Theme, status: pick_list::Status) -> pick_list::Style {
    let hovered = matches!(
        status,
        pick_list::Status::Hovered | pick_list::Status::Opened { is_hovered: true }
    );
    let color = if hovered {
        deviate(SURFACE, HOVER_LIFT)
    } else {
        SURFACE
    };
    let pair = Pair::new(color, TEXT);
    pick_list::Style {
        text_color: pair.text,
        placeholder_color: muted_color(),
        handle_color: pair.text,
        background: pair.color.into(),
        border: Border::default().rounded(CORNER_RADIUS),
    }
}

/// Returns the style of the File menu's overlay, which matches [`menu()`].
pub fn menu_overlay(_theme: &Theme) -> menu::Style {
    let pair = Pair::new(SURFACE, TEXT);
    menu::Style {
        background: pair.color.into(),
        border: Border::default()
            .rounded(CORNER_RADIUS)
            .width(1)
            .color(PRIMARY),
        text_color: pair.text,
        selected_text_color: TEXT,
        selected_background: PRIMARY.into(),
        shadow: Shadow::default(),
    }
}

/// Returns the style of a Scratch Session's row in the sidebar, whose background sits between the
/// panel and main colors so it stands apart from other rows.
pub fn scratch(theme: &Theme, status: button::Status) -> button::Style {
    let color = if status == button::Status::Hovered {
        deviate(mix(SURFACE, PRIMARY, 0.5), HOVER_LIFT)
    } else {
        mix(SURFACE, PRIMARY, 0.5)
    };
    let pair = Pair::new(color, TEXT);
    button::Style {
        background: Some(pair.color.into()),
        text_color: pair.text,
        ..button::secondary(theme, status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The contrast WCAG asks of normal text, as a ratio of luminances.
    const READABLE: f32 = 4.5;

    #[test]
    fn text_reads_on_everything_it_is_drawn_on() {
        let drawn = [
            (TEXT, BACKGROUND),
            (TEXT, PRIMARY),
            (TEXT, SURFACE),
            (TEXT, content_panel_color()),
            (TEXT, deviate(SURFACE, HOVER_LIFT)),
            (TEXT, mix(SURFACE, PRIMARY, 0.5)),
            (muted_color(), BACKGROUND),
            (DANGER, BACKGROUND),
            (DANGER, SURFACE),
        ];
        let kinds = [
            SpanKind::Plain,
            SpanKind::Comment,
            SpanKind::String,
            SpanKind::Number,
            SpanKind::Constant,
            SpanKind::Keyword,
            SpanKind::Operator,
            SpanKind::Punctuation,
            SpanKind::Type,
            SpanKind::Function,
            SpanKind::Variable,
            SpanKind::Attribute,
        ];
        let code_on_panel = kinds.map(|kind| (code(kind), content_panel_color()));
        let drawn = drawn.into_iter().chain(code_on_panel);
        for (text, background) in drawn {
            let contrast = text.relative_contrast(background);
            assert!(
                contrast >= READABLE,
                "{text:?} on {background:?} has a contrast of {contrast}"
            );
        }
    }

    #[test]
    fn the_cursor_keeps_a_rows_colors_and_adds_an_edge_that_shows_on_them() {
        let theme = theme();
        let on_screen = button::primary(&theme, button::Status::Active);
        let under = under_cursor(&on_screen);
        assert_eq!(under.background, on_screen.background);
        assert_ne!(under.border, on_screen.border);
        for background in [PRIMARY, SURFACE] {
            let contrast = under.border.color.relative_contrast(background);
            assert!(contrast >= 3.0, "the edge on {background:?} has {contrast}");
        }
    }

    #[test]
    fn each_kind_of_code_keeps_its_own_color_and_the_untabled_kinds_read_as_text() {
        assert_eq!(code(SpanKind::Keyword), HIGHLIGHT);
        assert_eq!(code(SpanKind::Comment), muted_color());
        for untabled in [SpanKind::Plain, SpanKind::Operator, SpanKind::Variable] {
            assert_eq!(code(untabled), TEXT, "{untabled:?}");
        }
        assert_ne!(code(SpanKind::String), code(SpanKind::Type));
    }

    #[test]
    fn the_menu_bars_pick_list_and_file_menu_use_the_panel_colors() {
        let theme = theme();

        let active = menu_bar_pick_list(&theme, pick_list::Status::Active);
        assert_eq!(active.background, SURFACE.into());
        assert_eq!(active.text_color, TEXT);
        assert_eq!(active.placeholder_color, muted_color());
        assert_eq!(active.border.color, Color::TRANSPARENT);

        let hovered = menu_bar_pick_list(&theme, pick_list::Status::Hovered);
        assert_eq!(hovered.background, deviate(SURFACE, HOVER_LIFT).into());

        let menu = menu_overlay(&theme);
        assert_eq!(menu.background, SURFACE.into());
        assert_eq!(menu.border.color, PRIMARY);
        assert_eq!(menu.text_color, TEXT);
        assert_eq!(menu.selected_background, PRIMARY.into());
    }

    #[test]
    fn iced_draws_text_in_the_palettes_own_color() {
        let theme = theme();
        let palette = theme.extended_palette();
        for pair in [palette.background.base, palette.primary.base] {
            assert_eq!(pair.text, TEXT);
        }
    }

    #[test]
    fn scrollbars_are_violet_in_every_state() {
        let theme = theme();
        let palette = theme.extended_palette();
        let states = [
            (
                scrollable::Status::Active {
                    is_horizontal_scrollbar_disabled: false,
                    is_vertical_scrollbar_disabled: false,
                },
                palette.primary.base.color,
                palette.primary.base.color,
            ),
            (
                scrollable::Status::Hovered {
                    is_horizontal_scrollbar_hovered: false,
                    is_vertical_scrollbar_hovered: true,
                    is_horizontal_scrollbar_disabled: false,
                    is_vertical_scrollbar_disabled: false,
                },
                palette.primary.strong.color,
                palette.primary.base.color,
            ),
            (
                scrollable::Status::Dragged {
                    is_horizontal_scrollbar_dragged: false,
                    is_vertical_scrollbar_dragged: true,
                    is_horizontal_scrollbar_disabled: false,
                    is_vertical_scrollbar_disabled: false,
                },
                palette.primary.base.color,
                palette.primary.base.color,
            ),
        ];
        for (status, vertical, horizontal) in states {
            let style = scrollbar(&theme, status);
            for (rail, scroller) in [
                (style.vertical_rail, vertical),
                (style.horizontal_rail, horizontal),
            ] {
                assert_eq!(rail.background, Some(content_panel_color().into()));
                assert_eq!(rail.scroller.background, scroller.into());
            }
        }
    }
}
