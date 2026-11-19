//! What code looks like to an interface: lines of spans, each tagged with what it is to the
//! language and where it sits in the file, so that an interface only picks styles and draws
//! (ADR-0022).

/// One line of a highlighted file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeLine {
    /// Where the line is in the file, counting from 1 as editors do.
    pub number: usize,
    /// Every character of the line in order, split into spans, without the line break. Empty
    /// for a blank line.
    pub spans: Vec<CodeSpan>,
}

/// A run of characters on one line that an interface draws in one style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CodeSpan {
    /// The characters themselves, which never include a line break.
    pub text: String,
    /// What the characters are to the language, which decides their style.
    pub kind: SpanKind,
    /// Where the span starts in its line, as a byte offset, so that a click or a cursor on the
    /// span can name an exact place in the file.
    pub start: usize,
}

/// What a run of characters is to the language it is written in. An interface maps each kind to
/// a style of its own; core never picks one (ADR-0022).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpanKind {
    /// Anything the language gives no better name, drawn as ordinary text.
    Plain,
    /// A comment.
    Comment,
    /// A string literal, with whatever is inside it.
    String,
    /// A number literal.
    Number,
    /// A named constant, such as a language's `true` or an escape inside a string.
    Constant,
    /// A word of the language itself, such as `fn` or `return`.
    Keyword,
    /// An operator, such as `+` or `=>`.
    Operator,
    /// Punctuation, such as brackets, commas and the marks that open a comment or a string.
    Punctuation,
    /// The name of a type.
    Type,
    /// The name of a function or macro.
    Function,
    /// The name of a variable or field.
    Variable,
    /// An attribute on an item, such as a Rust `#[derive]` or a Python decorator.
    Attribute,
}
