//! What of the sessions each window has (SSH-41, SSH-417): the tabs on their way to it, those its
//! page shows, the sessions its page opened and has not shown yet, and its views. The core knows
//! nothing of windows (ADR-004), and a page that has died can neither close its tabs nor give them
//! away: here is what is left of it when its window goes.
//!
//! A tab is in one place at a time: it leaves the window it came from as it is moved, and is the
//! page's that takes it at that moment, before that page says so itself.

use std::collections::{HashMap, HashSet};

use crate::sessions::{SessionIdItem, ViewIdItem};
use crate::windows::MovedTab;

/// What one window has.
#[derive(Default)]
struct Has {
    /// The tabs waiting for its page to take them.
    arriving: Vec<MovedTab>,
    /// The tabs its page shows, as it last said, and those it took since.
    shown: Vec<MovedTab>,
    /// The sessions its page opened and has not shown yet.
    opened: Vec<SessionIdItem>,
    views: Vec<ViewIdItem>,
    /// Its page has died: the tabs it showed are still open.
    died: bool,
}

/// What a window that is gone leaves behind.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Left {
    /// The tabs for another window to show: the ones its page never took and, when the page died,
    /// the ones it showed.
    pub(crate) tabs: Vec<MovedTab>,
    /// The sessions no tab is known of, in any window: nobody could see or close them.
    pub(crate) unseen: Vec<SessionIdItem>,
    /// Its views, which draw nothing more: one left attached would hold its session back.
    pub(crate) views: Vec<ViewIdItem>,
}

/// Every window's, by its label.
#[derive(Default)]
pub(crate) struct WindowTabs {
    open: HashMap<String, Has>,
    /// The windows that are gone. No label is used twice (`Windows::new_label`), so whatever still
    /// comes for one of these comes late.
    gone: HashSet<String>,
}

impl WindowTabs {
    /// `None` for a window that is gone.
    fn of(&mut self, label: &str) -> Option<&mut Has> {
        (!self.gone.contains(label)).then(|| self.open.entry(label.to_owned()).or_default())
    }

    /// `tabs` wait for the window `to`, and are no longer of the window `from`, if they were of
    /// one. `false`, with nothing changed, when `to` is gone.
    pub(crate) fn moved(&mut self, from: Option<&str>, to: &str, tabs: &[MovedTab]) -> bool {
        let Some(target) = self.of(to) else {
            return false;
        };
        target.arriving.extend_from_slice(tabs);
        if let Some(source) = from.and_then(|from| self.open.get_mut(from)) {
            let left = |session: SessionIdItem| !tabs.iter().any(|tab| tab.session == session);
            source.shown.retain(|tab| left(tab.session));
            source.opened.retain(|session| left(*session));
        }
        true
    }

    /// The tabs waiting for the window `label`, which its page takes: each is given once.
    pub(crate) fn taken(&mut self, label: &str) -> Vec<MovedTab> {
        let Some(has) = self.of(label) else {
            return Vec::new();
        };
        let tabs = std::mem::take(&mut has.arriving);
        has.shown.extend_from_slice(&tabs);
        tabs
    }

    /// `tabs` stay in the window `label`: they were going to one that did not open.
    pub(crate) fn kept(&mut self, label: &str, tabs: Vec<MovedTab>) {
        if let Some(has) = self.of(label) {
            has.shown.extend(tabs);
        }
    }

    /// The window `label`'s page shows `tabs`, and no other.
    pub(crate) fn shows(&mut self, label: &str, tabs: Vec<MovedTab>) {
        if let Some(has) = self.of(label) {
            has.opened
                .retain(|session| !tabs.iter().any(|tab| tab.session == *session));
            has.shown = tabs;
        }
    }

    /// The window `label`'s page opened `session`. `false` when the window is gone: nobody will
    /// show it.
    pub(crate) fn opened(&mut self, label: &str, session: SessionIdItem) -> bool {
        self.of(label).map(|has| has.opened.push(session)).is_some()
    }

    /// The window `label`'s page attached `view`. `false` when the window is gone.
    pub(crate) fn attached(&mut self, label: &str, view: ViewIdItem) -> bool {
        self.of(label).map(|has| has.views.push(view)).is_some()
    }

    /// The window `label`'s page detached `view`.
    pub(crate) fn detached(&mut self, label: &str, view: ViewIdItem) {
        if let Some(has) = self.of(label) {
            has.views.retain(|other| *other != view);
        }
    }

    /// The window `label`'s page has died: it closes nothing any more.
    pub(crate) fn died(&mut self, label: &str) {
        if let Some(has) = self.of(label) {
            has.died = true;
        }
    }

