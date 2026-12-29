//! The workspace to restore (SSH-46): what is saved comes back as it was, a new save replaces
//! the old one whole, and the next start knows whether the last run ended or was cut short.

use spelaionssh_store::{
    ConnectionRef, FilesPanel, PreviousRun, SavedLayout, SavedPane, SavedTab, SavedWindow,
    SharedLayout, SplitDirection, Store, Workspace,
};

fn pane(connection: ConnectionRef, custom_name: Option<&str>) -> SavedLayout {
    SavedLayout::Pane(SavedPane {
        connection,
        custom_name: custom_name.map(str::to_owned),
    })
}

fn two_windows() -> Workspace {
    Workspace {
        windows: vec![
            SavedWindow {
                tabs: vec![
                    SavedTab {
                        layout: pane(ConnectionRef::personal("web-1"), Some("deploy")),
                        focused: 0,
                        zoomed: false,
                    },
                    SavedTab {
                        layout: SavedLayout::Split {
                            direction: SplitDirection::Row,
                            children: vec![
                                SharedLayout {
                                    share: 0.3,
                                    layout: pane(
                                        ConnectionRef::in_folder("/teams/ops", "db-1"),
                                        None,
                                    ),
                                },
                                SharedLayout {
                                    share: 0.7,
                                    layout: SavedLayout::Split {
                                        direction: SplitDirection::Column,
                                        children: vec![
                                            SharedLayout {
                                                share: 0.5,
                                                layout: pane(
                                                    ConnectionRef::personal("web-1"),
                                                    None,
                                                ),
                                            },
                                            SharedLayout {
                                                share: 0.5,
                                                layout: pane(
                                                    ConnectionRef::personal("web-2"),
                                                    None,
                                                ),
                                            },
                                        ],
                                    },
                                },
                            ],
                        },
                        focused: 2,
                        zoomed: true,
                    },
                ],
                active: Some(1),
                files: FilesPanel {
                    width: Some(612.5),
                    local_share: Some(0.35),
                },
            },
            SavedWindow {
                tabs: vec![SavedTab {
                    layout: pane(ConnectionRef::personal("web-2"), None),
                    focused: 0,
                    zoomed: false,
                }],
                active: Some(0),
                files: FilesPanel::default(),
            },
        ],
    }
}

#[tokio::test]
async fn a_saved_workspace_comes_back_as_it_was_after_reopening_the_file() {
    let dir = spelaionssh_testing::folder();
    let path = dir.path().join("state.db");
    let store = Store::open(&path).await.unwrap();
    assert_eq!(store.workspace().await.unwrap(), Workspace::default());
    store.save_workspace(two_windows()).await.unwrap();
    drop(store);
    let store = Store::open(&path).await.unwrap();
    assert_eq!(store.workspace().await.unwrap(), two_windows());
}

#[tokio::test]
async fn a_new_save_replaces_the_old_one_whole() {
    let dir = spelaionssh_testing::folder();
    let store = Store::open(dir.path().join("state.db")).await.unwrap();
    store.save_workspace(two_windows()).await.unwrap();
    let one = Workspace {
        windows: vec![SavedWindow {
            tabs: vec![SavedTab {
                layout: pane(ConnectionRef::personal("web-3"), None),
                focused: 0,
                zoomed: false,
            }],
            active: Some(0),
            files: FilesPanel::default(),
        }],
    };
    store.save_workspace(one.clone()).await.unwrap();
    assert_eq!(store.workspace().await.unwrap(), one);
    store.save_workspace(Workspace::default()).await.unwrap();
    assert_eq!(store.workspace().await.unwrap(), Workspace::default());
}

#[tokio::test]
async fn a_focus_past_the_panes_and_an_active_tab_past_the_strip_are_brought_back_in() {
    let dir = spelaionssh_testing::folder();
    let store = Store::open(dir.path().join("state.db")).await.unwrap();
    store
        .save_workspace(Workspace {
            windows: vec![SavedWindow {
                tabs: vec![SavedTab {
                    layout: pane(ConnectionRef::personal("web-1"), None),
                    focused: 7,
                    zoomed: false,
                }],
                active: Some(5),
                files: FilesPanel::default(),
            }],
        })
        .await
        .unwrap();
    let back = store.workspace().await.unwrap();
    assert_eq!(back.windows[0].tabs[0].focused, 0);
    assert_eq!(back.windows[0].active, None);
}

#[tokio::test]
async fn the_next_start_knows_whether_the_last_run_ended_or_was_cut_short() {
    let dir = spelaionssh_testing::folder();
    let path = dir.path().join("state.db");
    let store = Store::open(&path).await.unwrap();
    assert_eq!(store.begin_run().await.unwrap(), PreviousRun::None);
    store.end_run().await.unwrap();
    drop(store);

    let store = Store::open(&path).await.unwrap();
    assert_eq!(store.begin_run().await.unwrap(), PreviousRun::Ended);
    // It crashes here: nothing says it ended.
    drop(store);

    let store = Store::open(&path).await.unwrap();
    assert_eq!(store.begin_run().await.unwrap(), PreviousRun::CutShort);
    store.end_run().await.unwrap();
    assert_eq!(store.begin_run().await.unwrap(), PreviousRun::Ended);
}

#[tokio::test]
async fn a_files_panel_size_that_is_not_one_is_saved_as_the_default() {
    let dir = spelaionssh_testing::folder();
    let store = Store::open(dir.path().join("state.db")).await.unwrap();
    for (width, local_share) in [
        (f64::NAN, 1.0),
        (-3.0, 0.0),
        (0.0, f64::INFINITY),
        (f64::INFINITY, -0.5),
    ] {
        store
            .save_workspace(Workspace {
                windows: vec![SavedWindow {
                    tabs: Vec::new(),
                    active: None,
                    files: FilesPanel {
                        width: Some(width),
                        local_share: Some(local_share),
                    },
                }],
            })
            .await
            .unwrap();
        let back = store.workspace().await.unwrap();
        assert_eq!(
            back.windows[0].files,
            FilesPanel::default(),
            "{width} {local_share}"
        );
    }
}
