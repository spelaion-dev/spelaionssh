//! Comparing and synchronising the two folders an explorer shows (FILE-11): the core compares,
//! plans and runs (`spelaionssh_core::compare`, `spelaionssh_core::sync`). These commands keep
//! a comparison while its dialog is open and hand its rows to the page a few at a time, so that
//! a large tree never crosses whole. What the person leaves out is told to the core, which says
//! what is left to do: the page decides nothing.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use futures_util::future::{AbortHandle, AbortRegistration, Abortable};
use serde::{Deserialize, Serialize};
use specta::Type;
use spelaionssh_core::HereFile;
use spelaionssh_core::compare::{Found, SetAside, Side, ThereFile, compare};
use spelaionssh_core::files::RemotePath;
use spelaionssh_core::sync::{Action, Direction, LeftOut, Review, Shown, SyncRefused};
use spelaionssh_desktop_macros::command;
use tauri::State;

use crate::error::{CmdResult, CommandError};
use crate::files::Opened;
use crate::sessions::Sessions;
use crate::transfers::TransferIdItem;

/// A comparison, for as long as its dialog is open.
struct Open {
    /// The explorer it is of.
    handle: u32,
    explorer: Opened,
    /// Entries read so far.
    read: Arc<AtomicU64>,
    /// Stops the reading.
    stop: AbortHandle,
    /// Until it is run, which it is once.
    to_run: Option<AbortRegistration>,
    /// Once both folders were read.
    review: Option<Review>,
}

static OPEN: Mutex<Option<HashMap<u32, Open>>> = Mutex::new(None);
static NEXT: AtomicU32 = AtomicU32::new(1);

fn open() -> MutexGuard<'static, Option<HashMap<u32, Open>>> {
    OPEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Lets go of the comparisons of the explorer `handle`, stopping the one being made.
pub(crate) fn explorer_closed(handle: u32) {
    if let Some(all) = open().as_mut() {
        all.retain(|_, one| {
            if one.handle == handle {
                one.stop.abort();
            }
            one.handle != handle
        });
    }
}

/// The review of comparison `id`, changed or read by `with`.
fn review<T>(id: u32, with: impl FnOnce(&mut Review) -> T) -> CmdResult<T> {
    open()
        .as_mut()
        .and_then(|all| all.get_mut(&id))
        .and_then(|one| one.review.as_mut())
        .map(with)
        .ok_or(CommandError::NotFound)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SyncDirectionItem {
    ToServer,
    ToComputer,
}

impl From<SyncDirectionItem> for Direction {
    fn from(item: SyncDirectionItem) -> Self {
        match item {
            SyncDirectionItem::ToServer => Direction::ToServer,
            SyncDirectionItem::ToComputer => Direction::ToComputer,
        }
    }
}

impl From<Direction> for SyncDirectionItem {
    fn from(direction: Direction) -> Self {
        match direction {
            Direction::ToServer => SyncDirectionItem::ToServer,
            Direction::ToComputer => SyncDirectionItem::ToComputer,
        }
    }
}

/// Which rows are shown (`Shown`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum ShownItem {
    Differences,
    OnlyHere,
    OnlyThere,
    Different,
    Same,
    SetAside,
}

impl From<ShownItem> for Shown {
    fn from(item: ShownItem) -> Self {
        match item {
            ShownItem::Differences => Shown::Differences,
            ShownItem::OnlyHere => Shown::OnlyHere,
            ShownItem::OnlyThere => Shown::OnlyThere,
            ShownItem::Different => Shown::Different,
            ShownItem::Same => Shown::Same,
            ShownItem::SetAside => Shown::SetAside,
        }
    }
}

/// A comparison and what is chosen to do with it (`Review`), without its rows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct ReviewItem {
    /// Names this state of it: starting it names the one the person saw.
    pub revision: u32,
    pub only_here: u32,
    pub only_there: u32,
    pub different: u32,
    pub same: u32,
    pub set_aside: u32,
    /// Files compared by size alone.
    pub by_size: u32,
    pub server_without_times: bool,
    pub direction: Option<SyncDirectionItem>,
    pub deletes: bool,
    pub folders_made: u32,
    pub copied: u32,
    pub replaced: u32,
    pub deleted: u32,
    #[specta(type = u32)]
    pub bytes: u64,
}

impl From<&mut Review> for ReviewItem {
    fn from(review: &mut Review) -> Self {
        let groups = review.comparison().groups();
        let totals = review.totals();
        ReviewItem {
            revision: review.revision(),
            only_here: groups.only_here,
            only_there: groups.only_there,
            different: groups.different,
            same: groups.same,
            set_aside: groups.set_aside,
            by_size: review.comparison().by_size,
            server_without_times: review.comparison().server_without_times,
            direction: review.direction().map(SyncDirectionItem::from),
            deletes: review.deletes(),
            folders_made: totals.folders_made,
            copied: totals.copied,
            replaced: totals.replaced,
            deleted: totals.deleted,
            bytes: totals.bytes,
        }
    }
}

