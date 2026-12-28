use super::{
    AT_ONCE, BTreeSet, Conversations, Copies, Copy, Index, Link, ListTurns, LogOf, NEWEST_TURNS,
    Packed,
};
use crate::local::{LocalStore, collections::ChatSends};
use meh_proto::{
    event::{Event, EventKind},
    id::ThreadId,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc};
use tokio::sync::{Semaphore, watch};

#[derive(Clone, Copy, Default, Deserialize, Serialize, PartialEq)]
pub struct LastSend {
    checked: u64,
    message: Option<(u64, u64)>,
}

impl LastSend {
    fn time(self, thread: ThreadId) -> u64 {
        self.message
            .map_or_else(|| thread.created_ms(), |(_, ms)| ms)
    }

    fn include(&mut self, events: &[Event]) -> bool {
        let Some(first) = events.first() else {
            return false;
        };
        let sent = events.iter().rev().find(|event| {
            matches!(
                event.kind,
                EventKind::UserMessage {
                    device: Some(_),
                    from: None,
                    ..
                }
            )
        });
        if let Some(event) = sent {
            self.message = self.message.max(Some((event.seq, event.at_ms)));
        } else if first.seq > self.checked.saturating_add(1) {
            return false;
        }
        self.checked = self.checked.max(events.last().unwrap().last_seq());
        true
    }
}

#[derive(Default)]
struct Chat {
    last: LastSend,
    loaded: bool,
    running: Option<tokio::task::AbortHandle>,
    wanted: u64,
}

pub(super) struct Sends {
    chats: HashMap<ThreadId, Chat>,
    round: u64,
    changed: watch::Sender<()>,
    slots: Arc<Semaphore>,
    reads: Arc<Semaphore>,
}

impl Default for Sends {
    fn default() -> Self {
        Self {
            chats: HashMap::new(),
            round: 0,
            changed: watch::channel(()).0,
            slots: Arc::new(Semaphore::new(AT_ONCE)),
            reads: Arc::new(Semaphore::new(AT_ONCE)),
        }
    }
}

impl Sends {
    pub(super) fn clear(&mut self) {
        self.reconnect();
        self.chats.clear();
    }

    pub(super) fn reconnect(&mut self) {
        self.round += 1;
        for chat in self.chats.values_mut() {
            if let Some(job) = chat.running.take() {
                job.abort();
            }
            chat.wanted = 0;
        }
    }

    fn merge(
        &mut self,
        thread: ThreadId,
        local: &LocalStore,
        last: LastSend,
        restored: Option<LastSend>,
    ) {
        let Some(chat) = self.chats.get_mut(&thread) else {
            return;
        };
        let old = chat.last;
        chat.last.message = old.message.max(last.message);
        chat.last.checked = old.checked.max(last.checked);
        chat.loaded |= restored.is_some();
        if chat.loaded && restored.unwrap_or(old) != chat.last {
            local
                .items::<ChatSends>()
                .put(&(thread, String::new()), Packed(chat.last));
        }
        if old.time(thread) != chat.last.time(thread) {
            self.changed.send_replace(());
        }
    }
}

impl Copies {
    pub fn sent_ms(&self, thread: ThreadId) -> u64 {
        self.lock()
            .sends
            .chats
            .get(&thread)
            .map_or_else(|| thread.created_ms(), |chat| chat.last.time(thread))
    }

    pub fn send_changes(&self) -> watch::Receiver<()> {
        self.lock().sends.changed.subscribe()
    }

    pub(super) fn record(&self, thread: ThreadId, log: &LogOf<Conversations>, events: &[Event]) {
        let mut kept = self.lock();
        if !log.belongs_to(&kept.local) {
            return;
        }
        if let Some(chat) = kept.sends.chats.get(&thread) {
            let mut last = chat.last;
            if last.include(events) {
                let local = kept.local.clone();
                kept.sends.merge(thread, &local, last, None);
            }
        }
    }

