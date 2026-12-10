//! What has been said in a Session, as the window shows it.
//!
//! The TUI's `Transcript` and the CLI's `describe.rs` turn the same reports into words, and parts
//! of this module look much like them, such as the joining of streamed text. By
//! `judging-duplicate-code` they are not duplicate: a change to how one interface presents a
//! Session is not a bug in the other, and the GUI is expected to present tool calls and reasoning
//! differently once it gets a visual style (ADR-0009). So the GUI keeps its own copy and its own
//! words.

mod reply;

use std::collections::HashMap;

use iced::alignment::Vertical;
use iced::widget::{Text, button, column, container, hover, row, text};
use iced::{Element, Fill, Font};
use lucide_icons::Icon;
use rel::protocol::{AgentEvent, Question, Replayed, SessionReport, ToolCallSummary, TurnEnd};
use serde_json::Value;

use crate::asked::{Asked, Asking, Controls};
use crate::hint::hint;
use crate::theme;

pub use self::reply::Reply;

/// Space between the parts of the transcript, and around what the person said inside its panel,
/// in logical pixels.
const SPACING: f32 = 10.0;

/// The size of the model's answers, in logical pixels, which is iced's default text size.
const TEXT_SIZE: f32 = 16.0;

/// The size of text that matters less than the answers around it, such as what the model thought,
/// in logical pixels.
const ASIDE_SIZE: f32 = 14.0;

/// The size of a tool call's words, in logical pixels, small enough that a call reads as a note
/// beside the conversation rather than as another answer.
const TOOL_TEXT_SIZE: f32 = 14.0;

/// The most characters of one value shown in a collapsed tool call, so that its abridged form
/// stays on one line.
const ABRIDGED_CHARS: usize = 80;

/// The most fields of a tool call's JSON object shown in a collapsed tool call. The rest are
/// counted, not listed.
const ABRIDGED_FIELDS: usize = 3;

/// The size of the copy button's icon, in logical pixels, small enough that the button fits
/// beside a single line of text.
const COPY_ICON_SIZE: f32 = 14.0;

/// The room around the copy button's icon, in logical pixels.
const COPY_PADDING: f32 = 1.0;

/// How far the copy button sits from the top right corner of its block, in logical pixels, so
/// that it does not touch the edge.
const COPY_INSET: f32 = 4.0;

/// The Session as it unfolds in the window: what the Session held when it opened, what the
/// person sent, what the model thought and replied, the tools it called and the questions about
/// them, the model's Questions, and what the window tells the person.
#[derive(Debug, Default)]
pub struct Transcript {
    /// Everything shown, oldest first.
    blocks: Vec<Block>,
}

/// What pressing things in the transcript sends to the window.
#[derive(Debug, Clone)]
pub struct Handlers<Message> {
    /// Sent when the person answers an open question about a shell command, with the answer they
    /// chose.
    pub answer: fn(ApprovalAnswer) -> Message,
    /// Sent when the person asks to try a landing by Rebuilding the Session's worktree, as the
    /// Rebuild worktree button does.
    pub try_it: fn() -> Message,
    /// Sent when the person clicks a link in a reply, with the link's address.
    pub open: fn(String) -> Message,
    /// Sent when the person presses the copy button beside a part of the transcript, with the
    /// text to put on the clipboard.
    pub copy: fn(String) -> Message,
    /// Sent when the person clicks a tool call's header, with the call's place in the transcript,
    /// to show its whole input or hide it again.
    pub toggle_tool: fn(usize) -> Message,
    /// Sent by the controls of the model's open Questions.
    pub questions: Controls<Message>,
}

/// One part of the transcript.
#[derive(Debug, PartialEq, Eq)]
pub enum Block {
    /// What the person sent.
    Prompt(String),
    /// The model's reply in one Step, as much of it as has arrived.
    Reply(Reply),
    /// The model's summarized thinking in one Step, as much of it as has arrived.
    Reasoning(String),
    /// A tool call the model made.
    Tool {
        /// Which tool, with what input.
        call: ToolCallSummary,
        /// The call's input in the forms the transcript draws, worked out once since the input
        /// never changes after the call arrives and drawing happens on every pass.
        shown: ShownInput,
        /// Whether the call failed. A call still running has not failed.
        failed: bool,
        /// Whether the person expanded the call to see its whole input. Calls start collapsed,
        /// since the input is detail that gets in the way of the conversation.
        expanded: bool,
        /// The question whether the call's command may run, if the person was asked.
        approval: Option<Approval>,
    },
    /// A set of the model's Questions, and what became of them.
    Questions(Asked),
    /// Something the window tells the person, such as how a Turn ended or why it could not do
    /// what they asked.
    Notice(String),
}

/// A tool call's input in the two forms the transcript draws it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShownInput {
    /// The input cut to one line, for the call's header.
    abridged: String,
    /// The whole input, pretty printed, for the call once the person expands it.
    pretty: String,
}

impl ShownInput {
    /// Works out both drawn forms of `call`'s input.
    pub fn new(call: &ToolCallSummary) -> Self {
        Self {
            abridged: abridged(call),
            pretty: pretty(&call.input),
        }
    }
}

