//! Splitting a file's text into lines of kind-tagged spans.

use std::ops::Range;
use std::path::Path;
use std::sync::OnceLock;

use syntect::parsing::{ParseState, ScopeStack, SyntaxReference, SyntaxSet};
use syntect::util::LinesWithEndings;

use super::kinds::kind_of;
use crate::protocol::{CodeLine, CodeSpan, SpanKind};

/// Returns the syntaxes files are recognized by, loaded once for the life of the process: the
/// bat project's set, the same one the GUI's transcript colors its code blocks with.
fn syntaxes() -> &'static SyntaxSet {
    /// The loaded set, which loading again would only copy.
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(two_face::syntax::extra_newlines)
}

/// Returns the lines of the file called `name`, which holds `text`, with every character in a
/// span tagged with what it is to the file's language. The name only helps recognize the
/// language; nothing is read from disk.
#[must_use]
pub fn highlight(name: &str, text: &str) -> Vec<CodeLine> {
    let set = syntaxes();
    let mut reader = Reader {
        parser: ParseState::new(language_of(set, name, text)),
        scopes: ScopeStack::new(),
        set,
    };
    let lines = LinesWithEndings::from(text).enumerate();
    lines
        .map(|(index, line)| reader.spans_of(line, index + 1))
        .collect()
}

/// Returns the language to read the file called `name` by: the one its extension names, or the
/// one the first line of `text` names, as a shebang does, or plain text when neither is known.
fn language_of<'s>(set: &'s SyntaxSet, name: &str, text: &str) -> &'s SyntaxReference {
    let extension = Path::new(name).extension().and_then(|ext| ext.to_str());
    let named = extension.and_then(|ext| set.find_syntax_by_extension(ext));
    named
        .or_else(|| set.find_syntax_by_first_line(text))
        .unwrap_or_else(|| set.find_syntax_plain_text())
}

/// A reader moving through one file, line by line: where its parser is and which scopes are
/// open around that place.
struct Reader<'s> {
    /// The parser, at its place in the file.
    parser: ParseState,
    /// The scopes open around the parser's place.
    scopes: ScopeStack,
    /// The syntaxes the file's language came from.
    set: &'s SyntaxSet,
}

impl Reader<'_> {
    /// Returns `line`, which ends in any line break it had, as the spans of the line numbered
    /// `number`, and moves past it.
    fn spans_of(&mut self, line: &str, number: usize) -> CodeLine {
        let mut collected = Collected {
            shown: line.trim_end_matches(['\n', '\r']),
            spans: Vec::new(),
        };
        let mut from = 0;
        for (to, op) in self.parser.parse_line(line, self.set).unwrap_or_default() {
            collected.push(from..to, kind_of(&self.scopes));
            from = from.max(to);
            let _ = self.scopes.apply(&op);
        }
        collected.push(from..line.len(), kind_of(&self.scopes));
        CodeLine {
            number,
            spans: collected.spans,
        }
    }
}

/// The spans of one line as they are collected, with the line they come from.
struct Collected<'l> {
    /// The line, without its line break.
    shown: &'l str,
    /// The spans collected so far.
    spans: Vec<CodeSpan>,
}

impl Collected<'_> {
    /// Adds the characters within `range`, tagged `kind`. The range is clipped to the line and
    /// left out when nothing remains, as when it only covered the line break.
    fn push(&mut self, range: Range<usize>, kind: SpanKind) {
        let to = range.end.min(self.shown.len());
        if range.start < to {
            self.spans.push(CodeSpan {
                text: self.shown[range.start..to].to_owned(),
                kind,
                start: range.start,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns the text and kind of every span of `lines`, flattened in order.
    fn flattened(lines: &[CodeLine]) -> Vec<(&str, SpanKind)> {
        let spans = lines.iter().flat_map(|line| &line.spans);
        spans.map(|span| (span.text.as_str(), span.kind)).collect()
    }

    /// Returns the kind of the first span among `lines` holding exactly `text`, which a test
    /// that calls this counts on there being.
    fn kind_of_text(lines: &[CodeLine], text: &str) -> SpanKind {
        let found = flattened(lines).into_iter().find(|(held, _)| *held == text);
        found.expect("the span should be there").1
    }

    #[test]
    fn rust_code_gets_keywords_strings_numbers_and_comments() {
        let code = "// says hi\nlet greeting = \"hi\";\nlet count = 42;\n";
        let lines = highlight("demo.rs", code);
        assert_eq!(kind_of_text(&lines, "let"), SpanKind::Keyword);
        assert_eq!(kind_of_text(&lines, "hi"), SpanKind::String);
        assert_eq!(kind_of_text(&lines, "42"), SpanKind::Number);
        assert_eq!(kind_of_text(&lines, " says hi"), SpanKind::Comment);
    }

    #[test]
    fn spans_carry_their_place_and_rebuild_their_line() {
        let lines = highlight("demo.rs", "let n = 1;\n");
        let mut rebuilt = String::new();
        for span in &lines[0].spans {
            assert_eq!(span.start, rebuilt.len());
            rebuilt.push_str(&span.text);
        }
        assert_eq!(rebuilt, "let n = 1;");
    }

    #[test]
    fn lines_count_from_one_and_a_blank_line_has_no_spans() {
        let lines = highlight("demo.rs", "fn a() {}\n\nfn b() {}\n");
        let numbers: Vec<usize> = lines.iter().map(|line| line.number).collect();
        assert_eq!(numbers, [1, 2, 3]);
        assert_eq!(lines[1].spans, []);
    }

    #[test]
    fn a_line_break_never_reaches_a_span() {
        let lines = highlight("notes.txt", "one\r\ntwo\n");
        let texts: Vec<&str> = flattened(&lines)
            .into_iter()
            .map(|(text, _)| text)
            .collect();
        assert_eq!(texts, ["one", "two"]);
    }

    #[test]
    fn an_unrecognized_file_is_plain_text() {
        let lines = highlight("notes.qqq", "let x = 1;\n");
        assert_eq!(
            flattened(&lines),
            [("let x = 1;", SpanKind::Plain)],
            "nothing should be recognized"
        );
    }

    #[test]
    fn a_shebang_names_the_language_when_the_name_says_nothing() {
        let lines = highlight("run", "#!/bin/sh\necho hi\n");
        let kinds = flattened(&lines);
        assert!(
            kinds.iter().any(|(_, kind)| *kind != SpanKind::Plain),
            "the shebang should pick a language: {kinds:?}"
        );
    }

    #[test]
    fn the_extension_outranks_the_first_line() {
        let lines = highlight("x.py", "#!/bin/sh\ndef f():\n    pass\n");
        assert_eq!(kind_of_text(&lines, "def"), SpanKind::Keyword);
    }
}
