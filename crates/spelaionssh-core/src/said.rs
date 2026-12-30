//! A text for the person that may end in what a program of theirs wrote.

use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;

use serde::{Deserialize, Deserializer, Serialize};

/// A sentence of ours, and after it, maybe, what a program of the person's wrote: a script may
/// write a password there. Whole wherever it is shown, and only the sentence in `Debug`, which a
/// log or a panic may print. Two are equal when their texts are, whoever wrote each part.
#[derive(Clone, Serialize)]
#[serde(into = "String")]
pub struct Said {
    /// Not a `String`: the errors that hold one stay as small as they were.
    text: Box<str>,
    /// How many bytes of `text` are ours.
    ours: usize,
}

impl Said {
    /// What a program wrote, alone.
    pub fn by_a_program(wrote: impl Into<String>) -> Self {
        Self {
            text: wrote.into().into(),
            ours: 0,
        }
    }

    /// `ours`, and then what a program wrote.
    pub(crate) fn then(ours: impl Into<String>, wrote: &str) -> Self {
        let mut text = ours.into();
        let ours = text.len();
        text.push_str(wrote);
        Self {
            text: text.into(),
            ours,
        }
    }
}

/// A sentence of ours alone.
impl From<String> for Said {
    fn from(text: String) -> Self {
        Self {
            ours: text.len(),
            text: text.into(),
        }
    }
}

impl From<&str> for Said {
    fn from(text: &str) -> Self {
        text.to_owned().into()
    }
}

impl From<Said> for String {
    fn from(said: Said) -> Self {
        said.text.into()
    }
}

/// Whose each part is, is not in the text: none is taken for ours.
impl<'de> Deserialize<'de> for Said {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        String::deserialize(from).map(Self::by_a_program)
    }
}

impl PartialEq for Said {
    fn eq(&self, other: &Self) -> bool {
        self.text == other.text
    }
}

impl Eq for Said {}

impl Hash for Said {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.text.hash(state);
    }
}

impl Deref for Said {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

impl fmt::Display for Said {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

impl fmt::Debug for Said {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (ours, wrote) = self.text.split_at(self.ours);
        write!(f, "{ours:?}")?;
        match wrote.len() {
            0 => Ok(()),
            bytes => write!(f, " and {bytes} bytes that a program wrote"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_debug_leaves_out_what_a_program_wrote() {
        let said = Said::then("it ended with status 4: ", "contraseña: 7391");
        assert_eq!(said.to_string(), "it ended with status 4: contraseña: 7391");
        assert!(said.ends_with("7391"));
        assert_eq!(
            format!("{said:?}"),
            "\"it ended with status 4: \" and 17 bytes that a program wrote"
        );
        let alone = Said::by_a_program("7391");
        assert_eq!(String::from(alone.clone()), "7391");
        assert!(!format!("{alone:?}").contains("7391"));
        assert_eq!(format!("{:?}", Said::from("ours")), "\"ours\"");
    }

    #[test]
    fn it_travels_as_its_text_and_comes_back_equal_and_hidden() {
        let said = Said::then("it ended with status 4: ", "7391");
        let text = serde_json::to_string(&said).unwrap();
        assert_eq!(text, "\"it ended with status 4: 7391\"");
        let back: Said = serde_json::from_str(&text).unwrap();
        assert_eq!(back, said);
        assert!(!format!("{back:?}").contains("7391"), "{back:?}");
    }
}