/// A question to the person whether a tool call may go ahead, and what became of it.
///
/// Once answered it shows as a word on its tool call's line, but the transcript keeps the whole
/// question, so that a later change can show it again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approval {
    /// What the person is asked to allow.
    pub asked: Approving,
    /// Where the question stands.
    pub decision: Decision,
}

/// What a tool call asks the person to allow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Approving {
    /// Running a shell command on the host.
    Command {
        /// The command, exactly as it would run.
        command: String,
        /// Why the person is asked, if the asker said.
        note: Option<String>,
        /// Whether the person may choose to run the command in the Sandbox instead.
        can_run_in_sandbox: bool,
    },
    /// Fetching a web page from a host that is not yet an Approved Host.
    Fetch {
        /// The whole URL, whose path and query show what the fetch would send.
        url: String,
        /// The host an approval would cover.
        host: String,
        /// Whether the person may approve the host for every Session in the project.
        can_allow_for_project: bool,
    },
}

/// How the person answered a question whether a tool call may go ahead. Each question offers
/// only some of these.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalAnswer {
    /// Let it go ahead: run the command on the host, or make the host an Approved Host for this
    /// Session.
    Allow,
    /// Make the host an Approved Host for every Session in the project.
    AllowForProject,
    /// Do not let it go ahead.
    Deny,
    /// Run the command in the Sandbox instead of on the host.
    RunInSandbox,
}

/// Where a question whether a tool call may go ahead stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// The question waits for the person.
    Open,
    /// The person let the call go ahead.
    Allowed,
    /// The person made the host an Approved Host for the whole project.
    AllowedForProject,
    /// The person refused the call.
    Denied,
    /// The person sent the command to the Sandbox instead of the host.
    Sandboxed,
    /// The Turn ended before the person answered, which refuses the call.
    Unanswered,
}

impl Transcript {
    /// Shows what the person sent.
    pub fn prompt(&mut self, text: String) {
        self.blocks.push(Block::Prompt(text));
    }

    /// Tells the person `words`.
    pub fn notice(&mut self, words: String) {
        self.blocks.push(Block::Notice(words));
    }

    /// Shows what core reported, returning whether the transcript changed.
    ///
    /// The entries of [`SessionReport::Resumed`] go before everything already shown, since they
    /// happened before the window opened.
    pub fn report(&mut self, report: &SessionReport) -> bool {
        match report {
            SessionReport::Resumed(entries) => self.resume(entries),
            SessionReport::Agent(event) => self.agent(event),
            SessionReport::TurnEnded(outcome) => self.ended(outcome.as_ref().map(|end| *end)),
            SessionReport::Notice(words) => {
                self.notice(words.clone());
                true
            }
            SessionReport::Approval(request) => self.ask(Approving::Command {
                command: request.command.clone(),
                note: request.note.clone(),
                can_run_in_sandbox: request.can_run_in_sandbox,
            }),
            SessionReport::HostApproval(request) => self.ask(Approving::Fetch {
                url: request.url.clone(),
                host: request.host.clone(),
                can_allow_for_project: request.can_allow_for_project,
            }),
            SessionReport::Question(request) => {
                self.questions(request.questions.clone());
                true
            }
            _ => false,
        }
    }

    /// Notes the person's answer to the oldest open question about a tool call.
    pub fn answered(&mut self, answer: ApprovalAnswer) {
        let decision = match answer {
            ApprovalAnswer::Allow => Decision::Allowed,
            ApprovalAnswer::AllowForProject => Decision::AllowedForProject,
            ApprovalAnswer::Deny => Decision::Denied,
            ApprovalAnswer::RunInSandbox => Decision::Sandboxed,
        };
        if let Some(approval) = self.open_approvals().next() {
            approval.decision = decision;
        }
    }

    /// Returns the oldest set of the model's Questions still open, to work on or settle.
    pub fn open_questions(&mut self) -> Option<&mut Asked> {
        self.open_asked().next()
    }

    /// Puts `questions` to the person, in the place they had if a Rebuild put them off and the
    /// Turn now asks them again.
    fn questions(&mut self, questions: Vec<Question>) {
        let put_off = self.blocks.iter_mut().find_map(|block| match block {
            Block::Questions(asked) if asked.state == Asking::PutOff => Some(asked),
            _ => None,
        });
        match put_off {
            Some(asked) => asked.state = Asking::Open,
            None => self.blocks.push(Block::Questions(Asked::new(questions))),
        }
    }

    /// Returns every set of the model's Questions still open, oldest first.
    fn open_asked(&mut self) -> impl Iterator<Item = &mut Asked> {
        self.blocks.iter_mut().filter_map(|block| match block {
            Block::Questions(asked) if asked.state == Asking::Open => Some(asked),
            _ => None,
        })
    }

    /// Returns the last thing the person sent, if any, to send it again.
    pub fn last_prompt(&self) -> Option<&str> {
        self.blocks.iter().rev().find_map(|block| match block {
            Block::Prompt(text) => Some(text.as_str()),
            _ => None,
        })
    }

