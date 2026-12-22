//! The person's rules for highlighting words in a terminal (TERM-14): a word or a pattern, and
//! a tone of the palette. They are in the settings, each on or off for every session; a server
//! or a folder of the personal folder may say which of them it uses instead
//! (`[terminal] highlight`, a list of their ids).
//!
//! They only change how a terminal looks, and the page draws them. Nothing here matches any
//! text, and neither the core nor an agent knows of them. A pattern is kept as written: whether
//! it is one the page can match is the page's to say, which has the only matcher
//! (`apps/desktop/src/highlight.ts`).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::config::Config;
use crate::inherit::Field;
use crate::settings::SettingProblem;
use crate::{ConnectionKey, Tone};

/// The most rules a person may have.
pub const MAX_HIGHLIGHT_RULES: usize = 50;

/// The longest word or pattern, in characters.
pub const MAX_HIGHLIGHT_TEXT: usize = 200;

/// How a rule's text is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum HighlightKind {
    /// The text itself, as a whole word, in upper or lower case.
    Word,
    /// A regular expression, matching upper and lower case as written.
    Pattern,
}

/// `[[terminal.highlight_rules]]`: what stands out in a session's output, and in which tone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HighlightRule {
    /// Names the rule in a server's or a folder's `[terminal] highlight`: letters, digits, `-`
    /// and `_`.
    pub id: String,
    /// The word, or the pattern.
    #[schemars(length(min = 1, max = 200))]
    pub text: String,
    pub kind: HighlightKind,
    pub tone: Tone,
    /// Whether every session uses it, but for a server or a folder that says its own rules.
    #[serde(default)]
    pub on: bool,
}

/// The rules a person starts with, every one off: theirs to turn on, change or delete.
pub fn ready_highlight_rules() -> Vec<HighlightRule> {
    [
        ("error", "ERROR", Tone::Red),
        ("fatal", "FATAL", Tone::Red),
        ("failed", "FAILED", Tone::Red),
        ("warn", "WARN", Tone::Amber),
        ("warning", "WARNING", Tone::Amber),
        ("info", "INFO", Tone::Blue),
    ]
    .into_iter()
    .map(|(id, text, tone)| HighlightRule {
        id: id.to_owned(),
        text: text.to_owned(),
        kind: HighlightKind::Word,
        tone,
        on: false,
    })
    .collect()
}

/// Why `rules` cannot be the person's: the first problem found.
pub(crate) fn highlight_problem(rules: &[HighlightRule]) -> Option<SettingProblem> {
    if rules.len() > MAX_HIGHLIGHT_RULES {
        return Some(SettingProblem::HighlightRules {
            max: MAX_HIGHLIGHT_RULES as u32,
        });
    }
    for (index, rule) in rules.iter().enumerate() {
        let named = !rule.id.is_empty()
            && rule.id.len() <= 64
            && rule
                .id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !named || rules.iter().take(index).any(|other| other.id == rule.id) {
            return Some(SettingProblem::HighlightId {
                id: rule.id.clone(),
            });
        }
        if rule.text.trim().is_empty()
            || rule.text.chars().count() > MAX_HIGHLIGHT_TEXT
            || rule.text.chars().any(char::is_control)
        {
            return Some(SettingProblem::HighlightText {
                id: rule.id.clone(),
                max: MAX_HIGHLIGHT_TEXT as u32,
            });
        }
    }
    None
}

impl Config {
    /// The ids of the rules the files of connection `key` name, its own or the nearest folder's
    /// above it: `[]` for none. `None`, the ones on in the settings, when no file says it or the
    /// connection does not load; and always for a team folder's, whose files' `highlight` is
    /// read and never used: the rules are each person's own.
    pub fn highlight(&self, key: &ConnectionKey) -> Option<Vec<String>> {
        if key.folder.is_some() {
            return None;
        }
        let inherited = self.inherited(key).ok()?;
        inherited.origin(&Field::TerminalHighlight)?;
        inherited.server().terminal.as_ref()?.highlight.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(id: &str, text: &str) -> HighlightRule {
        HighlightRule {
            id: id.into(),
            text: text.into(),
            kind: HighlightKind::Pattern,
            tone: Tone::Green,
            on: true,
        }
    }

    #[test]
    fn the_ready_rules_are_valid_and_every_one_is_off() {
        let ready = ready_highlight_rules();
        assert!(!ready.is_empty());
        assert_eq!(highlight_problem(&ready), None);
        assert!(ready.iter().all(|rule| !rule.on));
    }

    #[test]
    fn a_rule_has_an_id_of_its_own_and_a_text_of_one_line() {
        assert_eq!(highlight_problem(&[]), None);
        assert_eq!(
            highlight_problem(&[rule("a", r"\d+"), rule("b", "ñ")]),
            None
        );
        for id in ["", "a b", "../x", "é"] {
            assert_eq!(
                highlight_problem(&[rule(id, "x")]),
                Some(SettingProblem::HighlightId { id: id.into() }),
            );
        }
        assert_eq!(
            highlight_problem(&[rule("a", "x"), rule("a", "y")]),
            Some(SettingProblem::HighlightId { id: "a".into() }),
        );
        for text in ["", "  ", "a\nb", "\u{1b}[31m", &"x".repeat(201)] {
            assert_eq!(
                highlight_problem(&[rule("a", text)]),
                Some(SettingProblem::HighlightText {
                    id: "a".into(),
                    max: 200
                }),
                "{text:?}"
            );
        }
        let many: Vec<_> = (0..51).map(|n| rule(&format!("r{n}"), "x")).collect();
        assert_eq!(
            highlight_problem(&many),
            Some(SettingProblem::HighlightRules { max: 50 }),
        );
    }
}
