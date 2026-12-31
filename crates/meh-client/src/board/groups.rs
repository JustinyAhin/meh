#[cfg(test)]
mod tests;

use super::{Board, Happened, Notice, Problem, What};
use crate::{
    now_ms, queue,
    sidebar::{ChatGroups, ordinary_chat},
};
use meh_link::{
    api::{
        ErrorCode, Index,
        chat_groups::{Edit, EditGroups, Membership},
    },
    client::ClientError,
    keys::{one_at_a_time, replace_private},
};
use meh_proto::id::{DeviceId, ThreadId};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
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

#[derive(Default)]
pub(super) struct Groups {
    saved: Saved,
    file: Option<PathBuf>,
    sending: Option<(DeviceId, u64)>,
    blocked: bool,
    pub(super) retry: bool,
    failure_reported: bool,
}

impl Groups {
    fn open(home: &Path, device: DeviceId) -> io::Result<Self> {
        let dir = home.join("chat-groups-v2");
        fs::create_dir_all(&dir)?;
        let file = dir.join(format!("{device}.json"));
        let saved: Saved = one_at_a_time(&file, || match fs::read(&file) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let before = ChatGroups::load(&home.join("chat-groups-v1.json"))?;
                let (legacy, folded) = before.clone().into_parts();
                let saved = Saved {
                    legacy,
                    source: Some(before),
                    folded,
                    ..Saved::default()
                };
                replace_private(&file, &serde_json::to_vec(&saved)?)?;
                Ok(saved)
            }
            Err(error) => Err(error),
        })?;
        let mut groups = Self {
            saved,
            file: Some(file),
            ..Self::default()
        };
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

    pub(super) fn reconnect(&mut self) {
        self.sending = None;
        self.retry = false;
    }

    fn keep(&mut self, next: Saved) -> io::Result<()> {
        if self.blocked {
            return Err(io::Error::other("Couldn't read the saved chat groups"));
        }
        if let Some(file) = &self.file {
            one_at_a_time(file, || {
                if serde_json::from_slice::<Saved>(&fs::read(file)?)? != self.saved {
                    return Err(io::Error::other(
                        "Chat groups changed in another app. Restart the app.",
                    ));
                }
                replace_private(file, &serde_json::to_vec(&next)?)
            })?;
        }
        self.saved = next;
        Ok(())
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
        self.groups = Groups {
            blocked: true,
            ..Groups::default()
        };
        self.chat_groups = ChatGroups::default();
        self.groups = Groups::open(home, device)?;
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

    fn show_groups(&mut self) {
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
        self.chat_groups = ChatGroups::from_parts(shown.groups, &saved.folded);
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
        next.folded.remove(&main);
        next.pending.push_back(Edit::Group {
            main,
            children: children.to_vec(),
        });
        self.save_groups(next)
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
        next.folded.remove(&id);
        self.save_groups(next)
    }

    pub fn toggle_group(&mut self, main: ThreadId) -> io::Result<()> {
        if self.chat_groups.is_main(main) {
            let mut next = self.groups.saved.clone();
            if !next.folded.remove(&main) {
                next.folded.insert(main);
            }
            self.save_groups(next)?;
        }
        Ok(())
    }

    fn save_groups(&mut self, next: Saved) -> io::Result<()> {
        self.groups.keep(next)?;
        self.show_groups();
        self.send_groups();
        Ok(())
    }

    pub(super) fn send_groups(&mut self) {
        if !self.is_up_to_date()
            || self.index.chat_groups.is_none()
            || self.groups.blocked
            || self.groups.sending.is_some()
            || self.groups.retry
        {
            return;
        }
        let saved = &self.groups.saved;
        let (Some(edit), Some(link)) = (saved.pending.front(), &self.link) else {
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
        self.groups.sending = Some(token);
        let generation = self.gateways.load(Ordering::Acquire);
        let answer = link.tell(asked);
        let happens = self.happens.clone();
        link.spawn(async move {
            let result = answer.await;
            let _ = happens.send(Happened(What::Acted(Box::new(move |board| {
                if generation != board.gateways.load(Ordering::Acquire)
                    || board.groups.sending != Some(token)
                {
                    return vec![];
                }
                board.groups.sending = None;
                match result {
                    Ok(remote) if remote.ack(token.0) >= token.1 => {
                        board.groups.failure_reported = false;
                        board.refresh_groups(Some(&remote), false)
                    }
                    Err(ClientError::Refused {
                        code: ErrorCode::Failed,
                        ..
                    }) => {
                        if !board.groups.failure_reported {
                            board.notice(Notice::Problem(Problem::once(
                                "Couldn't sync chat groups",
                                "Edits are saved on this device. The app will try again.",
                            )));
                            board.groups.failure_reported = true;
                        }
                        board.groups.retry = true;
                    }
                    Err(error) if queue::isnt_decided(&error) => board.groups.retry = true,
                    other => {
                        board.groups.sending = Some(token);
                        let why = other
                            .err()
                            .map(|error| board.why(&error))
                            .unwrap_or_else(|| "The gateway is missing earlier edits".into());
                        return vec![Notice::Problem(Problem::once(
                            "Couldn't sync chat groups",
                            why,
                        ))];
                    }
                }
                board.send_what_waits();
                vec![]
            }))));
        });
    }
}