    /// Returns everything shown, oldest first.
    #[cfg(test)]
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// Draws the transcript, one block under another, with the model's replies formatted as
    /// Markdown. What the person said stands in a panel, and what the model thought or said on its
    /// way to an answer is smaller and muted, so that its answers stand out. A copy button appears
    /// at the right edge of each block the pointer is over, over the text, except the model's
    /// Questions. What the person presses in it sends what `handlers` says.
    pub fn view<'a, Message: Clone + 'a>(
        &'a self,
        handlers: &Handlers<Message>,
    ) -> Element<'a, Message> {
        let drawn = self.blocks.iter().enumerate().map(|(index, block)| {
            let drawn = match block {
                Block::Reply(reply) if self.interim(index) => reply.aside(handlers.open),
                _ => block.view(handlers, index),
            };
            copyable(drawn, block.copied(), handlers.copy)
        });
        column(drawn).spacing(SPACING).into()
    }

    /// Expands or collapses the tool call at `index`.
    pub fn toggle_tool(&mut self, index: usize) {
        if let Some(Block::Tool { expanded, .. }) = self.blocks.get_mut(index) {
            *expanded = !*expanded;
        }
    }

    /// Returns whether the reply at `index` was said on the way to an answer rather than being
    /// one, because the model called a tool after it and then answered in the same Step. A reply
    /// still arriving counts as an answer until the answer after its tool call arrives. A reply
    /// before a tool call that ends the Turn, such as a summary before the last tool call, stays
    /// an answer too.
    pub fn interim(&self, index: usize) -> bool {
        let after = self.blocks.get(index + 1..).unwrap_or_default();
        // Thinking and notices can come between a Step's reply and its tool calls, or between
        // Steps, so they say nothing either way.
        let mut tool_seen = false;
        for block in after {
            match block {
                Block::Reasoning(_) | Block::Notice(_) => {}
                Block::Tool { .. } => tool_seen = true,
                Block::Reply(_) => return tool_seen,
                Block::Questions(_) if tool_seen => {}
                Block::Prompt(_) | Block::Questions(_) => return false,
            }
        }
        false
    }

    /// Shows something that happened during a Turn, returning whether the transcript changed.
    fn agent(&mut self, event: &AgentEvent) -> bool {
        match event {
            AgentEvent::Text(piece) => return self.reply(piece),
            AgentEvent::Reasoning(piece) => self.reasoning(piece),
            AgentEvent::ToolStarted(call) => self.tool(call.clone()),
            AgentEvent::ToolFinished { is_error, .. } => {
                return *is_error && self.last_tool_failed();
            }
            AgentEvent::Admitted(text) => self.prompt(text.clone()),
            AgentEvent::ContextNearLimit { used, limit } => {
                self.notice(format!(
                    "the context window is {used} of {limit} tokens full, so start a new \
                     Session soon"
                ));
            }
        }
        true
    }

    /// Adds `piece` to the reply that is arriving, or starts one, returning whether the
    /// transcript changed. An empty piece, as a response with no text before its tool calls
    /// can bring, starts no reply.
    fn reply(&mut self, piece: &str) -> bool {
        if piece.is_empty() {
            return false;
        }
        if let Some(Block::Reply(reply)) = self.blocks.last_mut() {
            reply.push_str(piece);
        } else {
            self.blocks.push(Block::Reply(piece.into()));
        }
        true
    }

    /// Adds `piece` to the reasoning that is arriving, or starts some.
    fn reasoning(&mut self, piece: &str) {
        if let Some(Block::Reasoning(reasoning)) = self.blocks.last_mut() {
            reasoning.push_str(piece);
        } else {
            self.blocks.push(Block::Reasoning(piece.to_owned()));
        }
    }

    /// Shows a tool call, which has not failed yet and starts collapsed to its abridged form.
    fn tool(&mut self, call: ToolCallSummary) {
        self.blocks.push(Block::Tool {
            shown: ShownInput::new(&call),
            call,
            failed: false,
            expanded: false,
            approval: None,
        });
    }

    /// Asks the person to allow `asked` on the newest tool call, which is the one asking,
    /// returning whether there was a call to put it on. Tools run one at a time, and each is
    /// shown before it runs.
    fn ask(&mut self, asked: Approving) -> bool {
        let newest = self.blocks.iter_mut().rev().find_map(|block| match block {
            Block::Tool { approval, .. } => Some(approval),
            _ => None,
        });
        let approval = Approval {
            asked,
            decision: Decision::Open,
        };
        newest.map(|asked| *asked = Some(approval)).is_some()
    }

    /// Returns the questions about commands that still wait for the person, oldest first.
    fn open_approvals(&mut self) -> impl Iterator<Item = &mut Approval> {
        self.blocks.iter_mut().filter_map(|block| match block {
            Block::Tool {
                approval: Some(approval),
                ..
            } if approval.decision == Decision::Open => Some(approval),
            _ => None,
        })
    }

    /// Marks the newest tool call as failed, returning whether there was one. Tools run one at a
    /// time, so the call that finished is the newest.
    fn last_tool_failed(&mut self) -> bool {
        let newest = self.blocks.iter_mut().rev().find_map(|block| match block {
            Block::Tool { failed, .. } => Some(failed),
            _ => None,
        });
        newest.map(|failed| *failed = true).is_some()
    }

    /// Notes how a Turn ended or the error that stopped it, returning whether the transcript
    /// changed. Questions the Turn left open, of either kind, are marked unanswered. If a
    /// Rebuild put them off instead, they show as they did before they were asked, until the
    /// Turn asks them again.
    fn ended(&mut self, outcome: Result<TurnEnd, &String>) -> bool {
        let lapsed = if outcome == Ok(TurnEnd::PutOff) {
            self.put_off_open()
        } else {
            self.lapse_open()
        };
        let words = match outcome {
            Ok(end) => turn_end_text(end).map(str::to_owned),
            Err(error) => Some(format!("the Turn failed: {error}")),
        };
        words.map(|words| self.notice(words)).is_some() || lapsed
    }

    /// Marks every question still open, of either kind, as unanswered, returning whether there
    /// was one.
    fn lapse_open(&mut self) -> bool {
        let mut lapsed = false;
        for approval in self.open_approvals() {
            approval.decision = Decision::Unanswered;
            lapsed = true;
        }
        for asked in self.open_asked() {
            asked.state = Asking::Unanswered;
            lapsed = true;
        }
        lapsed
    }

    /// Hides every question still open, of either kind, because a Rebuild put it off, returning
    /// whether there was one. A tool call goes back to its line alone, and the model's Questions
    /// keep what the person had chosen, in case the Turn asks them again in this run.
    fn put_off_open(&mut self) -> bool {
        let mut put_off = false;
        for block in &mut self.blocks {
            match block {
                Block::Tool { approval, .. }
                    if approval
                        .as_ref()
                        .is_some_and(|open| open.decision == Decision::Open) =>
                {
                    *approval = None;
                }
                Block::Questions(asked) if asked.state == Asking::Open => {
                    asked.state = Asking::PutOff;
                }
                _ => continue,
            }
            put_off = true;
        }
        put_off
    }

    /// Shows the Turns the Session already held, before everything already shown, returning
    /// whether it held any.
    ///
    /// The Session does not record the model's thinking or errors that stopped a Turn, so those
    /// are missing. Tool calls left unfinished by a cancelled Turn show as failed. A Turn that a
    /// Rebuild put off shows as it was before.
    fn resume(&mut self, shown: &[Replayed]) -> bool {
        let mut earlier = Self::default();
        let mut calls = HashMap::new();
        for replayed in shown {
            earlier.replay(replayed, &mut calls);
        }
        self.blocks.splice(0..0, earlier.blocks);
        !shown.is_empty()
    }

    /// Shows one thing a resumed Session holds. `calls` holds where the block of each tool call
    /// shown so far is, so that its result can mark it failed.
    fn replay<'a>(&mut self, replayed: &'a Replayed, calls: &mut HashMap<&'a str, usize>) {
        match replayed {
            Replayed::Prompt(text) => self.prompt(text.clone()),
            Replayed::Reply(text) => {
                self.reply(text);
            }
            Replayed::ToolStarted { id, call } => {
                calls.insert(id, self.blocks.len());
                self.tool(call.clone());
            }
            Replayed::ToolFinished { id, is_error } => {
                self.replay_result(calls.get(id.as_str()), *is_error);
            }
            Replayed::TurnEnded(end) => self.replay_end(*end),
        }
    }

    /// Marks the tool call whose block is at `index` as failed, if it is shown and `is_error`.
    fn replay_result(&mut self, index: Option<&usize>, is_error: bool) {
        let block = index.and_then(|index| self.blocks.get_mut(*index));
        if let (Some(Block::Tool { failed, .. }), true) = (block, is_error) {
            *failed = true;
        }
    }

    /// Notes how a recorded Turn ended, if that needs saying.
    fn replay_end(&mut self, end: TurnEnd) {
        self.ended(Ok(end));
    }
}

