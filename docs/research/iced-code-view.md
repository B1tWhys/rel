# iced 0.14 code display: built-ins and ceilings

Research notes for a syntax-highlighted read-only code view in `sstack_gui`.
Checked 2026-11-18 against the pinned versions, with every claim read in the
owning source.

Pinned versions, from `crates/gui/Cargo.toml` and the workspace `Cargo.lock`:
iced 0.14.0 with features `advanced`, `highlighter`, `markdown`, `tokio`;
syntect 5.3.0; two-face 0.4.5; cosmic-text 0.15.0. All iced links below point
at the `0.14.0` tag.

## 1. What the `highlighter` feature provides

The feature pulls in the `iced_highlighter` crate, re-exported as
`iced::highlighter`
([docs.rs](https://docs.rs/iced/0.14.0/iced/highlighter/index.html)). It is
syntect underneath, reached through two-face: the syntax set is
`two_face::syntax::extra_no_newlines()` and the themes are syntect's
`ThemeSet::load_defaults()`
([highlighter/src/lib.rs lines 15-19](https://github.com/iced-rs/iced/blob/0.14.0/highlighter/src/lib.rs#L15-L19)).

Languages. two-face ships the syntax definitions curated by the bat project,
about 140 syntaxes, where syntect's own default set has about 60; the
additions include TOML, TypeScript and Dockerfile
([two-face README](https://github.com/CosmicHorrorDev/two-face),
[docs.rs two_face::syntax](https://docs.rs/two-face/0.4.5/two_face/syntax/index.html)).
`Settings.token` is a file extension or language name, resolved with
`find_syntax_by_token` and falling back to plain text
([lib.rs lines 39-42](https://github.com/iced-rs/iced/blob/0.14.0/highlighter/src/lib.rs#L39-L42)).

Themes. Exactly five, as the closed enum `highlighter::Theme`:
SolarizedDark, Base16Mocha, Base16Ocean, Base16Eighties, InspiredGitHub
([lib.rs lines 276-292](https://github.com/iced-rs/iced/blob/0.14.0/highlighter/src/lib.rs#L276-L292)).
`Settings` only takes that enum, so a custom theme (or one derived from the
iced `Theme` palette) needs a custom `Highlighter` implementation passed to
`highlight_with`, not the stock one.

Consumers. Two widgets consume it, in different ways:

- `text_editor` takes a `Highlighter` directly:
  `.highlight(syntax, theme)` is sugar for
  `.highlight_with::<iced_highlighter::Highlighter>(settings, to_format)`
  ([widget/src/text_editor.rs lines 259-308](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/text_editor.rs#L259-L308)).
  `highlight_with` accepts any implementor of the
  `iced::advanced::text::Highlighter` trait
  ([core/src/text/highlighter.rs](https://github.com/iced-rs/iced/blob/0.14.0/core/src/text/highlighter.rs)).
- The `markdown` widget highlights fenced code blocks itself, using the
  public `iced_highlighter::Stream` API, and renders the result as
  `rich_text` spans
  ([widget/src/markdown.rs lines 440-500](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L440-L500)).
  Its code-block theme is hardcoded to `Theme::Base16Ocean`
  ([markdown.rs lines 454-456](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L454-L456)).

`rich_text` itself has no highlighter integration; it renders whatever spans
it is given
([widget/src/text/rich.rs](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/text/rich.rs)).

Incremental or whole-buffer. Line-incremental, by design of the trait: a
`Highlighter` is fed lines in sequence, is told the first changed line via
`change_line`, and re-highlights from there
([core/src/text/highlighter.rs lines 6-43](https://github.com/iced-rs/iced/blob/0.14.0/core/src/text/highlighter.rs#L6-L43)).
`iced_highlighter` snapshots syntect parse state every 50 lines and rewinds
to the nearest snapshot on a change
([lib.rs lines 21, 72-92](https://github.com/iced-rs/iced/blob/0.14.0/highlighter/src/lib.rs#L72-L92)).
The editor backend then only runs the highlighter up to the last visible
line, so off-screen text is highlighted lazily as it scrolls in
([graphics/src/text/editor.rs, `fn highlight`](https://github.com/iced-rs/iced/blob/0.14.0/graphics/src/text/editor.rs)).
For a read-only view the cost is one syntect pass over the viewport, resumed
on scroll. A theme or language change restarts from line 0
([lib.rs lines 59-70](https://github.com/iced-rs/iced/blob/0.14.0/highlighter/src/lib.rs#L59-L70)).

There is also `iced_highlighter::Stream`, a commit/reset variant for
append-only text
([lib.rs lines 143-201](https://github.com/iced-rs/iced/blob/0.14.0/highlighter/src/lib.rs#L143-L201)).
It is public, so a custom widget can use it without touching syntect
directly.

## 2. Built-ins vs custom, per requirement

Requirement by requirement, against `text_editor` first since it is the only
widget that highlights on its own.

Read-only display: yes, two grades. Without `on_action` the widget is
disabled: its `update` returns before handling any event, so there is no
selection, no scrolling, no interaction at all
([text_editor.rs lines 212-216, 689-691](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/text_editor.rs#L689-L691)).
For read-only with selection and copy, pass `on_action` and `perform` only
actions where `!action.is_edit()`; `is_edit` is true exactly for
`Action::Edit`
([core/src/text/editor.rs lines 94-99](https://github.com/iced-rs/iced/blob/0.14.0/core/src/text/editor.rs#L94-L99)).
Halloy gates on `is_edit` this way in its config editor
([config_editor.rs line 159](https://github.com/squidowl/halloy/blob/ce6da64abafe/src/buffer/config_editor.rs)).
One wart: a focused editor draws a blinking caret in the text color, and no
API hides it
([text_editor.rs lines 1021-1047](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/text_editor.rs#L1021-L1047)).

Gutter line numbers: no. `text_editor` exposes no per-line layout and no
gutter hook. A separate number column beside it only lines up while wrapping
is off and line height is uniform, and it cannot follow the editor's internal
scroll offset, which is not exposed.

Per-line background marks (added/changed lines): no. The whole style surface
is one `background`, one `border`, and colors for placeholder, value and
selection
([text_editor.rs lines 1423-1436](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/text_editor.rs#L1423-L1436)).
The highlighter channel cannot help either: a `Format` carries only an
optional color and font
([core/src/text/highlighter.rs lines 72-79](https://github.com/iced-rs/iced/blob/0.14.0/core/src/text/highlighter.rs#L72-L79)).
In contrast, a `rich_text` span can carry a background with a border, plus
padding, underline and strikethrough
([core/src/text.rs lines 379-556](https://github.com/iced-rs/iced/blob/0.14.0/core/src/text.rs#L379-L556)).

Programmatic scroll-to-line: partly. `Action::Scroll { lines }` is relative
only
([core/src/text/editor.rs lines 87-91](https://github.com/iced-rs/iced/blob/0.14.0/core/src/text/editor.rs#L87-L91)).
The absolute route is `Content::move_to(Cursor { position: Position { line, column }, .. })`,
new in 0.14
([text_editor.rs lines 417-423](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/text_editor.rs#L417-L423)):
it sets the cosmic-text cursor, and cosmic-text scrolls the cursor into view
on the next reshape
([cosmic-text 0.15.0, editor.rs lines 280-284](https://github.com/pop-os/cosmic-text/blob/0.15.0/src/edit/editor.rs#L280-L284)).
The caveats: it moves the visible caret, and it scrolls the minimum needed,
not line-to-top. Outside `text_editor`, a `scrollable` scrolls to an exact
pixel offset via the operations
`operation::scrollable::{scroll_to, scroll_by, snap_to}`
([core/src/widget/operation/scrollable.rs](https://github.com/iced-rs/iced/blob/0.14.0/core/src/widget/operation/scrollable.rs))
run with `iced::task::widget`
([runtime/src/task.rs lines 421-423](https://github.com/iced-rs/iced/blob/0.14.0/runtime/src/task.rs#L421-L423));
with wrapping off, the offset for a line is `line_index * line_height`.

Click targets: partly. `text_editor` publishes `Action::Click(Point)`; after
performing it, `Content::cursor()` yields the line and column
([core/src/text/editor.rs lines 199-220](https://github.com/iced-rs/iced/blob/0.14.0/core/src/text/editor.rs#L199-L220)),
so click-on-line is derivable. There is no hover metadata and no per-word
hit testing beyond that. `rich_text` does word-level targets properly: any
span can carry a `link` value, delivered through `on_link_click`, with hover
underline and pointer cursor
([rich.rs lines 140-150, 270-335](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/text/rich.rs#L140-L150)).

Horizontal scrolling: no in `text_editor`. Its only scroll action is
vertical (`Action::Scroll { lines }` is the sole scroll variant), and with
`wrapping(Wrapping::None)` long lines just clip. The built-in markdown
code block gets horizontal scrolling by putting the text in a
`scrollable` with `Direction::Horizontal`
([markdown.rs, `fn code_block`, lines 1418-1449](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L1418-L1449)).

Code folding: nothing anywhere in iced. With a per-line widget structure it
degenerates to not rendering the folded lines; inside `text_editor` it is
impossible without forking the widget.

## 3. The custom path, and what real apps do

iced itself ships the template. `markdown::code_block` renders a code block
as a `column` with one `rich_text` per line, inside a horizontally scrolling
`scrollable`, inside a styled `container`
([markdown.rs lines 1418-1449](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L1418-L1449)),
and produces those lines by feeding `iced_highlighter::Stream` one line at a
time and keeping the resulting spans
([markdown.rs lines 440-500](https://github.com/iced-rs/iced/blob/0.14.0/widget/src/markdown.rs#L440-L500)).
A standalone code view is the same shape with our own line model: highlight
once into `Vec<Vec<Span>>` (via `Stream`, or syntect directly, with two-face
already compiled into the binary), then compose per line. Gutter numbers
become a row per line, line marks become span backgrounds or a styled
container per line, folding is a filter over lines, and scroll-to-line is a
`scrollable` operation at `line_index * line_height`.

What existing apps do:

- Icebreaker, by iced's author, renders LLM chat with the `markdown` widget
  and overrides only `Viewer::code_block`, wrapping the stock block in
  `hover` to add a copy button
  ([src/ui/markdown.rs](https://github.com/hecrj/icebreaker/blob/f8dfaf1d39f1/src/ui/markdown.rs),
  MIT). Highlighting, streaming and horizontal scroll all come from iced.
- Halloy uses `text_editor` with `.highlight()` for its editable TOML config
  editor, filtering actions and adding custom key bindings
  ([src/buffer/config_editor.rs](https://github.com/squidowl/halloy/blob/ce6da64abafe/src/buffer/config_editor.rs)).
  For display text it wrote full custom widgets, because iced's `text` and
  `rich_text` have no selection: `selectable_text` is about 600 lines and
  `selectable_rich_text` about 1000
  ([src/widget/selectable_text.rs](https://github.com/squidowl/halloy/blob/ce6da64abafe/src/widget/selectable_text.rs),
  [src/widget/selectable_rich_text.rs](https://github.com/squidowl/halloy/blob/ce6da64abafe/src/widget/selectable_rich_text.rs)).
  Halloy is GPL-3.0, so those are a design reference, not code to copy.
- Sniffnet renders no code and does not use the highlighter (a GitHub code
  search of the repo finds zero `highlighter` hits).

On tree-sitter: nothing in iced integrates it. A tree-sitter highlighter
would plug into the same span-producing seam as syntect, at the cost of
bundling grammars; nothing about iced favors or hinders it. The syntect path
costs nothing extra here because iced's highlighter feature already compiles
two-face in.

## 4. Conclusion

The built-in path is `text_editor` + `.highlight()`. It yields a read-only,
selectable, syntax-highlighted view in a few lines, with viewport-lazy
highlighting and scroll-to-line via `Content::move_to`. It tops out
immediately at the rest of the list: no gutter, no per-line backgrounds, no
horizontal scroll, no folding, five fixed themes unless we write our own
`Highlighter`, and a caret that cannot be hidden. None of these have hooks;
each would mean forking the widget. The one thing it has that the custom
path lacks is cross-line text selection.

The least-regret architecture is the one iced itself uses for markdown code
blocks: highlight into per-line span lists (through `iced_highlighter::Stream`
or syntect + two-face directly, which also frees us from the five-theme
enum), render as a column of `rich_text` lines inside a `scrollable`. Every
planned niche feature is then plain widget composition: gutter and line
marks per line, folding as a line filter, click targets as span links,
scroll-to-line as a `scrollable::scroll_to` operation, horizontal scroll as
the scrollable's direction. The known future cost is selection and copy
across lines, which needs a halloy-style custom `Widget`; that cost exists
on the `text_editor` path too the moment any other ceiling forces a fork,
so the span-based view loses nothing and keeps every extension cheap.
