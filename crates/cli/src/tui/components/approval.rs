//! The panel that asks the person whether a shell command may run, or whether the model may
//! fetch from a web host.

use std::collections::VecDeque;

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::{Constraint, Rect};
use ratatui::widgets::{Block, Clear, Paragraph, Wrap};

use crate::tui::component::{Component, KeyOutcome};
use sstack::protocol::{ApprovalRequest, HostAnswer, HostApprovalRequest, SessionReport, Verdict};

use crate::tui::event::{Action, Event};
use crate::tui::theme;

/// The panel that asks the person about each shell command the model wants to run and each web
/// host it wants to fetch from, holding the keyboard until they answer.
///
/// For a command, `y` approves on the host and, when offered, `s` runs the command in the Sandbox
/// instead. For a web host, `s` allows it for this Session and, when offered, `p` for every
/// Session in the project. Every unanswered question is dropped when its Turn ends, which denies
/// it unless a Rebuild put it off, and then the Turn asks it again when it carries on.
#[derive(Debug, Default)]
pub struct Approval {
    /// Questions still to answer, oldest first. Only the oldest is shown.
    waiting: VecDeque<Asked>,
}

/// A question the panel puts to the person.
#[derive(Debug)]
enum Asked {
    /// Whether a shell command may run on the host.
    Command(ApprovalRequest),
    /// Whether the model may fetch from a web host.
    Host(HostApprovalRequest),
}

impl Asked {
    /// Answers the question with what `code` means for it, returning whether it was an answer.
    fn answer(&self, code: KeyCode) -> bool {
        match self {
            Self::Command(request) => answer(code, request.can_run_in_sandbox)
                .map(|verdict| request.reply.send(verdict))
                .is_some(),
            Self::Host(request) => host_answer(code, request.can_allow_for_project)
                .map(|answer| request.reply.send(answer))
                .is_some(),
        }
    }

    /// Returns the panel's title and the words of the question.
    fn words(&self) -> (&'static str, String) {
        match self {
            Self::Command(request) => (" Approve shell command ", command_words(request)),
            Self::Host(request) => (" Approve web host ", host_words(request)),
        }
    }
}

impl Component for Approval {
    fn update(&mut self, event: &Event) {
        match event {
            Event::Report(SessionReport::Approval(request)) => {
                self.waiting.push_back(Asked::Command(request.clone()));
            }
            Event::Report(SessionReport::HostApproval(request)) => {
                self.waiting.push_back(Asked::Host(request.clone()));
            }
            Event::Report(SessionReport::TurnEnded(_)) => self.waiting.clear(),
            _ => {}
        }
    }

    fn key(&mut self, key: KeyEvent) -> KeyOutcome {
        let Some(asked) = self.waiting.front() else {
            return KeyOutcome::Ignored;
        };
        if !asked.answer(key.code) {
            return KeyOutcome::Handled;
        }
        self.waiting.pop_front();
        KeyOutcome::Act(Action::ApprovalAnswered)
    }

    fn render(&self, frame: &mut Frame, area: Rect) {
        let Some(asked) = self.waiting.front() else {
            return;
        };
        let (title, question) = asked.words();
        let block = Block::bordered()
            .title(title)
            .border_style(theme::ATTENTION)
            .title_style(theme::ATTENTION);
        let text_width = block.inner(area.centered_horizontally(WIDTH)).width;
        let question = Paragraph::new(question)
            .style(theme::TEXT)
            .wrap(Wrap { trim: false })
            .block(block);
        let height = u16::try_from(question.line_count(text_width)).unwrap_or(u16::MAX);
        let popup = area.centered(WIDTH, Constraint::Length(height.min(area.height)));
        frame.render_widget(Clear, popup);
        frame.render_widget(question, popup);
    }
}

/// How much of the screen's width a question takes. Its height grows to fit the command, up to
/// the whole screen.
const WIDTH: Constraint = Constraint::Percentage(60);

/// Returns the words asking whether the command in `request` may run, after any reason given.
fn command_words(request: &ApprovalRequest) -> String {
    let keys = if request.can_run_in_sandbox {
        "[y/N/s: run in sandbox]"
    } else {
        "[y/N]"
    };
    let question = format!("Run `{}`? {keys}", request.command);
    match &request.note {
        Some(note) => format!("{note}\n\n{question}"),
        None => question,
    }
}

/// Returns the words asking whether the model may fetch the URL in `request`, which show the
/// whole URL, since its path and query carry what the fetch would send.
fn host_words(request: &HostApprovalRequest) -> String {
    let keys = if request.can_allow_for_project {
        "[s: this Session / p: this project / N]"
    } else {
        "[s: this Session / N]"
    };
    format!("Fetch {}\n\nAllow {} for {keys}", request.url, request.host)
}

/// Returns the answer a key gives to a question about a web host, or nothing if it is not an
/// answer. Anything that confirms without choosing counts as no, and `p` counts only when the
/// asker offers the project.
fn host_answer(code: KeyCode, can_allow_for_project: bool) -> Option<HostAnswer> {
    match code {
        KeyCode::Char('s' | 'S') => Some(HostAnswer::AllowForSession),
        KeyCode::Char('p' | 'P') if can_allow_for_project => Some(HostAnswer::AllowForProject),
        KeyCode::Char('n' | 'N') | KeyCode::Enter | KeyCode::Esc => Some(HostAnswer::Deny),
        _ => None,
    }
}

