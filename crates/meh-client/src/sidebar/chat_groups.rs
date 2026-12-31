use super::{Hidden, Index, Row, Showing, ThreadId, family_rows};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatGroups {
    groups: BTreeMap<ThreadId, ChatGroup>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ChatGroup {
    children: Vec<ThreadId>,
    folded: bool,
}

pub fn ordinary_chat(index: &Index, id: ThreadId) -> bool {
    index.threads.get(&id).is_some_and(|listed| {
        index.state.is_for_chats(listed.project)
            && listed.summary.parent.is_none()
            && listed.summary.archived.is_none()
            && !listed.summary.pinned
    })
}

impl ChatGroups {
    pub fn load(file: &std::path::Path) -> std::io::Result<Self> {
        let groups: ChatGroups = match std::fs::read(file) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => ChatGroups::default(),
            Err(error) => return Err(error),
        };
        if !groups.valid() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Invalid chat groups",
            ));
        }
        Ok(groups)
    }

    pub fn save(&self, file: &std::path::Path, before: &Self) -> io::Result<()> {
        if !self.valid() {
            return Err(io::Error::other("Invalid chat groups"));
        }
        if &Self::load(file)? != before {
            return Err(io::Error::other(
                "Chat groups changed in another app. Restart the app.",
            ));
        }
        meh_link::keys::replace_private(file, &serde_json::to_vec(self)?)
    }

    pub(crate) fn into_parts(self) -> (BTreeMap<ThreadId, Vec<ThreadId>>, BTreeSet<ThreadId>) {
        let folded = self
            .groups
            .iter()
            .filter_map(|(&id, group)| group.folded.then_some(id))
            .collect();
        (
            self.groups
                .into_iter()
                .map(|(id, group)| (id, group.children))
                .collect(),
            folded,
        )
    }

    pub(crate) fn from_parts(
        groups: BTreeMap<ThreadId, Vec<ThreadId>>,
        folded: &BTreeSet<ThreadId>,
    ) -> Self {
        Self {
            groups: groups
                .into_iter()
                .map(|(id, children)| {
                    (
                        id,
                        ChatGroup {
                            children,
                            folded: folded.contains(&id),
                        },
                    )
                })
                .collect(),
        }
    }

    pub fn is_main(&self, id: ThreadId) -> bool {
        self.groups.contains_key(&id)
    }

    pub fn valid(&self) -> bool {
        let mut used: BTreeSet<_> = self.groups.keys().copied().collect();
        self.groups.values().all(|group| {
            !group.children.is_empty() && group.children.iter().all(|id| used.insert(*id))
        })
    }

    pub fn contains(&self, id: ThreadId) -> bool {
        self.groups.contains_key(&id) || self.groups.values().any(|g| g.children.contains(&id))
    }

    pub fn ungroup(&mut self, id: ThreadId) {
        self.groups.remove(&id);
        self.detach(&[id].into());
    }

    fn detach(&mut self, ids: &BTreeSet<ThreadId>) {
        self.groups.retain(|_, group| {
            group.children.retain(|id| !ids.contains(id));
            !group.children.is_empty()
        });
    }

    pub fn toggle(&mut self, id: ThreadId) {
        if let Some(group) = self.groups.get_mut(&id) {
            group.folded = !group.folded;
        }
    }

    pub fn can_group(&self, target: ThreadId, chats: &[ThreadId]) -> bool {
        !chats.is_empty()
            && chats.iter().collect::<BTreeSet<_>>().len() == chats.len()
            && !chats.contains(&target)
            && !chats.iter().any(|id| self.groups.contains_key(id))
            && !self
                .groups
                .values()
                .any(|group| group.children.contains(&target))
    }

    pub fn group(&mut self, target: ThreadId, chats: &[ThreadId]) {
        if !self.can_group(target, chats) {
            return;
        }
        let additions: Vec<_> = chats
            .iter()
            .copied()
            .filter(|id| {
                !self
                    .groups
                    .get(&target)
                    .is_some_and(|g| g.children.contains(id))
            })
            .collect();
        self.detach(&additions.iter().copied().collect());
        let group = self.groups.entry(target).or_default();
        group.children.extend(additions);
        group.folded = false;
    }

    pub(super) fn rows(
        &self,
        index: &Index,
        showing: &Showing,
        threads: Vec<ThreadId>,
        families: &BTreeMap<ThreadId, Vec<ThreadId>>,
    ) -> Vec<Row> {
        let eligible = |id: &ThreadId| families.contains_key(id) && ordinary_chat(index, *id);
        let mut roots = BTreeMap::new();
        for (&root, group) in &self.groups {
            if eligible(&root) {
                for child in group.children.iter().filter(|id| eligible(id)) {
                    roots.insert(*child, root);
                    roots.insert(root, root);
                }
            }
        }
        let family = |id| family_rows(index, showing, id, &families[&id]);
        let mut rows = vec![];
        let mut emitted = BTreeSet::new();
        for id in threads {
            let Some(&root) = roots.get(&id) else {
                rows.extend(family(id));
                continue;
            };
            if !emitted.insert(root) {
                continue;
            }
            let group = &self.groups[&root];
            let first = rows.len();
            rows.extend(family(root));
            rows[first].group_folded = Some(group.folded);
            let mut hidden = vec![];
            for &child in &group.children {
                if roots.get(&child) != Some(&root) {
                    continue;
                }
                let mut block = family(child);
                if group.folded && !block.iter().any(|row| Some(row.thread) == showing.open) {
                    hidden.extend(block);
                } else {
                    for row in &mut block {
                        row.in_chat_group = true;
                    }
                    rows.extend(block);
                }
            }
            rows[first].include_hidden(&hidden);
        }
        rows
    }
}

impl Row {
    pub fn display_depth(&self) -> usize {
        self.depth + usize::from(self.in_chat_group)
    }

    pub(super) fn include_hidden(&mut self, rows: &[Row]) {
        if let Some(hidden) = Hidden::most_urgent(rows).filter(|it| it.state < self.state) {
            (self.state, self.is_working, self.says) =
                (hidden.state, hidden.is_working, hidden.says);
        }
    }
}