    /// The window `label` is gone, and this is what it leaves: nothing that another window has.
    pub(crate) fn gone(&mut self, label: &str) -> Left {
        self.gone.insert(label.to_owned());
        let Some(has) = self.open.remove(label) else {
            return Left::default();
        };
        let mut known: Vec<SessionIdItem> = self
            .open
            .values()
            .flat_map(|other| other.shown.iter().chain(&other.arriving))
            .map(|tab| tab.session)
            .collect();
        let shown = if has.died { has.shown } else { Vec::new() };
        let mut tabs = Vec::new();
        for tab in shown.into_iter().chain(has.arriving) {
            if !known.contains(&tab.session) {
                known.push(tab.session);
                tabs.push(tab);
            }
        }
        let mut unseen = has.opened;
        unseen.retain(|session| !known.contains(session));
        Left {
            tabs,
            unseen,
            views: has.views,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connections::{ConnectionKeyItem, ProtocolItem};

    fn tab(session: u64) -> MovedTab {
        MovedTab {
            session: SessionIdItem(session),
            key: ConnectionKeyItem {
                folder: None,
                id: format!("server-{session}"),
            },
            name: format!("server {session}"),
            host: "192.0.2.1".into(),
            user: None,
            protocol: ProtocolItem::Ssh,
            guarded_type: None,
            environment: None,
            custom_name: None,
            remote_title: None,
            quick: None,
            container: None,
            pod: None,
            files_panel: false,
            tell_when_done: false,
        }
    }

    fn sessions(tabs: &[MovedTab]) -> Vec<u64> {
        tabs.iter().map(|tab| tab.session.0).collect()
    }

    #[test]
    fn the_tabs_of_a_dead_page_are_left_as_it_last_showed_them() {
        let mut windows = WindowTabs::default();
        windows.shows("main", vec![tab(1)]);
        windows.shows("dead", vec![tab(2), tab(3)]);
        let named = MovedTab {
            custom_name: Some("mine".into()),
            ..tab(3)
        };
        windows.shows("dead", vec![named.clone()]);
        // One it never took goes too.
        assert!(windows.moved(Some("main"), "dead", &[tab(4)]));
        windows.died("dead");
        assert_eq!(windows.gone("dead").tabs, [named, tab(4)]);
        // Given once.
        assert_eq!(windows.gone("dead"), Left::default());
    }

    #[test]
    fn a_living_page_closes_its_own_tabs() {
        let mut windows = WindowTabs::default();
        windows.shows("alive", vec![tab(1)]);
        assert!(windows.moved(None, "alive", &[tab(2)]));
        assert_eq!(sessions(&windows.gone("alive").tabs), [2]);
    }

    #[test]
    fn a_session_that_another_window_has_is_never_left() {
        let mut windows = WindowTabs::default();
        for session in 1..=4 {
            assert!(windows.opened("dead", SessionIdItem(session)));
        }
        windows.shows("dead", vec![tab(1), tab(2), tab(3)]);
        // On its way to another window, and shown there; the dead page said nothing since, or
        // what it had said before came late.
        assert!(windows.moved(Some("dead"), "main", &[tab(1), tab(2), tab(4)]));
        assert_eq!(sessions(&windows.taken("main")), [1, 2, 4]);
        windows.shows("main", vec![tab(1), tab(4)]);
        assert!(windows.moved(Some("main"), "third", &[tab(4)]));
        windows.shows("dead", vec![tab(1), tab(3), tab(4)]);
        windows.died("dead");
        let left = windows.gone("dead");
        assert_eq!(sessions(&left.tabs), [3]);
        assert_eq!(left.unseen, []);
    }

    #[test]
    fn a_tab_taken_by_a_page_that_dies_before_it_shows_it_is_left() {
        let mut windows = WindowTabs::default();
        windows.shows("main", vec![tab(1)]);
        assert!(windows.moved(Some("main"), "dead", &[tab(1)]));
        assert_eq!(sessions(&windows.taken("dead")), [1]);
        windows.died("dead");
        assert_eq!(sessions(&windows.gone("dead").tabs), [1]);
    }

    #[test]
    fn a_session_opened_and_never_shown_is_left_unseen() {
        let mut windows = WindowTabs::default();
        assert!(windows.opened("dead", SessionIdItem(1)));
        assert!(windows.opened("dead", SessionIdItem(2)));
        windows.shows("dead", vec![tab(1)]);
        windows.died("dead");
        let left = windows.gone("dead");
        assert_eq!(sessions(&left.tabs), [1]);
        assert_eq!(left.unseen, [SessionIdItem(2)]);
        // One that opens later has no window at all, nor does a tab moved there.
        assert!(!windows.opened("dead", SessionIdItem(3)));
        assert!(!windows.moved(Some("main"), "dead", &[tab(4)]));
    }

    #[test]
    fn a_window_leaves_the_views_its_page_did_not_detach() {
        let mut windows = WindowTabs::default();
        assert!(windows.attached("dead", ViewIdItem(1)));
        assert!(windows.attached("dead", ViewIdItem(2)));
        windows.detached("dead", ViewIdItem(1));
        assert_eq!(windows.gone("dead").views, [ViewIdItem(2)]);
        assert!(!windows.attached("dead", ViewIdItem(3)));
    }
}