impl Block {
    /// Draws this part of the transcript: a reply as an answer formatted as Markdown, what the
    /// person said in a panel, thinking muted, and everything else as plain text, with a label for
    /// any kind of block that could be mistaken for a reply. What the person presses in it sends
    /// what `handlers` says.
    fn view<'a, Message: Clone + 'a>(
        &'a self,
        handlers: &Handlers<Message>,
        index: usize,
    ) -> Element<'a, Message> {
        match self {
            Self::Prompt(prompt) => container(text(prompt))
                .padding(SPACING)
                .width(Fill)
                .style(theme::panel)
                .into(),
            Self::Reply(reply) => reply.view(handlers.open),
            Self::Reasoning(thought) => aside(format!("Thinking: {thought}")),
            Self::Tool {
                call,
                shown,
                failed,
                expanded,
                approval,
            } => ToolCall {
                call,
                shown,
                failed: *failed,
                approval: approval.as_ref(),
                expanded: *expanded,
            }
            .view(handlers, index),
            Self::Questions(asked) => asked.view(&handlers.questions),
            Self::Notice(words) => text(format!("Note: {words}")).into(),
        }
    }
}

impl Block {
    /// Returns the text that copying this part of the transcript puts on the clipboard, without
    /// the label it is drawn with: a reply as the Markdown the model sent, and a tool call as its
    /// input. The model's Questions have none, since they cannot be copied.
    pub fn copied(&self) -> Option<&str> {
        match self {
            Self::Prompt(words) | Self::Reasoning(words) | Self::Notice(words) => Some(words),
            Self::Reply(reply) => Some(reply.source()),
            Self::Tool { call, .. } => Some(&call.input),
            Self::Questions(_) => None,
        }
    }
}