/// A file as one side has it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
pub struct SideFileItem {
    #[specta(type = u32)]
    pub size: u64,
    /// In seconds since 1970; `null` when no usable time says it.
    pub modified: Option<u32>,
}

impl From<&HereFile> for SideFileItem {
    fn from(file: &HereFile) -> Self {
        SideFileItem {
            size: file.size,
            modified: file.modified_seconds(),
        }
    }
}

impl From<&ThereFile> for SideFileItem {
    fn from(file: &ThereFile) -> Self {
        SideFileItem {
            size: file.size,
            modified: file.modified.filter(|seconds| *seconds != 0),
        }
    }
}

/// What an entry is on the two sides (`Found`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FoundItem {
    /// A folder both sides have.
    Folders,
    FolderHere,
    FolderThere,
    OnlyHere {
        here: SideFileItem,
    },
    OnlyThere {
        there: SideFileItem,
    },
    Different {
        here: SideFileItem,
        there: SideFileItem,
    },
    Same {
        here: SideFileItem,
        there: SideFileItem,
    },
    SetAside {
        why: SetAsideItem,
    },
}

/// Why an entry is not compared (`SetAside`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SetAsideItem {
    Link,
    Special,
    FileAndFolder,
    NameNotHere,
    NameNotThere,
    OnlyCaseDiffers,
    ListedTwice,
    Unfinished,
    NotReadHere { message: String },
    NotReadThere { message: String },
}

impl From<&SetAside> for SetAsideItem {
    fn from(why: &SetAside) -> Self {
        match why {
            SetAside::Link => SetAsideItem::Link,
            SetAside::Special => SetAsideItem::Special,
            SetAside::FileAndFolder => SetAsideItem::FileAndFolder,
            SetAside::NameNotHere => SetAsideItem::NameNotHere,
            SetAside::NameNotThere => SetAsideItem::NameNotThere,
            SetAside::OnlyCaseDiffers => SetAsideItem::OnlyCaseDiffers,
            SetAside::ListedTwice => SetAsideItem::ListedTwice,
            SetAside::Unfinished => SetAsideItem::Unfinished,
            SetAside::NotRead { side, message } => match side {
                Side::Here => SetAsideItem::NotReadHere {
                    message: message.clone(),
                },
                Side::There => SetAsideItem::NotReadThere {
                    message: message.clone(),
                },
            },
        }
    }
}

