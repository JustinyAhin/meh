#[cfg(test)]
mod tests;

use super::{
    Board, Notice, Problem,
    replica::{Dataset, Replica},
};
use crate::{
    now_ms,
    sidebar::{ChatGroups, ordinary_chat},
};
use meh_link::api::{
    Index,
    chat_groups::{Edit, EditGroups, Membership},
    layout::Target,
};
use meh_proto::id::{DeviceId, ThreadId};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs, io,
    path::Path,
};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Saved {
    replica: DeviceId,
    remote: Membership,
    pending: VecDeque<Edit>,
    folded: BTreeSet<ThreadId>,
    legacy: BTreeMap<ThreadId, Vec<ThreadId>>,
    #[serde(default)]
    source: Option<ChatGroups>,
    #[serde(default)]
    changed: BTreeMap<ThreadId, Vec<ThreadId>>,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            replica: DeviceId::made_at(now_ms()),
            remote: Membership::default(),
            pending: VecDeque::new(),
            folded: BTreeSet::new(),
            legacy: BTreeMap::new(),
            source: None,
            changed: BTreeMap::new(),
        }
    }
}

impl Saved {
    fn older_edits(&mut self, source: ChatGroups) {
        let Some(previous) = self.source.replace(source.clone()) else {
            return;
        };
        let (before, folded) = previous.into_parts();
        let (after, now_folded) = source.clone().into_parts();
        let projected = self.projected();
        for main in folded.symmetric_difference(&now_folded) {
            if now_folded.contains(main) {
                self.folded.insert(*main);
            } else {
                self.folded.remove(main);
            }
        }
        for (&main, members) in &before {
            for &child in members {
                if after.get(&main).is_some_and(|ids| ids.contains(&child)) {
                    continue;
                }
                for unresolved in [&mut self.legacy, &mut self.changed] {
                    if let Some(ids) = unresolved.get_mut(&main) {
                        ids.retain(|id| *id != child);
                    }
                }
                if projected
                    .groups
                    .get(&main)
                    .is_some_and(|ids| ids.contains(&child))
                    && let Some(edit) = projected.removal(child)
                {
                    self.pending.push_back(edit);
                }
            }
        }
        for (main, members) in after {
            if let Some(old) = before.get(&main) {
                let kept = old.iter().filter(|id| members.contains(id));
                if !kept.eq(members.iter().filter(|id| old.contains(id))) {
                    self.pending.push_back(Edit::Order {
                        main,
                        children: members.clone(),
                    });
                }
            }
            for child in members {
                if !before.get(&main).is_some_and(|ids| ids.contains(&child)) {
                    self.changed.entry(main).or_default().push(child);
                }
            }
        }
    }

    fn import(&mut self, index: &Index) {
        let known = |id: &ThreadId| {
            index.threads.get(id).is_some_and(|listed| {
                listed.summary.parent.is_none() && index.state.is_for_chats(listed.project)
            })
        };
        self.changed.retain(|&main, missing| {
            if known(&main) {
                let children: Vec<_> = missing.extract_if(.., |id| known(id)).collect();
                if !children.is_empty() {
                    self.pending.push_back(Edit::Group { main, children });
                }
            }
            !missing.is_empty()
        });
        if self.legacy.is_empty() {
            return;
        }
        let (original, _) = self.source.clone().unwrap_or_default().into_parts();
        self.legacy.retain(|&main, missing| {
            if known(&main)
                && missing.extract_if(.., |id| known(id)).count() > 0
                && let Some(order) = original.get(&main)
            {
                let children = order.iter().copied().filter(known).collect();
                self.pending.push_back(Edit::Import { main, children });
            }
            !missing.is_empty()
        });
    }

    fn next(&self, remote: &Membership, edit: Edit) -> EditGroups {
        EditGroups {
            replica: self.replica,
            sequence: remote.ack(self.replica) + 1,
            edit,
        }
    }

    fn projected(&self) -> Membership {
        let mut membership = self.remote.clone();
        for edit in &self.pending {
            membership.apply(&self.next(&membership, edit.clone()), |_| true);
        }
        membership
    }

    fn restore(&mut self, remote: &Membership) {
        let previous = self.remote.ack(self.replica);
        let replica = DeviceId::made_at(now_ms());
        for edit in &mut self.pending {
            if let Edit::Remove { children, .. } = edit {
                for (author, sequence) in children.values_mut() {
                    if *author == self.replica && *sequence > previous {
                        *author = replica;
                        *sequence -= previous;
                    }
                }
            }
        }
        self.replica = replica;
        self.remote = remote.clone();
    }

    fn receive(&mut self, remote: &Membership) {
        let acknowledged = remote.ack(self.replica);
        let previous = self.remote.ack(self.replica);
        if remote.revision < self.remote.revision || acknowledged < previous {
            return;
        }
        self.pending
            .drain(..self.pending.len().min((acknowledged - previous) as usize));
        self.remote = remote.clone();
    }
}

pub(super) type Groups = Replica<Saved>;

impl Dataset for Saved {
    type Request = EditGroups;
    const SYNC_ERROR: &'static str = "Couldn't sync chat groups";
    const NAME: &'static str = "chat groups";
    fn replica(board: &mut Board) -> &mut Groups {
        &mut board.groups
    }
    fn ack(remote: &Membership, device: DeviceId) -> u64 {
        remote.ack(device)
    }
    fn receive(board: &mut Board, remote: &Membership) {
        board.refresh_groups(Some(remote), false)
    }
}

impl Groups {
    pub(super) fn legacy_folds(&self) -> &BTreeSet<ThreadId> {
        &self.saved.folded
    }