/// Draws `drawn` with a copy button overlaid at its right edge while the pointer is over it,
/// which sends what `copy` makes of `words`. Without `words`, nothing is overlaid.
fn copyable<'a, Message: Clone + 'a>(
    drawn: Element<'a, Message>,
    words: Option<&'a str>,
    copy: fn(String) -> Message,
) -> Element<'a, Message> {
    let base = container(drawn).width(Fill).clip(true);
    let Some(words) = words else {
        return base.into();
    };
    let icon = Text::from(Icon::Copy).size(COPY_ICON_SIZE);
    let press = button(icon)
        .padding(COPY_PADDING)
        .style(button::text)
        .on_press_with(move || copy(words.to_owned()));
    hover(
        base,
        container(hint(press, "Copy"))
            .align_right(Fill)
            .padding(COPY_INSET),
    )
}

impl Approving {
    /// Draws the open question: why the person is asked, what exactly would happen, as the
    /// whole command or URL, and the buttons that send the answer the person chose. Only the
    /// choices the asker offers have buttons. A question from the tool that lands a Session's
    /// commits also offers to try it by Rebuilding the worktree, which `handlers.try_it` sends.
    fn view<'a, Message: Clone + 'a>(
        &'a self,
        handlers: &Handlers<Message>,
        landing: bool,
    ) -> Element<'a, Message> {
        let (heading, shown, choices) = match self {
            Self::Command {
                command,
                note,
                can_run_in_sandbox,
            } => Self::command_question(
                handlers,
                &CommandQuestion {
                    command,
                    note: note.as_deref(),
                    can_run_in_sandbox: *can_run_in_sandbox,
                    landing,
                },
            ),
            Self::Fetch {
                url,
                host,
                can_allow_for_project,
            } => Self::fetch_question(
                handlers,
                &FetchQuestion {
                    url,
                    host,
                    can_allow_for_project: *can_allow_for_project,
                },
            ),
        };
        let mut choices = choices;
        choices.push(choice(handlers, "Deny", ApprovalAnswer::Deny));
        column![]
            .push(heading.map(text))
            .push(text(shown).font(Font::MONOSPACE))
            .push(row(choices).spacing(SPACING))
            .spacing(SPACING)
            .into()
    }

    /// Returns the heading, the command, and the answer buttons that come before Deny in the
    /// question about running a command.
    fn command_question<'a, Message: Clone + 'a>(
        handlers: &Handlers<Message>,
        question: &CommandQuestion<'a>,
    ) -> (Option<String>, &'a str, Vec<Element<'a, Message>>) {
        let mut choices = vec![choice(handlers, "Allow", ApprovalAnswer::Allow)];
        if question.can_run_in_sandbox {
            choices.push(choice(
                handlers,
                "Run in sandbox",
                ApprovalAnswer::RunInSandbox,
            ));
        }
        if question.landing {
            choices.push(button("Try it").on_press((handlers.try_it)()).into());
        }
        (question.note.map(str::to_owned), question.command, choices)
    }

    /// Returns the heading, the URL, and the answer buttons that come before Deny in the
    /// question about fetching from a host.
    fn fetch_question<'a, Message: Clone + 'a>(
        handlers: &Handlers<Message>,
        question: &FetchQuestion<'a>,
    ) -> (Option<String>, &'a str, Vec<Element<'a, Message>>) {
        let mut choices = vec![choice(
            handlers,
            "Allow for this Session",
            ApprovalAnswer::Allow,
        )];
        if question.can_allow_for_project {
            choices.push(choice(
                handlers,
                "Allow for this project",
                ApprovalAnswer::AllowForProject,
            ));
        }
        (
            Some(format!("Fetch from {}?", question.host)),
            question.url,
            choices,
        )
    }
}

/// The fields of an open question about running a command, grouped because drawing them
/// together needs them all at once.
struct CommandQuestion<'a> {
    /// The command, exactly as it would run.
    command: &'a str,
    /// Why the person is asked, if the asker said.
    note: Option<&'a str>,
    /// Whether the person may choose to run the command in the Sandbox instead.
    can_run_in_sandbox: bool,
    /// Whether the command is the tool that lands a Session's commits.
    landing: bool,
}

/// The fields of an open question about fetching from a host, grouped because drawing them
/// together needs them all at once.
struct FetchQuestion<'a> {
    /// The whole URL, whose path and query show what the fetch would send.
    url: &'a str,
    /// The host an approval would cover.
    host: &'a str,
    /// Whether the person may approve the host for every Session in the project.
    can_allow_for_project: bool,
}

/// Returns the button that answers an open question about a tool call with `chosen`.
fn choice<'a, Message: Clone + 'a>(
    handlers: &Handlers<Message>,
    label: &'static str,
    chosen: ApprovalAnswer,
) -> Element<'a, Message> {
    button(label).on_press((handlers.answer)(chosen)).into()
}

