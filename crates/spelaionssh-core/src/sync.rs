//! A one-way synchronisation of two compared folders (FILE-11): what it would do, shown first,
//! and what of it the person leaves out. The transfer queue runs it
//! ([`Job::Sync`](crate::transfers::Job::Sync)).
//!
//! - The person chooses the direction; without one nothing is planned.
//! - What the source does not have is deleted only when they ask for it, and a folder only when
//!   everything in it goes too: nothing in it was set aside or left out.
//! - **What runs is what was shown**: a [`Review`] numbers each of its changes
//!   ([`Review::revision`]), and starting it names the one the person saw. The plan holds each
//!   entry as it was compared; one that changed since is skipped and reported.
//! - Deletions on a guarded server are refused until confirmed apart ([`Core::start_sync`]).

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;

use spelaionssh_config::ConnectionKey;

use crate::compare::{Comparison, Found, Side, ThereFile};
use crate::core::Core;
use crate::files::{Files, RemotePath};
use crate::held::HereFile;
use crate::transfers::{Job, TransferId, WhenExists};

/// Which way the files go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    ToServer,
    ToComputer,
}

impl Direction {
    fn source(self) -> Side {
        match self {
            Direction::ToServer => Side::Here,
            Direction::ToComputer => Side::There,
        }
    }
}

/// What the synchronisation does with an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Nothing,
    MakeFolder,
    Copy,
    Replace,
    Delete,
}

/// Whether the person left an entry out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeftOut {
    No,
    Itself,
    /// With a folder it is in.
    WithFolder,
}

/// What a plan does, counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Totals {
    pub folders_made: u32,
    pub copied: u32,
    pub replaced: u32,
    /// Files and folders.
    pub deleted: u32,
    /// Of the files copied and replaced.
    pub bytes: u64,
}

impl Totals {
    pub fn is_nothing(&self) -> bool {
        self.folders_made + self.copied + self.replaced + self.deleted == 0
    }
}

/// Which files of a comparison are shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown {
    /// All but the ones that are the same.
    Differences,
    OnlyHere,
    OnlyThere,
    Different,
    Same,
    SetAside,
}

impl Shown {
    fn has(self, found: &Found) -> bool {
        match self {
            Shown::Differences => !matches!(found, Found::Same { .. } | Found::Folders),
            Shown::OnlyHere => {
                matches!(found, Found::OnlyHere(_) | Found::FolderOnly(Side::Here))
            }
            Shown::OnlyThere => {
                matches!(found, Found::OnlyThere(_) | Found::FolderOnly(Side::There))
            }
            Shown::Different => matches!(found, Found::Different { .. }),
            Shown::Same => matches!(found, Found::Same { .. }),
            Shown::SetAside => matches!(found, Found::SetAside(_)),
        }
    }
}

/// A row as the person reviews it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reviewed {
    /// What is done with it now.
    pub action: Action,
    /// What would be, were nothing left out.
    pub offered: Action,
    pub left_out: LeftOut,
    /// Whether something is offered for it or for anything in it: it can be left out.
    pub can_leave_out: bool,
}

/// A comparison and what the person chose to do with it.
#[derive(Debug, Clone)]
pub struct Review {
    comparison: Arc<Comparison>,
    direction: Option<Direction>,
    delete: bool,
    left_out: BTreeSet<u32>,
    rows: Vec<Reviewed>,
    totals: Totals,
    revision: u32,
}

impl Review {
    pub fn new(comparison: Arc<Comparison>) -> Self {
        let mut review = Self {
            comparison,
            direction: None,
            delete: false,
            left_out: BTreeSet::new(),
            rows: Vec::new(),
            totals: Totals::default(),
            revision: 0,
        };
        review.plan();
        review
    }

    pub fn comparison(&self) -> &Arc<Comparison> {
        &self.comparison
    }

    pub fn direction(&self) -> Option<Direction> {
        self.direction
    }

    pub fn deletes(&self) -> bool {
        self.delete
    }

