//! Input groups (ADR-009, WORK-4): sets of sessions held by the core, to which what the person
//! types in one member is written, by the core, to every member in the same order.
//!
//! This module keeps who is in which group: a session is in at most one, a group with no
//! members is gone, and a group's id is never used again. The repetition itself is the
//! core's (`Shared::repeat`): a member's actor decides that a view's input may reach its
//! program (ADR-020's speaking view) and that it goes to the group
//! ([`InputOrigin::reaches_group`](crate::InputOrigin::reaches_group)), then hands it to the
//! core, which, under one lock, queues it for every member, that member included. Every
//! member's queue therefore holds the group's inputs in one order, whoever typed them.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

use crate::session::{GroupId, SessionId};

/// An input group as [`crate::Core::groups`] lists it and [`crate::CoreEvent::GroupChanged`]
/// announces it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputGroup {
    pub group: GroupId,
    /// Its members, in the order they joined.
    pub members: Vec<SessionId>,
    /// The members that are not connected now: the group skips them, and they do not get
    /// later what was typed meanwhile.
    pub not_connected: Vec<SessionId>,
}

/// Whether the person was asked before a session joins a group. A session whose connection
/// asks first ([`spelaionssh_config::ResolvedConnection::guarded`], a production server)
/// joins only once the window asked and the person said yes (ADR-009, ADR-017).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Joining {
    /// Nobody was asked: only a session whose connection does not ask first joins.
    NotAsked,
    /// The window asked the person, naming the session, and they said yes.
    PersonAgreed,
}

/// Why a session did not join a group.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum GroupError {
    #[error("there is no session {0}")]
    NoSession(u64),
    #[error("there is no input group {0}: it may have lost its last member")]
    NoGroup(u64),
    /// The session's connection asks before it joins, and the call did not say the person
    /// agreed.
    #[error("{name} asks before joining an input group: the person must agree first")]
    MustAsk { name: String },
}

/// Who is in which group.
#[derive(Debug, Default)]
pub(crate) struct Groups {
    members: BTreeMap<GroupId, Vec<SessionId>>,
    of: HashMap<SessionId, GroupId>,
    /// The last id given; ids start at 1 and are never used again.
    last: u64,
}

impl Groups {
    /// The group `session` is in.
    pub(crate) fn group_of(&self, session: SessionId) -> Option<GroupId> {
        self.of.get(&session).copied()
    }

    /// The members of `group`, in the order they joined; empty for a group that is gone.
    pub(crate) fn members(&self, group: GroupId) -> &[SessionId] {
        self.members.get(&group).map_or(&[], Vec::as_slice)
    }

    /// Every group, in the order they were made.
    pub(crate) fn all(&self) -> impl Iterator<Item = (GroupId, &[SessionId])> {
        self.members
            .iter()
            .map(|(group, members)| (*group, members.as_slice()))
    }

    /// Whether `session` may join `group` without changing anything: it is in it already.
    pub(crate) fn already_in(&self, group: Option<GroupId>, session: SessionId) -> bool {
        group.is_some() && self.group_of(session) == group
    }

    /// Puts `session` in `group`, or in a new group of its own when `group` is `None`. It
    /// leaves the group it was in first. Returns the group it is in now and every group whose
    /// members changed, in the order they changed.
    pub(crate) fn join(
        &mut self,
        group: Option<GroupId>,
        session: SessionId,
    ) -> Result<(GroupId, Vec<GroupId>), GroupError> {
        if let Some(group) = group {
            if self.already_in(Some(group), session) {
                return Ok((group, Vec::new()));
            }
            if !self.members.contains_key(&group) {
                return Err(GroupError::NoGroup(group.0));
            }
        }
        let mut changed: Vec<GroupId> = self.leave(session).into_iter().collect();
        let group = match group {
            // Not the group it left: that case returned above, so this one still exists.
            Some(group) => group,
            None => {
                self.last += 1;
                GroupId(self.last)
            }
        };
        self.members.entry(group).or_default().push(session);
        self.of.insert(session, group);
        changed.push(group);
        Ok((group, changed))
    }

    /// Takes `session` out of its group. Returns the group, which is gone if it was its last
    /// member.
    pub(crate) fn leave(&mut self, session: SessionId) -> Option<GroupId> {
        let group = self.of.remove(&session)?;
        if let Some(members) = self.members.get_mut(&group) {
            members.retain(|member| *member != session);
            if members.is_empty() {
                self.members.remove(&group);
            }
        }
        Some(group)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: SessionId = SessionId(1);
    const B: SessionId = SessionId(2);
    const C: SessionId = SessionId(3);

    #[test]
    fn a_new_group_holds_its_first_member_and_the_next_join_it_in_order() {
        let mut groups = Groups::default();
        let (group, changed) = groups.join(None, B).expect("a new group");
        assert_eq!(changed, [group]);
        groups.join(Some(group), A).expect("joined");
        groups.join(Some(group), C).expect("joined");
        assert_eq!(groups.members(group), [B, A, C]);
        assert_eq!(groups.group_of(A), Some(group));
    }

    #[test]
    fn a_session_is_in_at_most_one_group() {
        let mut groups = Groups::default();
        let (first, _) = groups.join(None, A).expect("a group");
        groups.join(Some(first), B).expect("joined");
        let (second, changed) = groups.join(None, B).expect("another group");
        assert_ne!(first, second);
        assert_eq!(changed, [first, second], "the group it left changed too");
        assert_eq!(groups.members(first), [A]);
        assert_eq!(groups.members(second), [B]);
        assert_eq!(groups.group_of(B), Some(second));
    }

    #[test]
    fn joining_the_group_it_is_in_changes_nothing() {
        let mut groups = Groups::default();
        let (group, _) = groups.join(None, A).expect("a group");
        let (again, changed) = groups.join(Some(group), A).expect("still in it");
        assert_eq!(again, group);
        assert!(changed.is_empty());
        assert_eq!(groups.members(group), [A]);
    }

    #[test]
    fn a_group_with_no_members_is_gone_and_its_id_never_comes_back() {
        let mut groups = Groups::default();
        let (group, _) = groups.join(None, A).expect("a group");
        assert_eq!(groups.leave(A), Some(group));
        assert!(groups.members(group).is_empty());
        assert_eq!(groups.all().count(), 0);
        assert_eq!(
            groups.join(Some(group), B),
            Err(GroupError::NoGroup(group.0))
        );
        assert_eq!(groups.group_of(B), None, "a refused join leaves nothing");
        let (next, _) = groups.join(None, B).expect("a group");
        assert!(next > group);
    }

    #[test]
    fn leaving_when_in_no_group_changes_nothing() {
        let mut groups = Groups::default();
        assert_eq!(groups.leave(A), None);
    }

    #[test]
    fn a_join_refused_for_a_missing_group_keeps_the_session_where_it_was() {
        let mut groups = Groups::default();
        let (group, _) = groups.join(None, A).expect("a group");
        assert!(groups.join(Some(GroupId(99)), A).is_err());
        assert_eq!(groups.group_of(A), Some(group));
        assert_eq!(groups.members(group), [A]);
    }
}