impl Decision {
    /// Returns the word that marks an answered question on its tool call's line. An open
    /// question has none, since it shows in full.
    fn label(self) -> Option<&'static str> {
        match self {
            Self::Open => None,
            Self::Allowed => Some("allowed"),
            Self::AllowedForProject => Some("allowed for project"),
            Self::Denied => Some("denied"),
            Self::Sandboxed => Some("sandboxed"),
            Self::Unanswered => Some("not answered"),
        }
    }
}

/// Draws `words` as an aside, smaller and dimmer than the answers around it.
fn aside<'a, Message: 'a>(words: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(words).size(ASIDE_SIZE).style(theme::muted).into()
}

/// One tool call, as the transcript draws it: the tool, whether it failed, whether its whole
/// input is shown, and any question about its command.
#[derive(Clone, Copy)]
struct ToolCall<'a> {
    /// Which tool, with what input.
    call: &'a ToolCallSummary,
    /// The call's input in the forms the transcript draws.
    shown: &'a ShownInput,
    /// Whether the call failed.
    failed: bool,
    /// Whether the person expanded the call to see its whole input.
    expanded: bool,
    /// The question whether the call's command may run, if the person was asked.
    approval: Option<&'a Approval>,
}

impl<'a> ToolCall<'a> {
    /// Draws the call in its own box: a header that shows it abridged, and below the header its
    /// whole input, pretty printed, once the person expanded it. An open question about the call
    /// shows below the header in full, since the person must answer it. Pressing the header sends
    /// what `handlers.toggle_tool` makes of the call's place, and pressing an answer button sends
    /// what `handlers.answer` makes of the choice.
    fn view<Message: Clone + 'a>(
        self,
        handlers: &Handlers<Message>,
        index: usize,
    ) -> Element<'a, Message> {
        let header = tool_header(self, handlers, index);
        let mut drawn = column![header].spacing(SPACING);
        if self.expanded {
            drawn = drawn.push(
                text(self.shown.pretty.as_str())
                    .font(Font::MONOSPACE)
                    .size(TOOL_TEXT_SIZE),
            );
        }
        if let Some(open) = self
            .approval
            .filter(|approval| approval.decision == Decision::Open)
        {
            drawn = drawn.push(open.asked.view(handlers, self.call.name == "land"));
        }
        container(drawn)
            .padding(SPACING)
            .width(Fill)
            .style(theme::tool)
            .into()
    }
}

/// Draws the header of a tool call, which is one clickable line that shows the call abridged. The
/// chevron points right while the call is collapsed and down while it is expanded.
fn tool_header<'a, Message: Clone + 'a>(
    tool: ToolCall<'a>,
    handlers: &Handlers<Message>,
    index: usize,
) -> Element<'a, Message> {
    let chevron = Text::from(if tool.expanded {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    })
    .size(TOOL_TEXT_SIZE);
    let name = text(tool.call.name.clone())
        .font(Font::MONOSPACE)
        .size(TOOL_TEXT_SIZE);
    let mut words = row![chevron, name]
        .spacing(SPACING / 2.0)
        .align_y(Vertical::Center);
    let summary = tool.shown.abridged.as_str();
    if !summary.is_empty() {
        words = words.push(
            text(summary)
                .font(Font::MONOSPACE)
                .size(TOOL_TEXT_SIZE)
                .style(theme::muted),
        );
    }
    let decision = tool.approval.map(|approval| approval.decision);
    let mark = marks(tool.failed, decision);
    if !mark.is_empty() {
        words = words.push(
            text(mark)
                .font(Font::MONOSPACE)
                .size(TOOL_TEXT_SIZE)
                .style(theme::muted),
        );
    }
    button(words)
        .on_press((handlers.toggle_tool)(index))
        .padding(0)
        .width(Fill)
        .style(button::text)
        .into()
}

/// Returns `input` pretty printed when it is JSON, or `input` unchanged when it is not.
fn pretty(input: &str) -> String {
    serde_json::from_str::<Value>(input)
        .ok()
        .and_then(|value| serde_json::to_string_pretty(&value).ok())
        .unwrap_or_else(|| input.to_owned())
}

/// Returns the abridged form of a tool call's input: a few of its JSON fields with their values
/// cut short, or the input's first line when it is not a JSON object. An empty input abridges to
/// nothing.
fn abridged(call: &ToolCallSummary) -> String {
    let Ok(value) = serde_json::from_str::<Value>(&call.input) else {
        return preview_text(&call.input);
    };
    match value {
        Value::Object(fields) if fields.is_empty() => String::new(),
        Value::Object(fields) => {
            let mut shown = fields
                .iter()
                .take(ABRIDGED_FIELDS)
                .map(|(key, value)| format!("{key}: {}", value_preview(value)))
                .collect::<Vec<_>>()
                .join(", ");
            if fields.len() > ABRIDGED_FIELDS {
                shown.push_str(", ...");
            }
            shown
        }
        Value::String(words) => preview_text(&words),
        Value::Null => String::new(),
        other => preview_text(&other.to_string()),
    }
}

