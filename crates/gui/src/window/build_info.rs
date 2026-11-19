//! The panel that shows what build of sstack is running, from the facts core keeps about the
//! build. It has nothing to type or load, so its body is a short list of facts under its bar.

use std::path::{Path, PathBuf};

use iced::alignment::Vertical;
use iced::widget::text::Wrapping;
use iced::widget::{Column, button, column, opaque, row, scrollable, stack, text};
use iced::{Element, Fill};
use sstack::running_harness::{self, BuildInfo};

use super::content::BuildInfoPanel;
use super::menu::{self, Menu};
use super::{Message, SPACING, click_outside};
use crate::theme;

/// The Session a Build Info panel links to, when the running build came from a worktree of a
/// Session this window has open.
pub struct SessionLink {
    /// The id of the Session, which clicking the link shows.
    pub id: String,
    /// The Session Name the link shows.
    pub name: String,
}

/// How wide the room for a fact's name is, in logical pixels, so that the values line up.
const LABEL_WIDTH: f32 = 90.0;

/// How much room sits between the facts and around them, in logical pixels.
const FACT_SPACING: f32 = 5.0;

/// Draws the Build Info panel that keeps `panel`: its bar, and under it the facts about the
/// running build, with any open part of its menu hanging from the bar. A click outside an open
/// menu closes it. A click on the linked Session shows that Session, as choosing it in a
/// Sessions List does.
pub fn view(panel: &BuildInfoPanel, session: Option<&SessionLink>) -> Element<'static, Message> {
    let info = running_harness::build_info(crate::HARNESS);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let open = panel.menu != Menu::Closed;
    let body = stack![
        facts(&info, session, home.as_deref()),
        click_outside(open),
        opaque(menu::build_info_dropdown(&panel.menu)),
    ]
    .width(Fill)
    .height(Fill);
    column![menu::build_info_bar(&panel.menu), body]
        .spacing(SPACING)
        .width(Fill)
        .height(Fill)
        .into()
}

/// Draws the facts of `info`: the binary, version and profile on one line, the checkout it was
/// built from under it with a home directory shortened to `~`, and the linked Session under that
/// if there is one.
fn facts(
    info: &BuildInfo,
    session: Option<&SessionLink>,
    home: Option<&Path>,
) -> Element<'static, Message> {
    let built_from = compact(&info.source, home);
    let summary = text(format!(
        "{} {} ({})",
        info.binary.name, info.version, info.profile
    ));
    let rows = match (session, info.session_id.as_deref()) {
        (Some(link), _) => vec![
            summary.into(),
            pair(
                "Built from",
                text(built_from).wrapping(Wrapping::Glyph).into(),
            ),
            pair(
                "Session",
                button(text(link.name.clone()))
                    .style(theme::quiet)
                    .padding(0)
                    .on_press(Message::Show(link.id.clone()))
                    .into(),
            ),
        ],
        (None, Some(id)) => vec![
            summary.into(),
            pair(
                "Built from",
                text(built_from).wrapping(Wrapping::Glyph).into(),
            ),
            pair(
                "Session",
                text(format!("Session {id}")).style(theme::muted).into(),
            ),
        ],
        (None, None) => vec![
            summary.into(),
            pair(
                "Built from",
                text(built_from).wrapping(Wrapping::Glyph).into(),
            ),
        ],
    };
    scrollable(
        Column::with_children(rows)
            .spacing(FACT_SPACING)
            .padding(FACT_SPACING),
    )
    .width(Fill)
    .height(Fill)
    .into()
}

/// Draws one fact: a muted name of a fixed width followed by its value, with the two aligned to
/// the center so text in a button sits on the same line as the name.
fn pair(label: &str, value: Element<'static, Message>) -> Element<'static, Message> {
    row![
        text(label.to_owned())
            .style(theme::muted)
            .width(LABEL_WIDTH),
        value,
    ]
    .align_y(Vertical::Center)
    .spacing(FACT_SPACING)
    .into()
}

/// Returns `path` for the person to read, with their home directory shortened to `~`.
fn compact(path: &Path, home: Option<&Path>) -> String {
    let Some(home) = home else {
        return path.display().to_string();
    };
    let Ok(rest) = path.strip_prefix(home) else {
        return path.display().to_string();
    };
    if rest.as_os_str().is_empty() {
        "~".to_owned()
    } else {
        format!("~/{}", rest.display())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_under_home_is_shortened_to_a_tilde() {
        let home = Path::new("/Users/skyler");

        assert_eq!(
            compact(Path::new("/Users/skyler/Developer/sstack"), Some(home)),
            "~/Developer/sstack"
        );
        assert_eq!(compact(Path::new("/Users/skyler"), Some(home)), "~");
        assert_eq!(compact(Path::new("/other"), Some(home)), "/other");
    }

    #[test]
    fn the_facts_shorten_a_path_under_home() {
        let info = BuildInfo {
            binary: sstack::running_harness::Binary {
                package: "sstack-gui",
                name: "sstack-gui",
            },
            source: "/Users/skyler/Developer/sstack".into(),
            session_id: None,
            profile: "dev",
            version: "0.1.0",
        };
        let mut ui = iced_test::simulator(facts(&info, None, Some(Path::new("/Users/skyler"))));

        assert!(ui.find("~/Developer/sstack").is_ok());
        assert!(ui.find("/Users/skyler/Developer/sstack").is_err());
    }

    #[test]
    fn a_click_outside_an_open_menu_asks_to_close_it() {
        let panel = BuildInfoPanel {
            menu: Menu::PanelTypes,
        };
        let mut ui = iced_test::simulator(view(&panel, None));
        ui.point_at(iced::Point::new(400.0, 400.0));

        let _ = ui.simulate([
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)),
            iced::Event::Mouse(iced::mouse::Event::ButtonReleased(
                iced::mouse::Button::Left,
            )),
        ]);

        let messages: Vec<_> = ui.into_messages().collect();
        assert!(
            messages
                .iter()
                .any(|message| matches!(message, Message::Menu(menu::MenuEvent::Close))),
            "the click should ask to close the menu: {messages:?}"
        );
    }

    #[test]
    fn the_facts_name_what_the_build_is_and_where_it_came_from() {
        let info = BuildInfo {
            binary: sstack::running_harness::Binary {
                package: "sstack-gui",
                name: "sstack-gui",
            },
            source: "/projects/sstack".into(),
            session_id: None,
            profile: "dev",
            version: "0.1.0",
        };
        let mut ui = iced_test::simulator(facts(&info, None, None));

        for words in ["sstack-gui 0.1.0 (dev)", "Built from", "/projects/sstack"] {
            assert!(ui.find(words).is_ok(), "{words} should be drawn");
        }
    }

    #[test]
    fn clicking_the_session_shows_it_as_choosing_it_in_a_sessions_list_does() {
        let info = BuildInfo {
            binary: sstack::running_harness::Binary {
                package: "sstack-gui",
                name: "sstack-gui",
            },
            source: "/projects/sstack/.sstack/worktrees/7".into(),
            session_id: Some("7".to_owned()),
            profile: "dev",
            version: "0.1.0",
        };
        let link = SessionLink {
            id: "7".to_owned(),
            name: "Fix the build".to_owned(),
        };
        let mut ui = iced_test::simulator(facts(&info, Some(&link), None));

        let _ = ui.click("Fix the build").unwrap();

        let messages: Vec<_> = ui.into_messages().collect();
        assert!(
            matches!(messages.as_slice(), [Message::Show(id)] if id == "7"),
            "{messages:?}"
        );
    }
}