    pub fn refresh_sends(
        &self,
        link: &Link,
        index: &Index,
        unsent: &BTreeSet<ThreadId>,
        online: bool,
    ) {
        let mut kept = self.lock();
        if !online {
            kept.sends.reconnect();
        }
        let round = kept.sends.round;
        kept.sends
            .chats
            .retain(|id, _| index.threads.contains_key(id));
        for (&thread, listed) in &index.threads {
            if !index.state.is_for_chats(listed.project)
                || (listed.summary.archived.is_some() && !unsent.contains(&thread))
            {
                continue;
            }
            let reads = kept.sends.reads.clone();
            let chat = kept.sends.chats.entry(thread).or_default();
            if online && index.device(listed.worker).is_online() {
                chat.wanted = listed.summary.seq;
            }
            if chat.running.is_some() || (chat.loaded && chat.last.checked >= chat.wanted) {
                continue;
            }

            let (copies, asks) = (self.clone(), link.clone());
            chat.running = Some(link.starts(async move {
                let _read = reads.acquire().await;
                let Some((local, slots)) = copies.load_send(thread, round).await else {
                    return;
                };
                drop(_read);
                let _slot = slots.acquire().await;
                copies.check_send(&asks, thread, round, local).await;
            }));
        }
    }

    async fn load_send(
        &self,
        thread: ThreadId,
        round: u64,
    ) -> Option<(LocalStore, Arc<Semaphore>)> {
        let (local, load) = {
            let kept = self.lock();
            if kept.sends.round != round {
                return None;
            }
            let chat = kept.sends.chats.get(&thread)?;
            (kept.local.clone(), !chat.loaded)
        };
        if load {
            let store = local.clone();
            let (saved, last) = tokio::task::spawn_blocking(move || cached(&store, thread))
                .await
                .unwrap_or_default();
            let mut kept = self.lock();
            if kept.sends.round != round {
                return None;
            }
            kept.sends.merge(thread, &local, last, Some(saved));
        }
        let mut kept = self.lock();
        if kept.sends.round != round {
            return None;
        }
        let chat = kept.sends.chats.get_mut(&thread)?;
        if chat.last.checked >= chat.wanted {
            chat.running = None;
            return None;
        }
        Some((local, kept.sends.slots.clone()))
    }

    async fn check_send(&self, link: &Link, thread: ThreadId, round: u64, local: LocalStore) {
        let mut failed = false;
        loop {
            let mut last = {
                let mut kept = self.lock();
                if kept.sends.round != round {
                    return;
                }
                let Some(chat) = kept.sends.chats.get_mut(&thread) else {
                    return;
                };
                if failed || chat.last.checked >= chat.wanted {
                    chat.running = None;
                    return;
                }
                chat.last
            };
            let checked = last.checked;
            let mut before = None;
            let mut newest = 0;
            loop {
                let request = ListTurns {
                    thread,
                    before,
                    limit: Some(NEWEST_TURNS),
                };
                let Ok(page) = link.ask(request).while_its_wanted().await else {
                    failed = true;
                    break;
                };
                if self.lock().sends.round != round {
                    return;
                }
                let next = page.before;
                let copy = Copy::from(page);
                newest = newest.max(copy.seq());
                if last.include(&copy.events) {
                    last.checked = newest.max(checked);
                    break;
                }
                if next.is_none() || before.is_some_and(|old| next >= Some(old)) {
                    failed = true;
                    break;
                }
                before = next;
            }
            failed |= last.checked <= checked;
            let mut kept = self.lock();
            if kept.sends.round != round {
                return;
            }
            kept.sends.merge(thread, &local, last, None);
        }
    }
}

fn cached(local: &LocalStore, thread: ThreadId) -> (LastSend, LastSend) {
    let Packed(saved) = local
        .items::<ChatSends>()
        .get(&(thread, String::new()))
        .unwrap_or(Packed(LastSend::default()));
    let mut last = saved;
    if let Some(copy) = local
        .log::<Conversations>()
        .read_after(thread, last.checked)
    {
        last.include(&Copy::from(copy).events);
    }
    (saved, last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_completed_scan_without_a_send_survives_restart() {
        let folder = meh_testing::Folder::new();
        let local = LocalStore::open(&folder);
        let thread = ThreadId::made_at(1);
        let mut sends = Sends::default();
        sends.chats.entry(thread).or_default();
        let progress = LastSend {
            checked: 60,
            message: None,
        };
        sends.merge(thread, &local, progress, Some(LastSend::default()));
        local.waits();
        let (saved, _) = cached(&LocalStore::open(&folder), thread);
        assert_eq!(saved.checked, 60);
        assert_eq!(saved.time(thread), thread.created_ms());
    }
}
