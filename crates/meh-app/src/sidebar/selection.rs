use meh_proto::id::ThreadId;
use std::{collections::BTreeSet, rc::Rc};

#[derive(Default)]
pub struct ChatSelection {
    pub selected: BTreeSet<ThreadId>,
    anchor: Option<ThreadId>,
    visible: Vec<ThreadId>,
    eligible: BTreeSet<ThreadId>,
    ordered: Rc<[ThreadId]>,
}

impl ChatSelection {
    pub fn update(&mut self, visible: Vec<ThreadId>) {
        self.eligible = visible.iter().copied().collect();
        self.selected.retain(|id| self.eligible.contains(id));
        self.anchor = self.anchor.filter(|id| self.eligible.contains(id));
        self.visible = visible;
        self.order();
    }

    fn order(&mut self) {
        self.ordered = self
            .visible
            .iter()
            .copied()
            .filter(|id| self.selected.contains(id))
            .collect();
    }

    pub fn clear(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }

    pub fn click(&mut self, id: ThreadId, command: bool, shift: bool) -> bool {
        let Some(end) = self.visible.iter().position(|item| *item == id) else {
            self.clear();
            return false;
        };
        if !command {
            self.selected.clear();
        }
        if shift {
            let start = self
                .anchor
                .and_then(|anchor| self.visible.iter().position(|item| *item == anchor))
                .unwrap_or(end);
            self.selected
                .extend(&self.visible[start.min(end)..=start.max(end)]);
            self.anchor.get_or_insert(id);
        } else {
            self.anchor = Some(id);
            if command && !self.selected.remove(&id) {
                self.selected.insert(id);
            }
        }
        self.order();
        command || shift
    }

    pub fn dragged(&self, id: ThreadId) -> Rc<[ThreadId]> {
        if self.selected.contains(&id) {
            self.ordered.clone()
        } else if self.eligible.contains(&id) {
            Rc::from([id])
        } else {
            Rc::default()
        }
    }

    pub fn can_drop(&self, target: ThreadId, chats: &[ThreadId]) -> bool {
        self.eligible.contains(&target) && chats.iter().all(|id| self.eligible.contains(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_follows_visible_order_and_drops_hidden_members() {
        let [a, b, c, d] = [1, 2, 3, 4].map(ThreadId::made_at);
        let mut selection = ChatSelection::default();
        selection.update(vec![d, b, a, c]);
        assert!(!selection.click(a, false, false));
        assert!(selection.click(d, false, true));
        assert_eq!(&*selection.dragged(a), &[d, b, a]);
        assert!(selection.click(b, true, false));
        let dragged = selection.dragged(d);
        assert_eq!(&*dragged, &[d, a]);
        selection.update(vec![c, b, d]);
        assert!(!selection.can_drop(c, &dragged));
        assert_eq!(&*selection.dragged(d), &[d]);
        assert!(selection.dragged(a).is_empty());
    }
}