/// Returns the abridged form of one JSON value in a tool call's input, with long strings cut to
/// their first line and whole objects and arrays counted rather than listed.
fn value_preview(value: &Value) -> String {
    match value {
        Value::String(words) => preview_text(words),
        Value::Null => "null".to_owned(),
        Value::Bool(_) | Value::Number(_) => value.to_string(),
        Value::Array(items) => format!("[{}]", counted(items.len(), "item")),
        Value::Object(fields) => format!("{{{}}}", counted(fields.len(), "field")),
    }
}

/// Returns `count` followed by `word`, singular for one and plural otherwise.
fn counted(count: usize, word: &str) -> String {
    if count == 1 {
        format!("1 {word}")
    } else {
        format!("{count} {word}s")
    }
}

/// Returns the first line of `words`, cut to [`ABRIDGED_CHARS`] characters and marked with
/// `...` when more was left out.
fn preview_text(words: &str) -> String {
    let mut lines = words.lines();
    let first = lines.next().unwrap_or("").trim();
    let mut shown: String = first.chars().take(ABRIDGED_CHARS).collect();
    if first.chars().count() > ABRIDGED_CHARS || lines.next().is_some() {
        shown.push_str("...");
    }
    shown
}

/// Returns what goes after a tool call's summary to say how any question about it was answered
/// and whether it failed, such as `(denied, failed)`, or nothing if neither needs saying.
fn marks(failed: bool, decision: Option<Decision>) -> String {
    let words: Vec<&str> = decision
        .and_then(Decision::label)
        .into_iter()
        .chain(failed.then_some("failed"))
        .collect();
    if words.is_empty() {
        String::new()
    } else {
        format!("({})", words.join(", "))
    }
}

/// Describes how a Turn ended, if that needs saying.
fn turn_end_text(end: TurnEnd) -> Option<&'static str> {
    match end {
        // A Turn put off by a Rebuild comes back as it was, so its stop shows nothing.
        TurnEnd::Finished | TurnEnd::PutOff => None,
        TurnEnd::Truncated => Some("the reply stopped at the model's output limit"),
        TurnEnd::Refused => Some("the model declined this request"),
        TurnEnd::Cancelled => Some("the Turn was cancelled"),
        TurnEnd::Paused => Some("the Turn paused until rel runs again"),
    }
}

#[cfg(test)]
mod tests {
    use rel::agent::replay;
    use rel::protocol::AgentEvent;
    use rel::session::{AssistantEntry, Entry};

    use super::*;
    use crate::test_support::{bash_call, reply};

    /// Returns, for each reply in `transcript` in order, whether it was said on the way to an
    /// answer.
    fn interim_replies(transcript: &Transcript) -> Vec<bool> {
        let blocks = transcript.blocks();
        (0..blocks.len())
            .filter(|index| matches!(blocks[*index], Block::Reply(_)))
            .map(|index| transcript.interim(index))
            .collect()
    }

    /// Shows `events` in `transcript` as they happen during a Turn.
    fn happened(transcript: &mut Transcript, events: impl IntoIterator<Item = AgentEvent>) {
        for event in events {
            transcript.report(&SessionReport::Agent(event));
        }
    }

    #[test]
    fn a_reply_followed_by_a_tool_call_is_interim_and_the_last_reply_is_the_answer() {
        let mut transcript = Transcript::default();
        transcript.prompt("look".into());
        let read = ToolCallSummary {
            name: "read".into(),
            input: "{}".into(),
        };
        happened(
            &mut transcript,
            [
                AgentEvent::Text("Looking.".into()),
                AgentEvent::ToolStarted(read),
                AgentEvent::ToolFinished {
                    name: "read".into(),
                    is_error: false,
                },
                AgentEvent::Reasoning("found".into()),
                AgentEvent::Text("Found it.".into()),
            ],
        );
        assert_eq!(interim_replies(&transcript), [true, false]);
    }

    #[test]
    fn a_reply_before_a_tool_call_that_ends_the_turn_is_an_answer() {
        let mut transcript = Transcript::default();
        transcript.prompt("land".into());
        let land = ToolCallSummary {
            name: "land".into(),
            input: "{}".into(),
        };
        happened(
            &mut transcript,
            [
                AgentEvent::Text("Landed the work.".into()),
                AgentEvent::ToolStarted(land),
                AgentEvent::ToolFinished {
                    name: "land".into(),
                    is_error: false,
                },
            ],
        );
        assert_eq!(interim_replies(&transcript), [false]);
    }

    #[test]
    fn a_reply_before_a_tool_call_does_not_become_interim_across_a_prompt() {
        let mut transcript = Transcript::default();
        transcript.prompt("start".into());
        let read = ToolCallSummary {
            name: "read".into(),
            input: "{}".into(),
        };
        happened(
            &mut transcript,
            [
                AgentEvent::Text("Trying.".into()),
                AgentEvent::ToolStarted(read),
                AgentEvent::ToolFinished {
                    name: "read".into(),
                    is_error: false,
                },
            ],
        );
        transcript.prompt("next".into());
        happened(&mut transcript, [AgentEvent::Text("Done.".into())]);
        assert_eq!(interim_replies(&transcript), [false, false]);
    }

