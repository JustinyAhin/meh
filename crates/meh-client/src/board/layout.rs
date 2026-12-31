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
    #[serde(default)]
    legacy: Legacy,
}

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
struct Legacy {
    folded: Option<BTreeSet<Target>>,
    groups: Option<BTreeSet<Target>>,
    order: Vec<ProjectId>,
    changed: BTreeSet<ProjectId>,
    reorder: bool,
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
            legacy: Legacy::default(),
        }
    }
}

fn resolve_projects(index: &Index, ids: &mut BTreeSet<ProjectId>) -> BTreeSet<Target> {
    let mut targets = BTreeSet::new();
    ids.retain(|id| {
        let Some(project) = index.state.projects.get(id) else {
            return true;
        };
        targets.insert(if project.is_for_chats {
            Target::Chats
        } else {
            Target::Project(*id)
        });
        false
    });
    targets
}

impl Saved {
    fn migrate(&mut self, showing: Option<(&Showing, bool)>, groups: Option<BTreeSet<Target>>) {
        let mut folded = Vec::new();
        let mut order = Vec::new();
        let sidebar = showing.map(|(showing, chats)| {
            if self.legacy.folded.is_some() {
                self.legacy.reorder |= self.legacy.order != showing.project_order;
            } else {
                order.clone_from(&showing.project_order);
                self.unresolved.clone_from(&showing.folded);
            }
            self.legacy.order.clone_from(&showing.project_order);
            showing
                .folded_threads
                .iter()
                .copied()
                .map(Target::Thread)
                .chain(showing.folded.iter().copied().map(Target::Project))
                .chain(chats.then_some(Target::Chats))
                .collect()
        });
        for (previous, current) in [
            (&mut self.legacy.folded, sidebar),
            (&mut self.legacy.groups, groups),
        ] {
            let Some(current) = current else { continue };
            if let Some(before) = previous.as_ref() {
                for &target in before.symmetric_difference(&current) {
                    if let Target::Project(id) = target {
                        self.unresolved.remove(&id);
                        self.legacy.changed.insert(id);
                    } else {
                        let folded = current.contains(&target);
                        self.pending.push_back(Edit::Fold { target, folded }.into());
                    }
                }
            } else {
                folded.extend(
                    current
                        .iter()
                        .copied()
                        .filter(|t| !matches!(t, Target::Project(_))),
                );
            }
            *previous = Some(current);
        }
        if !folded.is_empty() || !order.is_empty() {
            self.pending
                .push_back(Edit::Import { folded, order }.into());
        }
    }

    fn resolve_legacy(&mut self, index: &Index, complete: bool) {
        if self.legacy.reorder
            && (complete
                || self
                    .legacy
                    .order
                    .iter()
                    .all(|id| index.state.projects.contains_key(id)))
        {
            let mut seen = BTreeSet::new();
            let mut order = self.legacy.order.iter().copied().filter(|id| {
                index
                    .state
                    .projects
                    .get(id)
                    .is_some_and(|p| !p.is_for_chats)
                    && seen.insert(*id)
            });
            if let Some(mut target) = order.next() {
                for source in order {
                    self.pending.push_back(
                        Edit::Move {
                            source,
                            target,
                            after: true,
                        }
                        .into(),
                    );
                    target = source;
                }
            }
            self.legacy.reorder = false;
        }
        let folded = resolve_projects(index, &mut self.unresolved);
        if !folded.is_empty() {
            let edit = Edit::Import {
                folded: folded.into_iter().collect(),
                order: vec![],
            };
            self.pending.push_back(edit.into());
        }
        if let Some(current) = &self.legacy.folded {
            for target in resolve_projects(index, &mut self.legacy.changed) {
                let folded = current.contains(&target)
                    || (target == Target::Chats
                        && index
                            .state
                            .chats()
                            .any(|id| current.contains(&Target::Project(id))));
                self.pending.push_back(Edit::Fold { target, folded }.into());
            }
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
        self.load_layout_from(home, Some((legacy, chats_folded)))
    }

    pub fn load_layout_from(
        &mut self,
        home: &Path,
        legacy: Option<(&Showing, bool)>,
    ) -> io::Result<()> {
        let device = self
            .link
            .as_ref()
            .ok_or_else(|| io::Error::other("No pairing"))?
            .paired()
            .device;
        self.layout = Layouts::blocked();
        let mut layout = Layouts::open(&home.join("layout-v1"), device, || Ok(Saved::default()))?;
        let mut next = layout.saved.clone();
        let groups = (!self.groups.blocked).then(|| {
            self.groups
                .legacy_folds()
                .iter()
                .copied()
                .map(Target::Group)
                .collect()
        });
        next.migrate(legacy, groups);
        if next != layout.saved {
            layout.keep(next)?;
        }
        self.layout = layout;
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
        next.resolve_legacy(&self.index, self.has_the_list);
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