/// Returns the answer a key gives, or nothing if it is not an answer. Anything that confirms
/// without saying yes counts as no. `s` runs the command in the Sandbox, but only when the asker
/// offers that.
fn answer(code: KeyCode, can_run_in_sandbox: bool) -> Option<Verdict> {
    match code {
        KeyCode::Char('y' | 'Y') => Some(Verdict::Allow),
        KeyCode::Char('s' | 'S') if can_run_in_sandbox => Some(Verdict::RunInSandbox),
        KeyCode::Char('n' | 'N') | KeyCode::Enter | KeyCode::Esc => Some(Verdict::Deny),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::test_support::{drawn, key, screen};
    use insta::assert_snapshot;
    use sstack::protocol::{HostAnswer, HostApprovalRequest, Reply, TurnEnd};
    use sstack::tools::CommandRequest;
    use tokio::sync::oneshot;

    fn ask(approval: &mut Approval, command: &str) -> oneshot::Receiver<Verdict> {
        request(
            approval,
            CommandRequest {
                command: command.to_owned(),
                note: None,
                can_run_in_sandbox: false,
            },
        )
    }

    fn ask_in_sandbox(approval: &mut Approval, command: &str) -> oneshot::Receiver<Verdict> {
        request(
            approval,
            CommandRequest {
                command: command.to_owned(),
                note: None,
                can_run_in_sandbox: true,
            },
        )
    }

    fn asked(
        approval: &mut Approval,
        command: &str,
        note: Option<&str>,
    ) -> oneshot::Receiver<Verdict> {
        request(
            approval,
            CommandRequest {
                command: command.to_owned(),
                note: note.map(str::to_owned),
                can_run_in_sandbox: false,
            },
        )
    }

    fn request(approval: &mut Approval, command: CommandRequest) -> oneshot::Receiver<Verdict> {
        let (reply, answer) = Reply::new();
        let request = ApprovalRequest {
            command: command.command,
            note: command.note,
            can_run_in_sandbox: command.can_run_in_sandbox,
            reply,
        };
        approval.update(&Event::Report(SessionReport::Approval(request)));
        answer
    }

    #[test]
    fn keys_pass_through_while_nothing_is_asked() {
        let mut approval = Approval::default();
        assert_eq!(approval.key(key(KeyCode::Char('y'))), KeyOutcome::Ignored);
    }

    #[test]
    fn questions_are_answered_in_order_and_hold_every_key() {
        let mut approval = Approval::default();
        let mut first = ask(&mut approval, "ls");
        let mut second = ask(&mut approval, "rm");

        assert_eq!(approval.key(key(KeyCode::Char('x'))), KeyOutcome::Handled);
        assert!(first.try_recv().is_err());
        let answered = KeyOutcome::Act(Action::ApprovalAnswered);
        assert_eq!(approval.key(key(KeyCode::Char('Y'))), answered);
        assert_eq!(approval.key(key(KeyCode::Enter)), answered);

        assert_eq!(first.try_recv(), Ok(Verdict::Allow));
        assert_eq!(second.try_recv(), Ok(Verdict::Deny));
    }

    #[test]
    fn an_offered_s_answers_with_the_sandbox() {
        let mut approval = Approval::default();
        let mut asked = ask_in_sandbox(&mut approval, "ls");
        let answered = KeyOutcome::Act(Action::ApprovalAnswered);

        assert_eq!(approval.key(key(KeyCode::Char('s'))), answered);
        assert_eq!(asked.try_recv(), Ok(Verdict::RunInSandbox));
    }

    #[test]
    fn only_yes_approves_and_only_an_offered_s_runs_in_the_sandbox() {
        assert_eq!(answer(KeyCode::Char('y'), true), Some(Verdict::Allow));
        assert_eq!(
            answer(KeyCode::Char('s'), true),
            Some(Verdict::RunInSandbox)
        );
        assert_eq!(answer(KeyCode::Char('s'), false), None);
        for denial in [KeyCode::Char('n'), KeyCode::Esc, KeyCode::Enter] {
            assert_eq!(answer(denial, true), Some(Verdict::Deny));
        }
        assert_eq!(answer(KeyCode::Tab, true), None);
    }

    #[test]
    fn the_end_of_a_turn_denies_what_is_still_asked() {
        let mut approval = Approval::default();
        let mut asked = ask(&mut approval, "ls");
        approval.update(&Event::Resize);
        approval.update(&Event::Report(SessionReport::TurnEnded(Ok(
            TurnEnd::Cancelled,
        ))));
        assert!(asked.try_recv().is_err());
        assert_eq!(approval.key(key(KeyCode::Char('y'))), KeyOutcome::Ignored);
    }

    #[test]
    fn the_oldest_question_is_shown_over_the_screen_and_nothing_otherwise() {
        let mut approval = Approval::default();
        let empty = screen(30, 7, |frame| approval.render(frame, frame.area()));
        assert!(empty.iter().all(String::is_empty));

        let _answer = ask(&mut approval, "ls");
        let shown = drawn(30, 7, |frame| approval.render(frame, frame.area()));
        assert_snapshot!(shown.backend());
    }

    #[test]
    fn the_question_grows_to_show_a_long_command_whole() {
        let mut approval = Approval::default();
        let _answer = ask(
            &mut approval,
            "cargo nextest run --workspace --no-default-features",
        );
        let shown = drawn(30, 12, |frame| approval.render(frame, frame.area()));
        assert_snapshot!(shown.backend());
    }

    #[test]
    fn the_question_never_grows_past_the_screen() {
        let mut approval = Approval::default();
        let _answer = ask(&mut approval, &"x ".repeat(200));
        let shown = drawn(30, 6, |frame| approval.render(frame, frame.area()));
        assert_snapshot!(shown.backend());
    }

    #[test]
    fn a_question_offers_the_sandbox_when_it_can_run_there() {
        let mut approval = Approval::default();
        let _answer = ask_in_sandbox(&mut approval, "ls");
        let shown = screen(40, 7, |frame| approval.render(frame, frame.area()));
        let text = shown.join("\n");
        assert!(text.contains("[y/N/s: run "), "{shown:#?}");
        assert!(text.contains("in sandbox]"), "{shown:#?}");
    }

    /// Asks whether the model may fetch `url`, an `https` URL, offering the project when
    /// `project`.
    fn ask_host(
        approval: &mut Approval,
        url: &str,
        project: bool,
    ) -> oneshot::Receiver<HostAnswer> {
        let host = url["https://".len()..].split('/').next().unwrap();
        let (reply, answer) = Reply::new();
        let request = HostApprovalRequest {
            url: url.into(),
            host: host.into(),
            can_allow_for_project: project,
            reply,
        };
        approval.update(&Event::Report(SessionReport::HostApproval(request)));
        answer
    }

    #[test]
    fn a_host_is_allowed_for_the_session_or_the_project_or_denied() {
        let mut approval = Approval::default();
        let mut session = ask_host(&mut approval, "https://a.rs/", true);
        let mut project = ask_host(&mut approval, "https://b.rs/", true);
        let mut denied = ask_host(&mut approval, "https://c.rs/", true);
        let answered = KeyOutcome::Act(Action::ApprovalAnswered);

        assert_eq!(approval.key(key(KeyCode::Char('s'))), answered);
        assert_eq!(approval.key(key(KeyCode::Char('P'))), answered);
        assert_eq!(approval.key(key(KeyCode::Esc)), answered);

        assert_eq!(session.try_recv(), Ok(HostAnswer::AllowForSession));
        assert_eq!(project.try_recv(), Ok(HostAnswer::AllowForProject));
        assert_eq!(denied.try_recv(), Ok(HostAnswer::Deny));
    }

    #[test]
    fn a_host_cannot_be_allowed_for_a_project_that_is_not_offered() {
        let mut approval = Approval::default();
        let mut asked = ask_host(&mut approval, "https://a.rs/", false);

        assert_eq!(approval.key(key(KeyCode::Char('p'))), KeyOutcome::Handled);
        assert_eq!(approval.key(key(KeyCode::Char('y'))), KeyOutcome::Handled);

        assert!(asked.try_recv().is_err());
    }

    #[test]
    fn questions_about_commands_and_hosts_are_answered_in_the_order_asked() {
        let mut approval = Approval::default();
        let mut host = ask_host(&mut approval, "https://a.rs/", true);
        let mut command = ask(&mut approval, "ls");

        let _ = approval.key(key(KeyCode::Char('s')));
        let _ = approval.key(key(KeyCode::Char('y')));

        assert_eq!(host.try_recv(), Ok(HostAnswer::AllowForSession));
        assert_eq!(command.try_recv(), Ok(Verdict::Allow));
    }

    #[test]
    fn a_host_question_shows_the_whole_url_and_the_choices() {
        let mut approval = Approval::default();
        let url = "https://docs.rs/htmd/latest/htmd/?search=convert";
        let _answer = ask_host(&mut approval, url, true);
        let shown = drawn(40, 10, |frame| approval.render(frame, frame.area()));
        assert_snapshot!(shown.backend());
    }

    #[test]
    fn a_host_question_with_no_project_offers_only_the_session() {
        let mut approval = Approval::default();
        let _answer = ask_host(&mut approval, "https://docs.rs/", false);
        let shown = screen(40, 9, |frame| approval.render(frame, frame.area()));
        let text = shown.join("\n");
        assert!(!text.contains("project"), "{shown:#?}");
    }

    #[test]
    fn the_reason_for_asking_is_shown_above_the_question() {
        let mut approval = Approval::default();
        let _answer = asked(&mut approval, "ls", Some("Outside the Sandbox."));
        let shown = screen(40, 9, |frame| approval.render(frame, frame.area()));
        let text = shown.join("\n");
        let note = text.find("Outside the Sandbox.").unwrap();
        assert!(note < text.find("Run `ls`?").unwrap(), "{shown:#?}");
    }
}
