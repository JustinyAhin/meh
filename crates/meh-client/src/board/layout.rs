#[cfg(test)]
mod tests;

use super::{
    Board, Notice, Problem,
    replica::{Dataset, Replica},
};
use crate::{now_ms, sidebar::Showing};
use meh_link::api::{
    Index,
    layout::{Edit, EditLayout, Layout, Target},
};
use meh_proto::id::{DeviceId, EditId, ProjectId};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::{BTreeSet, VecDeque},
    fs, io,
    path::Path,
};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Saved {
    replica: DeviceId,
    remote: Layout,
    pending: VecDeque<Pending>,
    unresolved: BTreeSet<ProjectId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Pending {
    #[serde(default)]
    operation: Option<EditId>,
    #[serde(flatten)]
    edit: Edit,
}

impl From<Edit> for Pending {
    fn from(edit: Edit) -> Self {
        Self {
            operation: Some(EditId::made_at(now_ms())),
            edit,
        }
    }
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            replica: DeviceId::made_at(now_ms()),
            remote: Layout::default(),
            pending: VecDeque::new(),
            unresolved: BTreeSet::new(),
        }
    }
}

impl Saved {
    fn import(&mut self, index: &Index, mut folded: Vec<Target>, order: Vec<ProjectId>) {
        self.unresolved.retain(|id| {
            let Some(project) = index.state.projects.get(id) else {
                return true;
            };
            folded.push(if project.is_for_chats {
                Target::Chats
            } else {
                Target::Project(*id)
            });
            false
        });
        if !folded.is_empty() || !order.is_empty() {
            folded.sort_unstable();
            folded.dedup();
            self.pending
                .push_back(Edit::Import { folded, order }.into());
        }
    }

    fn next(&self, remote: &Layout, pending: &Pending) -> EditLayout {
        EditLayout {
            replica: self.replica,
            sequence: remote.ack(self.replica) + 1,
            operation: pending.operation,
            edit: pending.edit.clone(),
        }
    }

    fn receive(&mut self, remote: &Layout, first_snapshot: bool) {
        let previous = self.remote.ack(self.replica);
        let acknowledged = remote.ack(self.replica);
        if remote.revision < self.remote.revision || acknowledged < previous {
            if !first_snapshot {
                return;
            }
            self.replica = DeviceId::made_at(now_ms());
        } else if acknowledged > previous {
            if acknowledged == previous + 1
                && self
                    .pending
                    .front()
                    .is_some_and(|pending| remote.matches_receipt(self.replica, pending.operation))
            {
                self.pending.pop_front();
            } else {
                self.replica = DeviceId::made_at(now_ms());
            }
        }
        self.remote = remote.clone();
    }
}

pub(super) type Layouts = Replica<Saved>;

impl Dataset for Saved {
    type Request = EditLayout;
    const SYNC_ERROR: &'static str = "Couldn't sync sidebar layout";
    const NAME: &'static str = "sidebar layout";
    fn replica(board: &mut Board) -> &mut Layouts {
        &mut board.layout
    }
    fn ack(remote: &Layout, device: DeviceId) -> u64 {
        remote.ack(device)
    }
    fn receive(board: &mut Board, remote: &Layout) {
        board.refresh_layout(Some(remote), false)
    }
}

impl Board {
    pub fn load_layout(
        &mut self,
        home: &Path,
        legacy: &Showing,
        chats_folded: bool,
    ) -> io::Result<()> {
        let device = self
            .link
            .as_ref()
            .ok_or_else(|| io::Error::other("No pairing"))?
            .paired()
            .device;
        self.layout = Layouts::blocked();
        self.layout = Layouts::open(&home.join("layout-v1"), device, || {
            let mut saved = Saved {
                unresolved: legacy.folded.clone(),
                ..Saved::default()
            };
            let folded = legacy
                .folded_threads
                .iter()
                .copied()
                .map(Target::Thread)
                .chain(
                    self.groups
                        .legacy_folds()
                        .iter()
                        .copied()
                        .map(Target::Group),
                )
                .chain(chats_folded.then_some(Target::Chats))
                .collect();
            saved.import(&self.index, folded, legacy.project_order.clone());
            Ok(saved)
        })?;
        self.refresh_layout(None, false);
        self.show_groups();
        self.send_layout();
        Ok(())
    }

    pub fn forget_layout(home: &Path) -> io::Result<()> {
        match fs::remove_dir_all(home.join("layout-v1")) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }

    pub(super) fn projected_layout(&self) -> Cow<'_, Layout> {
        let saved = &self.layout.saved;
        let mut layout = Cow::Borrowed(&saved.remote);
        for edit in &saved.pending {
            let request = saved.next(&layout, edit);
            layout.to_mut().apply(
                &request,
                self.index.state.real_projects().map(|(&id, _)| id),
            );
        }
        layout
    }

    pub fn is_folded(&self, target: Target) -> bool {
        self.projected_layout().folded(target)
    }

    pub fn apply_layout(&self, showing: &mut Showing) {
        let layout = self.projected_layout();
        showing.folded = self
            .index
            .state
            .real_projects()
            .filter_map(|(&id, _)| layout.folded(Target::Project(id)).then_some(id))
            .collect();
        if layout.folded(Target::Chats) {
            showing.folded.extend(self.index.state.chats());
        }
        showing.folded_threads = self
            .index
            .threads
            .keys()
            .copied()
            .filter(|&id| layout.folded(Target::Thread(id)))
            .collect();
        showing.project_order.clone_from(&layout.order);
    }

    pub fn set_fold(&mut self, target: Target, folded: bool) -> io::Result<()> {
        self.edit_layout(Edit::Fold { target, folded })
    }

    pub fn move_project(
        &mut self,
        source: ProjectId,
        target: ProjectId,
        after: bool,
    ) -> io::Result<()> {
        self.edit_layout(Edit::Move {
            source,
            target,
            after,
        })
    }

    fn edit_layout(&mut self, edit: Edit) -> io::Result<()> {
        let mut next = self.layout.saved.clone();
        next.pending.push_back(edit.into());
        self.layout.keep(next)?;
        self.show_groups();
        self.send_layout();
        Ok(())
    }

    pub(super) fn refresh_layout(&mut self, response: Option<&Layout>, first_snapshot: bool) {
        if self.layout.blocked {
            return;
        }
        let mut next = self.layout.saved.clone();
        if let Some(remote) =
            response.or(self.index.layout.as_ref().filter(|_| self.is_up_to_date()))
        {
            next.receive(remote, first_snapshot);
            if next.replica != self.layout.saved.replica {
                self.layout.reconnect();
            }
        }
        for pending in &mut next.pending {
            pending
                .operation
                .get_or_insert_with(|| EditId::made_at(now_ms()));
        }
        next.import(&self.index, vec![], vec![]);
        if next == self.layout.saved {
            return;
        }
        if let Err(error) = self.layout.keep(next) {
            self.notice(Notice::Problem(Problem::once(
                "Couldn't save sidebar layout",
                error.to_string(),
            )));
            self.layout.blocked = true;
            return;
        }
        self.show_groups();
    }

    pub(super) fn send_layout(&mut self) {
        if self.index.layout.is_none() {
            return;
        }
        let saved = &self.layout.saved;
        if let Some(edit) = saved.pending.front() {
            let asked = saved.next(&saved.remote, edit);
            let token = (asked.replica, asked.sequence);
            Layouts::send(self, asked, token);
        }
    }
}