    pub fn totals(&self) -> Totals {
        self.totals
    }

    /// Which of its states this is: every change makes a new one.
    pub fn revision(&self) -> u32 {
        self.revision
    }

    /// Each row of the comparison, in its order.
    pub fn rows(&self) -> &[Reviewed] {
        &self.rows
    }

    /// The rows `shown`, with the folders they are in, in order.
    pub fn shown(&self, shown: Shown) -> Vec<u32> {
        let rows = &self.comparison.rows;
        let mut has: Vec<bool> = rows.iter().map(|row| shown.has(&row.found)).collect();
        for index in (0..rows.len()).rev() {
            if has[index]
                && let Some(parent) = rows[index].parent
            {
                has[parent as usize] = true;
            }
        }
        (0..rows.len() as u32)
            .filter(|index| has[*index as usize])
            .collect()
    }

    /// Chooses the direction and whether what the source does not have is deleted. Another
    /// direction is another plan, so what was left out of the former is not left out of it.
    pub fn choose(&mut self, direction: Direction, delete: bool) {
        if self.direction != Some(direction) {
            self.left_out.clear();
        }
        self.direction = Some(direction);
        self.delete = delete;
        self.revision += 1;
        self.plan();
    }

    /// Leaves row `index` out, with everything in it, or takes it back.
    pub fn leave_out(&mut self, index: u32, out: bool) {
        if out {
            self.left_out.insert(index);
        } else {
            self.left_out.remove(&index);
        }
        self.revision += 1;
        self.plan();
    }

    fn plan(&mut self) {
        let rows = &self.comparison.rows;
        let source = self.direction.map(Direction::source);
        let mut reviewed: Vec<Reviewed> = Vec::with_capacity(rows.len());
        for (index, row) in rows.iter().enumerate() {
            let offered = match (source, &row.found) {
                (None, _) | (Some(_), Found::Folders | Found::Same { .. } | Found::SetAside(_)) => {
                    Action::Nothing
                }
                (Some(source), Found::FolderOnly(side)) if *side == source => Action::MakeFolder,
                (Some(Side::Here), Found::OnlyHere(_))
                | (Some(Side::There), Found::OnlyThere(_)) => Action::Copy,
                (Some(_), Found::Different { .. }) => Action::Replace,
                (Some(_), Found::FolderOnly(_) | Found::OnlyHere(_) | Found::OnlyThere(_)) => {
                    if self.delete {
                        Action::Delete
                    } else {
                        Action::Nothing
                    }
                }
            };
            let folder_out = row
                .parent
                .and_then(|parent| reviewed.get(parent as usize))
                .is_some_and(|parent| parent.left_out != LeftOut::No);
            let left_out = if folder_out {
                LeftOut::WithFolder
            } else if self.left_out.contains(&(index as u32)) {
                LeftOut::Itself
            } else {
                LeftOut::No
            };
            reviewed.push(Reviewed {
                action: if left_out == LeftOut::No {
                    offered
                } else {
                    Action::Nothing
                },
                offered,
                left_out,
                can_leave_out: false,
            });
        }
        // From the innermost out: a folder is deleted only when all in it is, and can be left
        // out when something in it is offered.
        for index in (0..rows.len()).rev() {
            let this = reviewed[index];
            let can = this.can_leave_out || this.offered != Action::Nothing;
            reviewed[index].can_leave_out = can;
            let Some(parent) = rows[index].parent.map(|parent| parent as usize) else {
                continue;
            };
            reviewed[parent].can_leave_out |= can;
            if reviewed[parent].offered == Action::Delete {
                if this.offered != Action::Delete {
                    reviewed[parent].offered = Action::Nothing;
                    reviewed[parent].action = Action::Nothing;
                } else if this.action != Action::Delete {
                    reviewed[parent].action = Action::Nothing;
                }
            }
        }
        let mut totals = Totals::default();
        for (row, reviewed) in rows.iter().zip(&reviewed) {
            match reviewed.action {
                Action::Nothing => {}
                Action::MakeFolder => totals.folders_made += 1,
                Action::Copy => totals.copied += 1,
                Action::Replace => totals.replaced += 1,
                Action::Delete => totals.deleted += 1,
            }
            if matches!(reviewed.action, Action::Copy | Action::Replace) {
                totals.bytes += source_size(self.direction, &row.found);
            }
        }
        self.rows = reviewed;
        self.totals = totals;
    }

