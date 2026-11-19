//! Naming what a parsed run of characters is, from the scopes syntect gives it.

use syntect::parsing::{Scope, ScopeStack};

use crate::protocol::SpanKind;

/// What each family of scopes is to the language. Within one scope, the first entry whose
/// prefix matches wins, so a family comes before the ones that contain it, as
/// `keyword.operator` does before `keyword`.
const FAMILIES: &[(&str, SpanKind)] = &[
    ("comment", SpanKind::Comment),
    ("string", SpanKind::String),
    ("constant.numeric", SpanKind::Number),
    ("constant", SpanKind::Constant),
    ("keyword.operator", SpanKind::Operator),
    ("keyword", SpanKind::Keyword),
    ("storage", SpanKind::Keyword),
    ("entity.name.function", SpanKind::Function),
    ("entity.name", SpanKind::Type),
    ("entity.other.attribute-name", SpanKind::Attribute),
    ("support.function", SpanKind::Function),
    ("support.macro", SpanKind::Function),
    ("support", SpanKind::Type),
    ("variable", SpanKind::Variable),
    ("punctuation", SpanKind::Punctuation),
];

/// Returns what the characters under `scopes` are, by the innermost scope any family claims,
/// since the innermost says the most, as an escape inside a string does.
pub(super) fn kind_of(scopes: &ScopeStack) -> SpanKind {
    let mut innermost_first = scopes.as_slice().iter().rev();
    innermost_first.find_map(family).unwrap_or(SpanKind::Plain)
}

/// Returns the kind of the family that claims `scope`, or nothing if none does.
fn family(scope: &Scope) -> Option<SpanKind> {
    let name = scope.build_string();
    let found = FAMILIES.iter().find(|(prefix, _)| is_within(&name, prefix));
    found.map(|(_, kind)| *kind)
}

/// Returns whether the scope called `name` is `prefix` itself or nested anywhere under it, so
/// that `keyword` claims `keyword.control.rust` but not `keywords`.
fn is_within(name: &str, prefix: &str) -> bool {
    name.strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Returns the stack of `scopes`, outermost first.
    fn stack(scopes: &[&str]) -> ScopeStack {
        let scopes = scopes.iter().map(|scope| Scope::new(scope).unwrap());
        ScopeStack::from_vec(scopes.collect())
    }

    #[test]
    fn the_innermost_scope_with_a_family_names_the_kind() {
        let string = stack(&["source.rust", "string.quoted.double.rust"]);
        assert_eq!(kind_of(&string), SpanKind::String);
        let escape = stack(&[
            "source.rust",
            "string.quoted.double.rust",
            "constant.character.escape.rust",
        ]);
        assert_eq!(kind_of(&escape), SpanKind::Constant);
    }

    #[test]
    fn characters_no_family_claims_are_plain() {
        let unclaimed = stack(&["source.rust", "meta.block.rust"]);
        assert_eq!(kind_of(&unclaimed), SpanKind::Plain);
        assert_eq!(kind_of(&ScopeStack::new()), SpanKind::Plain);
    }

    #[test]
    fn a_family_claims_itself_and_what_is_under_it_but_not_a_longer_word() {
        assert!(is_within("keyword", "keyword"));
        assert!(is_within("keyword.control.rust", "keyword"));
        assert!(!is_within("keywords.odd", "keyword"));
        assert!(!is_within("key", "keyword"));
    }

    #[test]
    fn the_more_precise_family_wins_over_the_one_that_contains_it() {
        assert_eq!(
            kind_of(&stack(&["keyword.operator.rust"])),
            SpanKind::Operator
        );
        assert_eq!(
            kind_of(&stack(&["keyword.control.rust"])),
            SpanKind::Keyword
        );
        assert_eq!(
            kind_of(&stack(&["constant.numeric.integer.decimal.rust"])),
            SpanKind::Number
        );
        assert_eq!(
            kind_of(&stack(&["constant.language.bool.rust"])),
            SpanKind::Constant
        );
    }
}
