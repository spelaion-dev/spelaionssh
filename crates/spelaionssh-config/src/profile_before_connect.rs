//! The program a network profile runs before its route opens (`[before]`, ADR-046), ready to run:
//! whose may run, and what it is once its variables are replaced. What a file may say is
//! `spelaion-files`'; the program is started only by `spelaionssh-core`'s `before_connect`.
//!
//! **It runs only when the profile and the server are both the person's own.** A team folder's
//! profile would choose the program, and a team folder's server that names a profile of the
//! person's would choose when it runs.

use std::fmt;
use std::path::{Path, PathBuf};

use crate::FolderRoot;
use crate::invalid::{ProfileText, RouteProblem};
use crate::profiles::{self, ProfileBefore, ProfileFile};

/// A profile's program with its variables replaced, not yet looked for on this machine.
#[derive(Clone, PartialEq, Eq)]
pub struct ResolvedProfileProgram {
    /// The personal network profile it belongs to.
    pub profile: String,
    /// The program as the file writes it, for messages.
    pub written: String,
    pub program: BeforeProgram,
    /// Its arguments, each its own text. Never shown: one may hold a password written by mistake.
    pub args: Vec<String>,
    /// In seconds: the most it may take to end.
    pub time_limit: u32,
}

impl ResolvedProfileProgram {
    /// The folder it starts in: the home folder, never the one the app was started from, which may
    /// be a repository. `None` when the system names none.
    pub fn starts_in(&self) -> Option<PathBuf> {
        crate::folder::home_dir()
    }
}

/// Its arguments' number, never what they say.
impl fmt::Debug for ResolvedProfileProgram {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResolvedProfileProgram")
            .field("profile", &self.profile)
            .field("written", &self.written)
            .field("args", &self.args.len())
            .field("time_limit", &self.time_limit)
            .finish_non_exhaustive()
    }
}

/// Where a profile's program is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BeforeProgram {
    /// A name, looked for in the folders of the `PATH`.
    OnPath(String),
    /// An absolute path, its `~/` already replaced.
    File(PathBuf),
}

/// Whose is what goes through a profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ServerOf<'a> {
    /// A server of the person's own folder, or their own test of the profile.
    Person,
    /// A server of that team folder.
    Team(&'a FolderRoot),
}

impl<'a> From<Option<&'a FolderRoot>> for ServerOf<'a> {
    fn from(folder: Option<&'a FolderRoot>) -> Self {
        folder.map_or(Self::Person, Self::Team)
    }
}

/// Whether a `[before]` may run, by the folder its profile is in (`None` for the person's own) and
/// whose server goes through it.
pub(crate) fn may_run(
    before: &ProfileBefore,
    layer: Option<&FolderRoot>,
    server: ServerOf<'_>,
) -> Result<(), RouteProblem> {
    let program = before.program.clone();
    match (layer, server) {
        (Some(_), ServerOf::Person | ServerOf::Team(_)) => {
            Err(RouteProblem::ProgramBeforeInTeamFolder { program })
        }
        (None, ServerOf::Team(_)) => Err(RouteProblem::ProgramBeforeForTeamServer { program }),
        (None, ServerOf::Person) => Ok(()),
    }
}

/// `profile` with the variables of its way replaced by `replace`, and so its `[before]`, apart: the
/// profile keeps what its file says. A `[before]` that may not run has none replaced: a value only
/// it needs is not asked for.
pub(crate) fn with_variables(
    profile: &ProfileFile,
    layer: Option<&FolderRoot>,
    server: ServerOf<'_>,
    replace: &mut dyn FnMut(ProfileText, &str) -> Option<String>,
) -> (ProfileFile, Option<ProfileBefore>) {
    let mut before = profile
        .before
        .clone()
        .filter(|before| may_run(before, layer, server).is_ok());
    let mut way = profile.way_as_written();
    let texts = before.iter_mut().flat_map(texts_mut);
    for (field, text) in texts.chain(profiles::texts_mut(&mut way)) {
        if let Some(value) = replace(field, text) {
            *text = value;
        }
    }
    let mut replaced = profile.clone();
    replaced.set_way(way);
    (replaced, before)
}

/// The texts of a `[before]` where variables are replaced, each its own argument.
fn texts_mut(before: &mut ProfileBefore) -> Vec<(ProfileText, &mut String)> {
    let args = before
        .args
        .iter_mut()
        .enumerate()
        .map(|(index, arg)| (ProfileText::BeforeArg { number: index + 1 }, arg));
    std::iter::once((ProfileText::BeforeProgram, &mut before.program))
        .chain(args)
        .collect()
}

/// What `replaced`, the `[before]` that `written` is once its variables are, runs on this machine.
/// It is judged again: a value may have brought what the file could not say.
pub(crate) fn resolve(
    profile: &str,
    written: &ProfileBefore,
    replaced: &ProfileBefore,
) -> Result<ResolvedProfileProgram, RouteProblem> {
    // What is judged is a text now: written back as a file would say it, so that a `$` in a value
    // is not read as a variable.
    let literal = |text: &String| text.replace('$', "$$");
    ProfileBefore {
        program: literal(&replaced.program),
        args: replaced.args.iter().map(literal).collect(),
        timeout: replaced.timeout,
    }
    .check()
    .map_err(RouteProblem::ProgramBeforeReplaced)?;
    let program = replaced.program.as_str();
    let program = if program.contains(['/', '\\', ':']) {
        // Rooted, or it would not have passed. Only `~/` is resolved here: one that is still
        // relative is another system's.
        let path = profiles::resolve_path(program, Path::new(""));
        if !path.is_absolute() {
            return Err(RouteProblem::ProgramBeforeElsewhere {
                program: written.program.clone(),
            });
        }
        BeforeProgram::File(path)
    } else {
        BeforeProgram::OnPath(program.to_owned())
    };
    Ok(ResolvedProfileProgram {
        profile: profile.to_owned(),
        written: written.program.clone(),
        program,
        args: replaced.args.clone(),
        time_limit: replaced.timeout.unwrap_or(ProfileBefore::DEFAULT_TIMEOUT),
    })
}
