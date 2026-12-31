#[cfg(test)]
mod tests;

use super::endpoint::endpoint;
use meh_proto::id::{DeviceId, EditId, ProjectId, ThreadId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    pub revision: u64,
    pub order: Vec<ProjectId>,
    folded: BTreeSet<Target>,
    unfolded: BTreeSet<Target>,
    accepted: BTreeMap<DeviceId, u64>,
    #[serde(default)]
    receipts: BTreeMap<DeviceId, Option<EditId>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Project(ProjectId),
    Chats,
    Thread(ThreadId),
    Group(ThreadId),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditLayout {
    pub replica: DeviceId,
    pub sequence: u64,
    #[serde(default)]
    pub operation: Option<EditId>,
    pub edit: Edit,
}

endpoint!(EditLayout: PUT "/v2/layout" (), Operate => Layout {
    const MOST: usize = 1024 * 1024;
});

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edit {
    Import {
        folded: Vec<Target>,
        order: Vec<ProjectId>,
    },
    Fold {
        target: Target,
        folded: bool,
    },
    Move {
        source: ProjectId,
        target: ProjectId,
        after: bool,
    },
}

impl Layout {
    pub fn ack(&self, replica: DeviceId) -> u64 {
        self.accepted.get(&replica).copied().unwrap_or_default()
    }

    pub fn matches_receipt(&self, replica: DeviceId, operation: Option<EditId>) -> bool {
        self.receipts
            .get(&replica)
            .is_none_or(|id| *id == operation)
    }

    pub fn folded(&self, target: Target) -> bool {
        self.folded.contains(&target)
    }

    pub fn apply(&mut self, asked: &EditLayout, projects: impl Iterator<Item = ProjectId>) -> bool {
        if self.ack(asked.replica).checked_add(1) != Some(asked.sequence) {
            return false;
        }
        self.accepted.insert(asked.replica, asked.sequence);
        self.receipts.insert(asked.replica, asked.operation);
        self.revision += 1;
        match &asked.edit {
            Edit::Import { folded, order } => {
                self.folded
                    .extend(folded.iter().filter(|t| !self.unfolded.contains(t)));
                if self.order.is_empty() && !order.is_empty() {
                    let mut remaining: BTreeSet<_> = projects.collect();
                    self.order
                        .extend(order.iter().filter(|id| remaining.remove(id)));
                }
            }
            Edit::Fold { target, folded } => {
                let (set, clear) = if *folded {
                    (&mut self.folded, &mut self.unfolded)
                } else {
                    (&mut self.unfolded, &mut self.folded)
                };
                clear.remove(target);
                set.insert(*target);
            }
            Edit::Move {
                source,
                target,
                after,
            } => {
                let projects: Vec<_> = projects.collect();
                let mut remaining: BTreeSet<_> = projects.iter().copied().collect();
                if source != target && remaining.remove(source) && remaining.contains(target) {
                    let mut order: Vec<_> = self
                        .order
                        .iter()
                        .copied()
                        .chain(projects)
                        .filter(|id| remaining.remove(id))
                        .collect();
                    let anchor = order.iter().position(|id| id == target).unwrap();
                    order.insert(anchor + usize::from(*after), *source);
                    self.order = order;
                }
            }
        }
        true
    }
}