    #[test]
    fn questions_before_a_tool_make_the_reply_an_answer() {
        let mut transcript = Transcript::default();
        transcript.prompt("start".into());
        happened(&mut transcript, [AgentEvent::Text("Before.".into())]);
        transcript.questions(Vec::new());
        happened(
            &mut transcript,
            [
                AgentEvent::ToolStarted(ToolCallSummary {
                    name: "read".into(),
                    input: "{}".into(),
                }),
                AgentEvent::Text("After.".into()),
            ],
        );
        assert_eq!(interim_replies(&transcript), [false, false]);
    }

    #[test]
    fn questions_after_a_tool_do_not_hide_the_answer_that_follows_them() {
        let mut transcript = Transcript::default();
        transcript.prompt("start".into());
        happened(
            &mut transcript,
            [
                AgentEvent::Text("Before.".into()),
                AgentEvent::ToolStarted(ToolCallSummary {
                    name: "read".into(),
                    input: "{}".into(),
                }),
            ],
        );
        transcript.questions(Vec::new());
        happened(&mut transcript, [AgentEvent::Text("After.".into())]);
        assert_eq!(interim_replies(&transcript), [true, false]);
    }

    #[test]
    fn an_answer_stays_one_when_the_next_turn_starts_with_a_tool_call() {
        let looking = AssistantEntry {
            text: "Looking again.".into(),
            ..bash_call("ls")
        };
        let held = [
            Entry::User { text: "one".into() },
            Entry::Assistant(reply("Done.")),
            Entry::User { text: "two".into() },
            Entry::Assistant(bash_call("ls")),
            Entry::Assistant(looking),
            Entry::Assistant(reply("Still done.")),
        ];
        let mut transcript = Transcript::default();
        transcript.report(&SessionReport::Resumed(replay(&held)));
        assert_eq!(interim_replies(&transcript), [false, true, false]);
    }

    #[test]
    fn the_last_prompt_is_the_last_thing_the_person_sent_whatever_followed_it() {
        let mut transcript = Transcript::default();
        assert_eq!(transcript.last_prompt(), None);

        transcript.prompt("one".into());
        transcript.notice("the Turn failed".into());
        transcript.prompt("two".into());
        transcript.report(&SessionReport::Agent(AgentEvent::Text("reply".into())));

        assert_eq!(transcript.last_prompt(), Some("two"));
    }

    #[test]
    fn copying_a_block_takes_its_text_without_its_label() {
        let call = ToolCallSummary {
            name: "bash".into(),
            input: r#"{"command":"ls"}"#.into(),
        };
        let tool = Block::Tool {
            shown: ShownInput::new(&call),
            call,
            failed: true,
            expanded: false,
            approval: None,
        };
        let blocks = [
            Block::Prompt("look".into()),
            Block::Reply("**bold**".into()),
            Block::Reasoning("hmm".into()),
            tool,
            Block::Notice("down".into()),
            Block::Questions(Asked::new(vec![])),
        ];

        let copied: Vec<_> = blocks.iter().map(Block::copied).collect();

        let expected = [
            Some("look"),
            Some("**bold**"),
            Some("hmm"),
            Some(r#"{"command":"ls"}"#),
            Some("down"),
            None,
        ];
        assert_eq!(copied, expected);
    }

    #[test]
    fn a_tool_call_is_abridged_to_its_first_fields() {
        let call = ToolCallSummary {
            name: "read".into(),
            input: r#"{"path":"a.rs","offset":10,"limit":20,"extra":true}"#.into(),
        };

        let shown = abridged(&call);

        assert_eq!(shown, "path: a.rs, offset: 10, limit: 20, ...");
    }

    #[test]
    fn a_tool_call_with_an_empty_object_is_abridged_to_nothing() {
        let call = ToolCallSummary {
            name: "session_info".into(),
            input: "{}".into(),
        };

        assert_eq!(abridged(&call), "");
    }

    #[test]
    fn a_long_tool_value_is_cut_to_its_first_line() {
        let call = ToolCallSummary {
            name: "bash".into(),
            input: r#"{"command":"cat <<EOF\none\ntwo\nEOF"}"#.into(),
        };

        assert_eq!(abridged(&call), "command: cat <<EOF...");
    }

    #[test]
    fn tool_input_is_pretty_printed_when_it_is_json_and_left_alone_when_it_is_not() {
        let call = ToolCallSummary {
            name: "read".into(),
            input: r#"{"path":"a.rs"}"#.into(),
        };

        assert_eq!(pretty(&call.input), "{\n  \"path\": \"a.rs\"\n}");
        assert_eq!(pretty("not json"), "not json");
    }

    #[test]
    fn toggling_a_tool_call_changes_its_expanded_state() {
        let mut transcript = Transcript::default();
        transcript.tool(ToolCallSummary {
            name: "read".into(),
            input: "{}".into(),
        });

        transcript.toggle_tool(0);
        assert!(matches!(
            transcript.blocks(),
            [Block::Tool { expanded: true, .. }]
        ));

        transcript.toggle_tool(0);
        assert!(matches!(
            transcript.blocks(),
            [Block::Tool {
                expanded: false,
                ..
            }]
        ));
    }
}
