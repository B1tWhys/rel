//! The line that tells the person where they are and what they can do.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::Line;

use crate::tui::component::Component;
use sstack::protocol::SessionReport;

use crate::tui::event::Event;
use crate::tui::theme;

/// The line that tells the person which Session they are in, whether the agent is working, and
/// how to stop.
#[derive(Debug)]
pub struct Status {
    /// The id of the Session, which `--resume` accepts.
    session: String,
    /// The name of the Connection the Session runs on. Missing until the Session is opened.
    connection: Option<String>,
    /// Whether this is a Scratch Session, which the line says beside its Connection.
    scratch: bool,
    /// Whether a Turn is running.
    working: bool,
    /// What other Sessions are doing, when the sidebar is not there to say.
    others: Option<String>,
}

impl Status {
    /// Creates a status line for the Session with this id.
    pub fn new(session: String) -> Self {
        Self {
            session,
            connection: None,
            scratch: false,
            working: false,
            others: None,
        }
    }

    /// Sets what to say about other Sessions, replacing whatever was said before.
    pub fn set_others(&mut self, others: Option<String>) {
        self.others = others;
    }

    /// Sets the name of the Connection the Session runs on.
    pub fn set_connection(&mut self, connection: &str) {
        self.connection = Some(connection.to_owned());
    }

    /// Marks whether this is a Scratch Session, which the line says beside its Connection.
    pub fn set_scratch(&mut self, scratch: bool) {
        self.scratch = scratch;
    }

    /// Returns what the status line says.
    fn text(&self) -> String {
        let (state, stop) = if self.working {
            ("working", "Alt-C cancel")
        } else {
            ("ready", "Alt-C quit")
        };
        let others = self
            .others
            .as_ref()
            .map_or_else(String::new, |others| format!(" | {others}"));
        let connection = match (&self.connection, self.scratch) {
            (Some(connection), true) => format!(" | scratch {connection}"),
            (Some(connection), false) => format!(" | {connection}"),
            (None, true) => " | scratch".to_owned(),
            (None, false) => String::new(),
        };
        format!(
            "session {}{connection} | {state}{others} | {stop} | Alt-E/Y switch | Alt-G next | \
             PgUp/PgDn scroll | /scratch /new /vim /connection /rebuild /quit",
            self.session
        )
    }
}

impl Component for Status {
    fn update(&mut self, event: &Event) {
        match event {
            Event::Report(SessionReport::TurnStarted(_) | SessionReport::TurnContinued) => {
                self.working = true;
            }
            Event::Report(SessionReport::TurnEnded(_)) => self.working = false,
            _ => {}
        }
    }

    fn render(&self, frame: &mut Frame, area: Rect) {
        frame.render_widget(Line::from(self.text()).style(theme::STATUS), area);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::test_support::drawn;
    use insta::assert_snapshot;
    use sstack::protocol::TurnEnd;

    #[test]
    fn a_scratch_session_says_so_beside_its_connection() {
        let mut status = Status::new("42".into());
        status.set_scratch(true);
        status.set_connection("openai");
        assert!(status.text().contains("| scratch openai"));
    }

    #[test]
    fn shows_the_session_and_whether_a_turn_is_running() {
        let mut status = Status::new("42".into());
        assert_snapshot!(status.text());

        status.update(&Event::Report(SessionReport::TurnStarted("go".into())));
        assert_snapshot!(status.text());

        status.set_others(Some("1 blocked".into()));
        assert_snapshot!(status.text());
        status.set_others(None);
        status.set_connection("openai");
        assert_snapshot!(status.text());

        status.update(&Event::Resize);
        status.update(&Event::Report(SessionReport::TurnEnded(Ok(
            TurnEnd::Finished,
        ))));
        let shown = drawn(30, 1, |frame| status.render(frame, frame.area()));
        assert_snapshot!(shown.backend());
    }
}
