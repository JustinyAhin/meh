use super::endpoint::endpoint;
use meh_proto::id::{DeviceId, ThreadId};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

type Attachment = (DeviceId, u64);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Membership {
    pub revision: u64,
    pub groups: BTreeMap<ThreadId, Vec<ThreadId>>,
    attachments: BTreeMap<ThreadId, Attachment>,
    removed: BTreeSet<ThreadId>,
    accepted: BTreeMap<DeviceId, u64>,
    #[serde(default)]
    pub conflicts: BTreeSet<DeviceId>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EditGroups {
    pub replica: DeviceId,
    pub sequence: u64,
    pub edit: Edit,
}

endpoint!(EditGroups: PUT "/v2/chat-groups" (), Operate => Membership {
    const MOST: usize = 1024 * 1024;
});

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edit {
    Import {
        main: ThreadId,
        children: Vec<ThreadId>,
    },
    Group {
        main: ThreadId,
        children: Vec<ThreadId>,
    },
    Order {
        main: ThreadId,
        children: Vec<ThreadId>,
    },
    Remove {
        main: ThreadId,
        children: BTreeMap<ThreadId, Attachment>,
    },
}

impl Membership {
    pub fn ack(&self, replica: DeviceId) -> u64 {
        self.accepted.get(&replica).copied().unwrap_or_default()
    }

    pub fn removal(&self, id: ThreadId) -> Option<Edit> {
        let (&main, members) = self
            .groups
            .iter()
            .find(|(root, members)| **root == id || members.contains(&id))?;
        let children = members
            .iter()
            .filter(|&&child| main == id || child == id)
            .map(|&child| (child, self.attachments[&child]))
            .collect();
        Some(Edit::Remove { main, children })
    }

    pub fn apply(&mut self, asked: &EditGroups, is_chat: impl Fn(ThreadId) -> bool) -> bool {
        if self.ack(asked.replica).checked_add(1) != Some(asked.sequence) {
            return false;
        }
        self.accepted.insert(asked.replica, asked.sequence);
        self.revision += 1;
        self.conflicts.remove(&asked.replica);
        match &asked.edit {
            Edit::Order { main, children } => {
                if let Some(members) = self.groups.get_mut(main) {
                    let mut remaining: BTreeSet<_> = members.iter().copied().collect();
                    let mut ordered = children
                        .iter()
                        .copied()
                        .filter(|id| remaining.remove(id))
                        .collect::<Vec<_>>()
                        .into_iter();
                    for member in members {
                        if !remaining.contains(member)
                            && let Some(next) = ordered.next()
                        {
                            *member = next;
                        }
                    }
                }
            }
            Edit::Remove { main, children } => {
                if let Some(members) = self.groups.get_mut(main) {
                    members.retain(|child| {
                        if children
                            .get(child)
                            .is_some_and(|tag| Some(tag) == self.attachments.get(child))
                        {
                            self.removed.insert(*child);
                            self.attachments.remove(child);
                            return false;
                        }
                        true
                    });
                    if members.is_empty() {
                        self.groups.remove(main);
                        self.removed.insert(*main);
                    }
                }
            }
            Edit::Import { main, children } | Edit::Group { main, children } => {
                let importing = matches!(asked.edit, Edit::Import { .. });
                if !is_chat(*main)
                    || self.attachments.contains_key(main)
                    || (importing && self.removed.contains(main) && !self.groups.contains_key(main))
                {
                    if !importing {
                        self.conflicts.insert(asked.replica);
                    }
                    return true;
                }
                let mut additions = Vec::new();
                let mut moving = BTreeSet::new();
                for &child in children {
                    if child == *main
                        || !is_chat(child)
                        || self.groups.contains_key(&child)
                        || (importing
                            && (self.removed.contains(&child)
                                || self.attachments.contains_key(&child)))
                    {
                        if !importing {
                            self.conflicts.insert(asked.replica);
                        }
                        continue;
                    }
                    if !moving.insert(child) {
                        continue;
                    }
                    if !self
                        .groups
                        .get(main)
                        .is_some_and(|members| members.contains(&child))
                    {
                        additions.push(child);
                    }
                }
                if additions.is_empty() {
                    return true;
                }
                self.groups.retain(|root, members| {
                    if root != main {
                        members.retain(|child| !moving.contains(child));
                        if members.is_empty() {
                            self.removed.insert(*root);
                            return false;
                        }
                    }
                    true
                });
                for &child in &additions {
                    self.attachments
                        .insert(child, (asked.replica, asked.sequence));
                }
                let members = self.groups.entry(*main).or_default();
                if importing && !members.is_empty() {
                    let mut insert = members.len();
                    for child in children.iter().rev() {
                        if let Some(position) = members.iter().position(|id| id == child) {
                            insert = position;
                        } else if moving.contains(child) {
                            members.insert(insert, *child);
                        }
                    }
                } else {
                    members.extend(additions);
                }
            }
        }
        true
    }
}
