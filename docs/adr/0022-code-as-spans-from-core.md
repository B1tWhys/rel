# Code reaches the interfaces as kind-tagged spans from core

The GUI is getting panels that show code, starting with the CodingDemo Panel Type. Core turns a file's text into lines of spans, each span tagged with a semantic kind and its position in the file, and the types live in `protocol`. An interface maps each kind to a color and draws the spans itself; it never runs a highlighter of its own.

We chose this over iced's built-in path, `text_editor` with its syntect highlighter, because that path stops at highlighted read-only text: it has no hooks for a gutter, per-line backgrounds, horizontal scrolling or click targets, and it cannot hide its caret. `docs/research/iced-code-view.md` records the survey. With spans, those become plain composition: a gutter is a column of line numbers, a change mark is a span style, and a click target is a span that knows its position. The planned follow-ons need the positions too: go-to-definition and hover send a file position to a language server, and vim motions come back as a cursor position to draw.

We also chose kinds over resolved colors. Core applying a color theme would bake presentation into core and serve a TUI badly, since a terminal maps to its own palette. A kind is also the shape language-server semantic tokens arrive in, so they can join the same model later.
