# rel

A native agent harness that starts minimal and is improved by using it to work on itself.

## Language

### Project

**rel**:
The name of this project, its crates and its binaries. The project was called sstack until December 2026, so older commit messages, branches and Sessions say sstack. Never use sstack as a name for anything new.
_Avoid_: sstack

### Conversation

**Session**:
One durable conversation between a person and the agent, recorded as an append-only log.
_Avoid_: Chat, thread, conversation

**Scratch Session**:
A Session that belongs to no project, so the model can reach the web but no files or commands, for questions unrelated to any project.
_Avoid_: Global session, standalone session

**Session Name**:
What a person knows a Session by: the name they gave it with `/rename`, or else a short summary of the first thing they said in it.
_Avoid_: Title, label

**Session Metadata**:
What is kept about a Session beside its log because it is not part of the conversation the model sees, such as its Session Name.
_Avoid_: Session info, sidecar

**Open Session**:
A Session the Running Harness has loaded and can run Turns in, as opposed to one that is only stored. A Running Harness can hold several Open Sessions at once.
_Avoid_: Active session, live session, loaded session

**Turn**:
One drain of admitted input in a Session, ending when the model and its tools have stopped. A Turn contains zero or more Steps.
_Avoid_: Round, exchange

**Step**:
One model request plus the tool executions caused by its response.
_Avoid_: Iteration, call

**Question**:
Something the model asks the person during a Turn, offering answers to choose from and room for their own, which holds up the Turn until they answer.
_Avoid_: Prompt, query, survey

### Models

**Provider**:
A service that serves models through an API. Sessions are never tied to one Provider.
_Avoid_: Backend, vendor

**Connection**:
A Provider paired with one set of credentials and the models to request from it. Each Session runs on one Connection at a time, which the person can change between Turns. Several Connections can use the same Provider.
_Avoid_: Account, profile

**Provider Payload**:
The exact data a Provider returned for a model response, kept unchanged inside that response's Session entry and only meaningful to that Provider.
_Avoid_: Raw blocks, vendor data

### Self-improvement

**Running Harness**:
The program currently executing a Session.
_Avoid_: The harness (when the Harness Source could be meant)

**Harness Source**:
The version-controlled code from which a Running Harness is built, and which the agent edits to improve it.
_Avoid_: The harness (when the Running Harness could be meant)

**Seed**:
The smallest Harness able to make a real change to its own Harness Source with no outside tool.
_Avoid_: MVP, prototype

### Interfaces

**Interface**:
The TUI or the GUI. When the person says "interface" without naming one, they mean the GUI.
_Avoid_: UI

**Interactive Mode**:
Running the Harness in a terminal so that a person works through the TUI, as opposed to Headless Mode.
_Avoid_: TUI mode

**Headless Mode**:
Running the Harness on one prompt given when it starts, with no interface and no person to answer questions.
_Avoid_: Batch mode, non-interactive mode

**TUI**:
The full-screen interface a person uses in a terminal.
_Avoid_: Terminal UI

**GUI**:
The windowed interface a person uses on the desktop.
_Avoid_: Desktop app, window

### GUI layout

**Layout**:
The tree of Panels that fills a GUI window.
_Avoid_: Arrangement, workspace

**Panel**:
Any node of the Layout: a Split Panel, a Tab Panel or a Content Panel.
_Avoid_: Pane, area, container

**Split Panel**:
A Panel that places its child Panels side by side or one above another.
_Avoid_: Split, divider

**Tab Panel**:
A Panel that shows one of its child Panels at a time, with a tab for each.
_Avoid_: Tab group, tabs, stack

**Content Panel**:
A Panel with no children, which shows one thing of its Panel Type. The person can change its Panel Type in place.
_Avoid_: Leaf, editor

**Panel Type**:
The kind of thing a Content Panel shows: a Sessions List, a Session View, a Coding Demo or a Build Info.
_Avoid_: Panel kind, editor type

**Sessions List**:
The Panel Type that lists the Sessions and highlights the one whose Session View last had focus. Every Sessions List shows the same Sessions with the same highlight.
_Avoid_: Sidebar, session picker

**Session View**:
The Panel Type that shows one Session and never switches to another. A Session has at most one Session View in a Layout.
_Avoid_: Session panel, session tab

**Empty Session View**:
A Session View with no Session yet. It gets one when the person submits a first prompt in it, which starts a Session, or chooses an existing Session from the list it shows.
_Avoid_: Blank session, new session view, placeholder

**Coding Demo**:
The Panel Type that shows one file from the Session on screen's Workspace, as a testbed for the code display.
_Avoid_: Code viewer, file viewer

**Build Info**:
The Panel Type that shows which build of rel is running and where it was built from.
_Avoid_: About panel, version panel

### Tools

**Workspace**:
The directory the model works in during a Session: the main checkout, or the Session's own worktree.
_Avoid_: Project root, workplace, working copy

**Protected Path**:
A path in the Workspace that the model can never see or change by any tool, such as a `.git` directory or a `.env` file.
_Avoid_: Hidden file, secret file

**Sandbox**:
The container a Session's shell commands run in without asking the person. It sees the Workspace, without its Protected Paths, and the crates the person has downloaded, which it cannot change. It has no network.
_Avoid_: Jail, container (when the Sandbox is meant)

**Approved Host**:
A web host the person has allowed the model to fetch pages from, for one Session or for every Session in the project. Approving a host never approves its subdomains, and a host appearing in search results does not approve it.
_Avoid_: Allowed domain, whitelist, trusted site

**Search Service**:
A web search service the model's searches go to, returning results without the pages themselves. It is separate from a Provider, which serves models.
_Avoid_: Search provider, search backend, search engine

### Input

**Draft**:
Text a person has typed but not submitted, along with where its cursor is.
_Avoid_: Buffer, pending input

**Queued Prompt**:
A prompt the person sent while a Turn was running, which waits for the agent to take it at the end of the current Step, or to start the next Turn on it if that Turn ends first.
_Avoid_: Pending message, interjection, steering

**Vim Input**:
Typing into a real nvim that runs behind the Harness, as opposed to the plain prompt. The nvim does all the editing, and the Harness only passes keys in and draws what comes back.
_Avoid_: Vim mode, vim emulation

### Commands

**Human Command**:
A slash-prefixed instruction a person gives the Harness directly, which never reaches the model.
_Avoid_: Skill, slash command

**Skill**:
A directory of instructions for the model, described by its `SKILL.md`, that a project or a person keeps in an `.agents/skills` directory shared with other agent tools. A person can run one by typing `/` and its name.
_Avoid_: Plugin, Human Command

**Skill Scope**:
Where a Skill was found: the project, a directory nested inside it, or the person's own Skills. A Skill's name shows its Scope, as in `personal:writing-prose`, only when another Skill shares the name.
_Avoid_: Source, level, workspace

**Rebuild**:
Building the Harness Source from the main checkout or from a Session's worktree and, only if that succeeds, relaunching into the result. A person can ask for one inside a Session or from the command line.
_Avoid_: Restart, reload