impl From<&Found> for FoundItem {
    fn from(found: &Found) -> Self {
        match found {
            Found::Folders => FoundItem::Folders,
            Found::FolderOnly(Side::Here) => FoundItem::FolderHere,
            Found::FolderOnly(Side::There) => FoundItem::FolderThere,
            Found::OnlyHere(here) => FoundItem::OnlyHere { here: here.into() },
            Found::OnlyThere(there) => FoundItem::OnlyThere {
                there: there.into(),
            },
            Found::Different { here, there } => FoundItem::Different {
                here: here.into(),
                there: there.into(),
            },
            Found::Same { here, there } => FoundItem::Same {
                here: here.into(),
                there: there.into(),
            },
            Found::SetAside(why) => FoundItem::SetAside { why: why.into() },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum SyncActionItem {
    Nothing,
    MakeFolder,
    Copy,
    Replace,
    Delete,
}

impl From<Action> for SyncActionItem {
    fn from(action: Action) -> Self {
        match action {
            Action::Nothing => SyncActionItem::Nothing,
            Action::MakeFolder => SyncActionItem::MakeFolder,
            Action::Copy => SyncActionItem::Copy,
            Action::Replace => SyncActionItem::Replace,
            Action::Delete => SyncActionItem::Delete,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub enum LeftOutItem {
    No,
    Itself,
    WithFolder,
}

/// One row of a comparison.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(rename_all = "camelCase")]
pub struct CompareRowItem {
    /// Its place in the comparison, which leaving it out names.
    pub index: u32,
    pub name: String,
    pub depth: u32,
    pub found: FoundItem,
    pub action: SyncActionItem,
    pub left_out: LeftOutItem,
    pub can_leave_out: bool,
}

/// Some of the rows shown, and how many there are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
pub struct CompareRowsItem {
    pub total: u32,
    pub from: u32,
    pub rows: Vec<CompareRowItem>,
}

/// How starting a synchronisation ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Type)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SyncStartItem {
    Queued {
        id: TransferIdItem,
    },
    /// There is nothing to do.
    Nothing,
    /// The list is not the one the person saw.
    NotAsShown,
    /// It deletes from a guarded server: asked apart first.
    MustConfirm {
        server: String,
        deleted: u32,
    },
}

/// Makes a comparison of the folders explorer `handle` shows, to be run by [`compare_run`].
#[command]
pub async fn compare_open(handle: u32) -> CmdResult<u32> {
    let explorer = crate::files::opened(handle)?;
    let (stop, to_run) = AbortHandle::new_pair();
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    open().get_or_insert_default().insert(
        id,
        Open {
            handle,
            explorer,
            read: Arc::new(AtomicU64::new(0)),
            stop,
            to_run: Some(to_run),
            review: None,
        },
    );
    Ok(id)
}

/// Compares this computer's `local` with the server's `remote`. Closing the comparison
/// meanwhile stops it, and this answers `notFound`.
#[command]
pub async fn compare_run(id: u32, local: String, remote: String) -> CmdResult<ReviewItem> {
    let (files, read, to_run) = open()
        .as_mut()
        .and_then(|all| all.get_mut(&id))
        .and_then(|one| {
            let to_run = one.to_run.take()?;
            Some((one.explorer.files.clone(), one.read.clone(), to_run))
        })
        .ok_or(CommandError::NotFound)?;
    let comparing = compare(
        files,
        PathBuf::from(local),
        RemotePath::from(remote.as_str()),
        read,
    );
    let comparison = Abortable::new(comparing, to_run)
        .await
        .map_err(|_| CommandError::NotFound)?
        .map_err(crate::files::failed)?;
    let mut made = Review::new(Arc::new(comparison));
    let item = ReviewItem::from(&mut made);
    open()
        .as_mut()
        .and_then(|all| all.get_mut(&id))
        .ok_or(CommandError::NotFound)?
        .review = Some(made);
    Ok(item)
}

/// How many entries comparison `id` has read so far.
#[command]
pub async fn compare_read(id: u32) -> CmdResult<u32> {
    open()
        .as_ref()
        .and_then(|all| all.get(&id))
        .map(|one| u32::try_from(one.read.load(Ordering::Relaxed)).unwrap_or(u32::MAX))
        .ok_or(CommandError::NotFound)
}

/// Chooses the direction, and whether what the source does not have is deleted.
#[command]
pub async fn compare_choose(
    id: u32,
    direction: SyncDirectionItem,
    deletes: bool,
) -> CmdResult<ReviewItem> {
    review(id, |review| {
        review.choose(direction.into(), deletes);
        ReviewItem::from(review)
    })
}

/// Leaves row `index` out, with what is in it, or takes it back.
#[command]
pub async fn compare_leave_out(id: u32, index: u32, out: bool) -> CmdResult<ReviewItem> {
    review(id, |review| {
        review.leave_out(index, out);
        ReviewItem::from(review)
    })
}

/// `count` of the rows `shown`, from the `from`th on.
#[command]
pub async fn compare_rows(
    id: u32,
    shown: ShownItem,
    from: u32,
    count: u32,
) -> CmdResult<CompareRowsItem> {
    review(id, |review| {
        let indexes = review.shown(shown.into());
        let total = u32::try_from(indexes.len()).unwrap_or(u32::MAX);
        let rows = indexes
            .into_iter()
            .skip(from as usize)
            .take(count as usize)
            .filter_map(|index| {
                let row = review.comparison().rows.get(index as usize)?;
                let reviewed = review.rows().get(index as usize)?;
                Some(CompareRowItem {
                    index,
                    name: row.name.clone(),
                    depth: row.depth,
                    found: FoundItem::from(&row.found),
                    action: reviewed.action.into(),
                    left_out: match reviewed.left_out {
                        LeftOut::No => LeftOutItem::No,
                        LeftOut::Itself => LeftOutItem::Itself,
                        LeftOut::WithFolder => LeftOutItem::WithFolder,
                    },
                    can_leave_out: reviewed.can_leave_out,
                })
            })
            .collect();
        CompareRowsItem { total, from, rows }
    })
}

/// Lets go of comparison `id`, stopping it if it is being made.
#[command]
pub async fn compare_close(id: u32) -> CmdResult<()> {
    if let Some(one) = open().as_mut().and_then(|all| all.remove(&id)) {
        one.stop.abort();
    }
    Ok(())
}

/// Queues what comparison `id` shows in its state `revision`. The core refuses to delete from a
/// guarded server without `deletions_confirmed`.
#[command]
pub async fn sync_start(
    id: u32,
    revision: u32,
    deletions_confirmed: bool,
    state: State<'_, Option<Sessions>>,
) -> CmdResult<SyncStartItem> {
    let sessions = state.as_ref().ok_or(CommandError::NoPersonalFolder)?;
    let (explorer, review) = open()
        .as_ref()
        .and_then(|all| all.get(&id))
        .and_then(|one| Some((one.explorer.clone(), one.review.clone()?)))
        .ok_or(CommandError::NotFound)?;
    Ok(
        match sessions.core().start_sync(
            &explorer.key,
            explorer.files,
            &review,
            revision,
            deletions_confirmed,
        ) {
            Ok(id) => SyncStartItem::Queued {
                id: TransferIdItem(id.0),
            },
            Err(SyncRefused::Nothing) => SyncStartItem::Nothing,
            Err(SyncRefused::NotAsShown) => SyncStartItem::NotAsShown,
            Err(SyncRefused::MustConfirmGuarded { server, deleted }) => {
                SyncStartItem::MustConfirm { server, deleted }
            }
        },
    )
}