    /// The plan as it is now, for the queue: folders and copies in order, then the deletions,
    /// what is inside a folder before it. `None` without a direction or anything to do.
    fn sync(&self) -> Option<Sync> {
        let direction = self.direction?;
        if self.totals.is_nothing() {
            return None;
        }
        let step = |index: usize| {
            let row = &self.comparison.rows[index];
            let (here, there) = sides(&row.found);
            let what = match self.rows[index].action {
                Action::Nothing => return None,
                Action::MakeFolder => Do::MakeFolder,
                Action::Copy | Action::Replace => Do::Copy,
                Action::Delete if matches!(row.found, Found::FolderOnly(_)) => Do::DeleteFolder,
                Action::Delete => Do::DeleteFile,
            };
            Some(Step {
                what,
                path: self.comparison.path(index as u32),
                local: row.local.clone(),
                remote: row.remote.clone(),
                here,
                there,
            })
        };
        let all = 0..self.rows.len();
        let is_deletion = |step: &Step| matches!(step.what, Do::DeleteFile | Do::DeleteFolder);
        let copies = all
            .clone()
            .filter_map(step)
            .filter(|step| !is_deletion(step));
        let deletions = all.rev().filter_map(step).filter(is_deletion);
        Some(Sync {
            direction,
            local: self.comparison.local.clone(),
            local_id: self.comparison.local_id,
            remote: self.comparison.remote.clone(),
            steps: copies.chain(deletions).collect(),
            bytes: self.totals.bytes,
        })
    }
}

fn sides(found: &Found) -> (Option<HereFile>, Option<ThereFile>) {
    match found {
        Found::Folders | Found::FolderOnly(_) | Found::SetAside(_) => (None, None),
        Found::OnlyHere(here) => (Some(*here), None),
        Found::OnlyThere(there) => (None, Some(*there)),
        Found::Different { here, there } | Found::Same { here, there } => {
            (Some(*here), Some(*there))
        }
    }
}

fn source_size(direction: Option<Direction>, found: &Found) -> u64 {
    let (here, there) = sides(found);
    match direction {
        Some(Direction::ToServer) => here.map_or(0, |file| file.size),
        Some(Direction::ToComputer) => there.map_or(0, |file| file.size),
        None => 0,
    }
}

/// A reviewed synchronisation, as the queue runs it: only what [`Review`] showed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sync {
    pub direction: Direction,
    pub local: PathBuf,
    pub(crate) local_id: (u64, u64),
    pub remote: RemotePath,
    pub(crate) steps: Vec<Step>,
    pub(crate) bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Do {
    MakeFolder,
    /// Copies the source's file, over the destination's when it had one.
    Copy,
    DeleteFile,
    /// Only once it is empty.
    DeleteFolder,
}

/// One entry's change, with what each side had when it was compared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Step {
    pub(crate) what: Do,
    /// As a person reads it, below the folders.
    pub(crate) path: String,
    pub(crate) local: PathBuf,
    pub(crate) remote: RemotePath,
    pub(crate) here: Option<HereFile>,
    pub(crate) there: Option<ThereFile>,
}

/// Why a synchronisation does not start.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SyncRefused {
    #[error("there is nothing to synchronise")]
    Nothing,
    #[error("the list changed after it was shown: look at it again")]
    NotAsShown,
    #[error(
        "{server} is a guarded server: deleting {deleted} files and folders from it is confirmed apart"
    )]
    MustConfirmGuarded { server: String, deleted: u32 },
}