    fn load(home: &Path, device: DeviceId) -> io::Result<Self> {
        let mut groups = Self::open(&home.join("chat-groups-v2"), device, || {
            let before = ChatGroups::load(&home.join("chat-groups-v1.json"))?;
            let (legacy, folded) = before.clone().into_parts();
            Ok(Saved {
                legacy,
                source: Some(before),
                folded,
                ..Saved::default()
            })
        })?;
        let legacy = home.join("chat-groups-v1.json");
        if legacy.try_exists()? {
            let source = ChatGroups::load(&legacy)?;
            if Some(&source) != groups.saved.source.as_ref() {
                let mut next = groups.saved.clone();
                next.older_edits(source);
                groups.keep(next)?;
            }
        }
        Ok(groups)
    }

    pub(super) fn has_legacy(&self) -> bool {
        !self.saved.legacy.is_empty() || !self.saved.changed.is_empty()
    }
}

impl Board {
    pub fn load_chat_groups(&mut self, home: &Path) -> io::Result<()> {
        let device = self
            .link
            .as_ref()
            .ok_or_else(|| io::Error::other("No pairing"))?
            .paired()
            .device;
        self.groups = Groups::blocked();
        self.chat_groups = ChatGroups::default();
        self.groups = Groups::load(home, device)?;
        self.refresh_groups(None, false);
        Ok(())
    }

    pub fn forget_chat_groups(home: &Path) -> io::Result<()> {
        for result in [
            fs::remove_file(home.join("chat-groups-v1.json")),
            fs::remove_dir_all(home.join("chat-groups-v2")),
        ] {
            if let Err(error) = result
                && error.kind() != io::ErrorKind::NotFound
            {
                return Err(error);
            }
        }
        Ok(())
    }

    pub(super) fn show_groups(&mut self) {
        let saved = &self.groups.saved;
        let mut shown = saved.projected();
        for (&main, missing) in &saved.legacy {
            let edit = Edit::Import {
                main,
                children: missing.clone(),
            };
            shown.apply(&saved.next(&shown, edit), |_| true);
        }
        for (&main, missing) in &saved.changed {
            let edit = Edit::Group {
                main,
                children: missing.clone(),
            };
            shown.apply(&saved.next(&shown, edit), |_| true);
        }
        let layout = self.projected_layout();
        self.chat_groups =
            ChatGroups::from_parts(shown.groups, |id| layout.folded(Target::Group(id)));
        self.has_changed = true;
    }

    pub(super) fn refresh_groups(&mut self, response: Option<&Membership>, first_snapshot: bool) {
        if self.groups.blocked {
            return;
        }
        let mut next = self.groups.saved.clone();
        if let Some(remote) = response.or(self
            .index
            .chat_groups
            .as_ref()
            .filter(|_| self.is_up_to_date()))
        {
            if first_snapshot
                && (remote.revision < next.remote.revision
                    || remote.ack(next.replica) < next.remote.ack(next.replica))
            {
                self.groups.reconnect();
                next.restore(remote);
            } else {
                if remote.ack(next.replica) > next.remote.ack(next.replica)
                    && remote.conflicts.contains(&next.replica)
                {
                    self.notice(Notice::Problem(Problem::once(
                        "Some chats couldn't be grouped",
                        "A chat is unavailable or already belongs to another group.",
                    )));
                }
                next.receive(remote);
            }
        }
        next.import(&self.index);
        if next != self.groups.saved
            && let Err(error) = self.groups.keep(next)
        {
            self.notice(Notice::Problem(Problem::once(
                "Couldn't save chat groups",
                error.to_string(),
            )));
            self.groups.blocked = true;
        }
        self.show_groups();
    }

    pub fn group_chats(&mut self, main: ThreadId, children: &[ThreadId]) -> io::Result<()> {
        if !self.chat_groups.can_group(main, children)
            || !ordinary_chat(&self.index, main)
            || !children
                .iter()
                .all(|&child| ordinary_chat(&self.index, child))
        {
            return Err(io::Error::other("Select chats that can go together"));
        }
        let mut next = self.groups.saved.clone();
        next.pending.push_back(Edit::Group {
            main,
            children: children.to_vec(),
        });
        self.save_groups(next)?;
        let target = Target::Group(main);
        if self.is_folded(target) {
            self.set_fold(target, false)?;
        }
        Ok(())
    }

    pub fn ungroup_chat(&mut self, id: ThreadId) -> io::Result<()> {
        let mut next = self.groups.saved.clone();
        if let Some(edit) = next.projected().removal(id) {
            next.pending.push_back(edit);
        }
        for unresolved in [&mut next.legacy, &mut next.changed] {
            unresolved.remove(&id);
            unresolved.retain(|_, children| {
                children.retain(|child| *child != id);
                !children.is_empty()
            });
        }
        self.save_groups(next)
    }

    fn save_groups(&mut self, next: Saved) -> io::Result<()> {
        self.groups.keep(next)?;
        self.show_groups();
        self.send_groups();
        Ok(())
    }

    pub(super) fn send_groups(&mut self) {
        if self.index.chat_groups.is_none() {
            return;
        }
        let saved = &self.groups.saved;
        let Some(edit) = saved.pending.front() else {
            return;
        };
        if let Edit::Group { main, children } = edit
            && std::iter::once(main).chain(children).any(|id| {
                self.index
                    .threads
                    .get(id)
                    .is_some_and(crate::outbox::is_starting)
            })
        {
            return;
        }
        let asked = saved.next(&saved.remote, edit.clone());
        let token = (asked.replica, asked.sequence);
        Groups::send(self, asked, token);
    }
}
