//! What a person can run by typing `/` and a name, offered while they type the name, so that they
//! need not remember every Human Command and Skill or spell them out in full.

use nucleo_matcher::pattern::{Atom, AtomKind, CaseMatching, Normalization};
use nucleo_matcher::{Config, Matcher};

use super::{Command, Skill, parse_command};

/// The Human Commands offered, by name, with what each does. Aliases such as `/n` are left out,
/// so that one command is not offered twice.
const HUMAN_COMMANDS: [(&str, &str); 8] = [
    ("new", "start a Session in its own worktree"),
    ("new-main", "start a Session in the main checkout"),
    (
        "rename",
        "name this Session; with no name, it is known by its first prompt again",
    ),
    (
        "connection",
        "run the next Turns on the named Connection; with no name, choose one",
    ),
    ("vim", "switch between Vim Input and the plain prompt"),
    (
        "rebuild",
        "build and relaunch from the main checkout, or with --worktree from this Session's",
    ),
    (
        "archive",
        "put this Session away and delete its worktree; --force even if that loses work",
    ),
    ("quit", "quit the Harness"),
];

/// Something the person can run by typing `/` and its name: a Human Command or a Skill.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// What the person types after `/` to run it.
    pub name: String,
    /// What running it does, in a line or more. Empty if its author gave none.
    pub description: String,
}

impl Suggestion {
    /// Returns the line that runs this, as the person would type it.
    #[must_use]
    pub fn line(&self) -> String {
        format!("/{}", self.name)
    }
}

/// Returns everything the person can run by name in a Session that has `skills`: the Human
/// Commands, then the Skills. A Skill named like a Human Command is left out, because typing its
/// name runs the command instead.
#[must_use]
pub fn runnable(skills: &[Skill]) -> Vec<Suggestion> {
    let commands = HUMAN_COMMANDS.iter().map(|(name, description)| Suggestion {
        name: (*name).to_owned(),
        description: (*description).to_owned(),
    });
    let skills = skills
        .iter()
        .filter(|skill| {
            matches!(
                parse_command(&format!("/{}", skill.name)),
                Command::Unknown(_)
            )
        })
        .map(|skill| Suggestion {
            name: skill.name.clone(),
            description: skill.description.clone(),
        });
    commands.chain(skills).collect()
}

/// Returns the entries of `runnable` that fit what the person has typed so far in `draft`, best
/// first.
///
/// Nothing fits unless `draft` is a `/` followed by part of a name, so typing anything after the
/// name, or any prompt meant for the model, offers nothing. The part is matched fuzzily, so its
/// characters need only appear in order, and is case-sensitive only if it has a capital letter.
/// A name typed in full always comes first, so that running the best entry runs what was typed.
/// Entries that fit equally well keep their order in `runnable`.
#[must_use]
pub fn matching<'a>(runnable: &'a [Suggestion], draft: &str) -> Vec<&'a Suggestion> {
    let Some(typed) = draft.strip_prefix('/') else {
        return Vec::new();
    };
    if typed.contains(char::is_whitespace) {
        return Vec::new();
    }
    let atom = Atom::new(
        typed,
        CaseMatching::Smart,
        Normalization::Smart,
        AtomKind::Fuzzy,
        false,
    );
    let mut matcher = Matcher::new(Config::DEFAULT);
    let names = runnable.iter().map(|suggestion| suggestion.name.as_str());
    let ranked = atom.match_list(names.enumerate().map(Named), &mut matcher);
    let mut found: Vec<&Suggestion> = ranked
        .into_iter()
        .map(|(Named((index, _)), _)| &runnable[index])
        .collect();
    found.sort_by_key(|suggestion| suggestion.name != typed);
    found
}

/// A name to match, which remembers where it came from so the match can be traced back to its
/// [`Suggestion`].
struct Named<'a>((usize, &'a str));

impl AsRef<str> for Named<'_> {
    fn as_ref(&self) -> &str {
        self.0.1
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::commands::Scope;

    /// Returns a Skill called `name`, described as `description`.
    fn skill(name: &str, description: &str) -> Skill {
        Skill {
            name: name.to_owned(),
            description: description.to_owned(),
            path: PathBuf::from(format!("/skills/{name}/SKILL.md")),
            scope: Scope::Project,
            model_invocable: true,
        }
    }

    /// Returns the names that fit `draft` among the Human Commands and `skills`, best first.
    fn names(skills: &[Skill], draft: &str) -> Vec<String> {
        let runnable = runnable(skills);
        let found = matching(&runnable, draft);
        found
            .iter()
            .map(|suggestion| suggestion.name.clone())
            .collect()
    }

    #[test]
    fn every_human_command_offered_runs_as_one() {
        for (name, _) in HUMAN_COMMANDS {
            let line = format!("/{name}");
            assert!(
                !matches!(parse_command(&line), Command::Unknown(_)),
                "{line}"
            );
        }
    }

    #[test]
    fn a_slash_alone_offers_the_commands_then_the_skills() {
        let offered = names(&[skill("tdd", "test first")], "/");
        assert_eq!(offered.first().map(String::as_str), Some("new"));
        assert_eq!(offered.last().map(String::as_str), Some("tdd"));
        assert_eq!(offered.len(), HUMAN_COMMANDS.len() + 1);
    }

    #[test]
    fn a_skill_keeps_its_description() {
        let runnable = runnable(&[skill("tdd", "test first")]);
        let found = matching(&runnable, "/tdd");
        assert_eq!(found[0].description, "test first");
        assert_eq!(found[0].line(), "/tdd");
    }

    #[test]
    fn letters_in_order_match_and_the_closest_comes_first() {
        let skills = [skill("writing-prose", ""), skill("tdd", "")];
        assert_eq!(names(&skills, "/wp"), ["writing-prose"]);
        assert_eq!(names(&skills, "/new-m"), ["new-main"]);
        assert_eq!(names(&skills, "/new")[0], "new");
        assert_eq!(names(&skills, "/VIM"), Vec::<String>::new());
    }

    #[test]
    fn a_name_typed_in_full_comes_first() {
        let skills = [skill("vimdiff", ""), skill("v-i-m", "")];
        assert_eq!(names(&skills, "/vim")[0], "vim");
        let skills = [skill("personal:tdd", ""), skill("tdd", "")];
        assert_eq!(names(&skills, "/tdd")[0], "tdd");
    }

    #[test]
    fn only_a_name_being_typed_after_a_slash_is_matched() {
        for draft in ["new", "/new ", "/rename the thing", "", "/zzz"] {
            assert_eq!(names(&[], draft), Vec::<String>::new(), "{draft}");
        }
    }

    #[test]
    fn a_skill_named_like_a_human_command_is_not_offered() {
        let offered = names(&[skill("rename", "a Skill"), skill("vim-tips", "")], "/");
        let renames = offered.iter().filter(|name| *name == "rename").count();
        assert_eq!(renames, 1);
        assert!(offered.contains(&"vim-tips".to_owned()));
    }
}