impl Core {
    /// Queues what `review` shows in its state `revision`, the one the person saw, on `files`,
    /// the files of `key` it was compared with. Deleting from a guarded server, or from one
    /// whose environment cannot be told now, needs `deletions_confirmed`.
    pub fn start_sync(
        &self,
        key: &ConnectionKey,
        files: Arc<Files>,
        review: &Review,
        revision: u32,
        deletions_confirmed: bool,
    ) -> Result<TransferId, SyncRefused> {
        if review.revision != revision {
            return Err(SyncRefused::NotAsShown);
        }
        let sync = review.sync().ok_or(SyncRefused::Nothing)?;
        let deleted = review.totals.deleted;
        if deleted > 0 && sync.direction == Direction::ToServer && !deletions_confirmed {
            let resolved = self.config_now().resolve(key);
            let guarded = resolved.as_ref().map_or(true, |server| server.guarded());
            if guarded {
                return Err(SyncRefused::MustConfirmGuarded {
                    server: resolved.map_or_else(|_| key.id.to_string(), |server| server.name),
                    deleted,
                });
            }
        }
        Ok(self.transfers().add(
            key.clone(),
            files,
            Job::Sync(Arc::new(sync)),
            WhenExists::Replace,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compare::{Row, SetAside};

    const HERE: HereFile = HereFile {
        size: 3,
        modified: None,
    };
    const THERE: ThereFile = ThereFile {
        size: 5,
        modified: None,
    };

    /// A comparison of rows given as (path, what was found), each folder before what it holds.
    fn compared(found: &[(&str, Found)]) -> Arc<Comparison> {
        let mut rows: Vec<Row> = Vec::new();
        for (path, found) in found {
            let depth = path.matches('/').count() as u32;
            let index = rows.len() as u32;
            let parent = (0..index)
                .rev()
                .find(|row| rows[*row as usize].depth < depth)
                .filter(|_| depth > 0);
            rows.push(Row {
                name: path.rsplit('/').next().unwrap().to_owned(),
                depth,
                parent,
                found: found.clone(),
                local: PathBuf::from(path),
                remote: RemotePath::from(format!("/srv/{path}").as_str()),
            });
        }
        Arc::new(Comparison {
            local: PathBuf::from("here"),
            local_id: (0, 0),
            remote: RemotePath::from("/srv"),
            rows,
            by_size: 0,
            server_without_times: false,
        })
    }

    fn steps(review: &Review) -> Vec<(Do, String)> {
        review
            .sync()
            .map(|sync| {
                sync.steps
                    .into_iter()
                    .map(|step| (step.what, step.path))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn named(expected: &[(Do, &str)]) -> Vec<(Do, String)> {
        expected
            .iter()
            .map(|(what, path)| (*what, (*path).to_owned()))
            .collect()
    }

    fn mixed() -> Arc<Comparison> {
        compared(&[
            ("both", Found::Folders),
            (
                "both/changed",
                Found::Different {
                    here: HERE,
                    there: THERE,
                },
            ),
            ("both/old", Found::OnlyThere(THERE)),
            ("gone", Found::FolderOnly(Side::There)),
            ("gone/a", Found::OnlyThere(THERE)),
            ("gone/in", Found::FolderOnly(Side::There)),
            ("gone/in/b", Found::OnlyThere(THERE)),
            ("new", Found::FolderOnly(Side::Here)),
            ("new/c", Found::OnlyHere(HERE)),
            (
                "same",
                Found::Same {
                    here: HERE,
                    there: THERE,
                },
            ),
        ])
    }

    #[test]
    fn nothing_is_planned_without_a_direction_nor_deleted_without_asking() {
        let mut review = Review::new(mixed());
        assert_eq!(steps(&review), []);
        review.choose(Direction::ToServer, false);
        assert_eq!(
            steps(&review),
            named(&[
                (Do::Copy, "both/changed"),
                (Do::MakeFolder, "new"),
                (Do::Copy, "new/c"),
            ])
        );
        assert_eq!(
            review.totals(),
            Totals {
                folders_made: 1,
                copied: 1,
                replaced: 1,
                deleted: 0,
                bytes: 6,
            }
        );
    }

    #[test]
    fn deletions_come_last_and_what_a_folder_holds_before_it() {
        let mut review = Review::new(mixed());
        review.choose(Direction::ToServer, true);
        assert_eq!(
            steps(&review)[3..],
            named(&[
                (Do::DeleteFile, "gone/in/b"),
                (Do::DeleteFolder, "gone/in"),
                (Do::DeleteFile, "gone/a"),
                (Do::DeleteFolder, "gone"),
                (Do::DeleteFile, "both/old"),
            ])
        );
        review.choose(Direction::ToComputer, true);
        assert_eq!(
            steps(&review)[steps(&review).len() - 2..],
            named(&[(Do::DeleteFile, "new/c"), (Do::DeleteFolder, "new")])
        );
    }

    #[test]
    fn what_is_left_out_stays_and_so_do_the_folders_it_is_in() {
        let mut review = Review::new(mixed());
        review.choose(Direction::ToServer, true);
        // gone/in/b
        review.leave_out(6, true);
        let left = steps(&review);
        assert!(
            left.contains(&(Do::DeleteFile, "gone/a".into())),
            "{left:?}"
        );
        for kept in ["gone/in/b", "gone/in", "gone"] {
            assert!(
                !left.iter().any(|(_, path)| path == kept),
                "{kept}: {left:?}"
            );
        }
        // A folder, with all in it, though its content is not named.
        review.leave_out(7, true);
        assert_eq!(review.rows()[8].left_out, LeftOut::WithFolder);
        assert!(
            !steps(&review)
                .iter()
                .any(|(_, path)| path.starts_with("new"))
        );
        review.leave_out(7, false);
        assert!(steps(&review).contains(&(Do::Copy, "new/c".into())));
        // Another direction is another list.
        review.choose(Direction::ToComputer, false);
        assert!(review.rows().iter().all(|row| row.left_out == LeftOut::No));
    }

    #[test]
    fn a_folder_with_something_that_was_not_compared_is_never_deleted() {
        for aside in [
            SetAside::Link,
            SetAside::NameNotHere,
            SetAside::NotRead {
                side: Side::There,
                message: "permission denied".into(),
            },
        ] {
            let mut review = Review::new(compared(&[
                ("gone", Found::FolderOnly(Side::There)),
                ("gone/a", Found::OnlyThere(THERE)),
                ("gone/in", Found::FolderOnly(Side::There)),
                ("gone/in/odd", Found::SetAside(aside)),
            ]));
            review.choose(Direction::ToServer, true);
            assert_eq!(steps(&review), named(&[(Do::DeleteFile, "gone/a")]));
        }
    }

    #[test]
    fn a_group_is_shown_with_the_folders_it_is_in() {
        let review = Review::new(mixed());
        let paths = |shown| {
            review
                .shown(shown)
                .into_iter()
                .map(|index| review.comparison().path(index))
                .collect::<Vec<_>>()
        };
        assert_eq!(paths(Shown::Different), ["both", "both/changed"]);
        assert_eq!(paths(Shown::Same), ["same"]);
        assert_eq!(paths(Shown::OnlyHere), ["new", "new/c"]);
        assert_eq!(paths(Shown::SetAside), Vec::<String>::new());
        assert_eq!(paths(Shown::Differences).len(), 9, "all but the same");
    }

    #[test]
    fn every_change_of_the_choice_is_another_revision() {
        let mut review = Review::new(mixed());
        let mut seen = vec![review.revision()];
        review.choose(Direction::ToServer, false);
        seen.push(review.revision());
        review.choose(Direction::ToServer, true);
        seen.push(review.revision());
        review.leave_out(1, true);
        seen.push(review.revision());
        seen.dedup();
        assert_eq!(seen.len(), 4);
    }
}
