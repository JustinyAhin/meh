mod asked_for;
mod listed;

use super::coordinator_display;
use crate::now_ms;
use asked_for::AskedFor;
use listed::ForApps;
use meh_link::api::{Index, Listed, News, States, Threads};
use meh_proto::id::{DeviceId, ThreadId};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Deref,
};
use tokio::sync::{broadcast, watch};

const NEWS_HELD: usize = 1024;

pub type Heard = (Option<DeviceId>, News);

enum PendingNews {
    Say(News),
    Thread(ThreadId),
    NotOnTheList(ThreadId),
    ThreadRemovedNotListed(ThreadId),
}

pub struct Board {
    index: Index,
    news: broadcast::Sender<Heard>,
    who_may: watch::Sender<()>,
    for_apps: ForApps,
    asked_for: BTreeMap<DeviceId, AskedFor>,
}

impl Board {
    pub fn new(index: Index) -> Self {
        let (news, _) = broadcast::channel(NEWS_HELD);
        let states = Some(States::said_by_the_gateway(&index, now_ms()));
        let mut index = Index {
            states,
            holds_messages: true,
            supports_coordinator_setting: true,
            ..index
        };
        coordinator_display::recompute(&mut index);
        Self {
            for_apps: ForApps::of(&index, now_ms()),
            index,
            news,
            who_may: watch::channel(()).0,
            asked_for: BTreeMap::new(),
        }
    }

    pub fn show(&mut self, news: News) {
        self.show_all(vec![news]);
    }

    pub fn show_all(&mut self, news: Vec<News>) {
        let recomputes_display = news.iter().any(|news| {
            matches!(
                news,
                News::Thread { .. }
                    | News::ThreadGone { .. }
                    | News::Starting { .. }
                    | News::All { .. }
            )
        });
        if recomputes_display {
            let mut pending = Vec::new();
            for news in &news {
                self.apply_pending(news.clone(), &mut pending);
            }
            let display_changed = coordinator_display::recompute(&mut self.index);
            let mut sent_threads = BTreeSet::new();
            let mut sent_not_listed = BTreeSet::new();
            for item in pending {
                match item {
                    PendingNews::Say(news) => self.say(news),
                    PendingNews::Thread(thread) => {
                        let Some(listed) = self.index.threads.get(&thread).cloned() else {
                            continue;
                        };
                        let listed = Box::new(listed);
                        if self.for_apps.has(thread) {
                            sent_threads.insert(thread);
                            self.say(News::Thread { thread, listed });
                        } else {
                            sent_not_listed.insert(thread);
                            self.tell_who_asked(thread, Some(listed));
                        }
                    }
                    PendingNews::NotOnTheList(thread) => {
                        let Some(listed) = self.index.threads.get(&thread).cloned() else {
                            continue;
                        };
                        if !self.for_apps.has(thread) {
                            sent_not_listed.insert(thread);
                            self.tell_who_asked(thread, Some(Box::new(listed)));
                        }
                    }
                    PendingNews::ThreadRemovedNotListed(thread) => {
                        self.tell_who_asked(thread, None);
                    }
                }
            }
            for thread in display_changed {
                let Some(listed) = self.index.threads.get(&thread).cloned() else {
                    continue;
                };
                let listed = Box::new(listed);
                if self.for_apps.has(thread) {
                    if sent_threads.insert(thread) {
                        self.say(News::Thread { thread, listed });
                    }
                } else if sent_not_listed.insert(thread) {
                    self.tell_who_asked(thread, Some(listed));
                }
            }
        } else {
            for news in &news {
                self.tell_all(news.clone());
            }
        }
        let states = self.index.states_after(&news, now_ms());
        states.into_iter().for_each(|state| self.tell_all(state));
    }

    pub fn show_whats_due(&mut self, now_ms: u64) {
        let states = self.index.states_that_changed(now_ms);
        states.into_iter().for_each(|state| self.tell_all(state));
        let changed = self.for_apps.settle_all(&self.index, now_ms);
        self.says_whats_listed(changed);
    }

    fn apply_pending(&mut self, news: News, pending: &mut Vec<PendingNews>) {
        match news {
            News::Thread { thread, listed } => self.put_pending(thread, Some(listed), pending),
            News::ThreadGone { thread } => self.put_pending(thread, None, pending),
            News::Notified { thread, .. } => {
                self.index.apply(news.clone());
                self.settle_pending([thread], pending);
                pending.push(PendingNews::Say(news));
            }
            News::All { mut index } => {
                coordinator_display::recompute(&mut index);
                self.index.apply(News::All {
                    index: index.clone(),
                });
                pending.push(PendingNews::Say(News::All { index }));
                self.who_may_changed();
            }
            news => {
                let is_who_may = matches!(news, News::State { .. });
                self.index.apply(news.clone());
                pending.push(PendingNews::Say(news));
                if is_who_may {
                    self.who_may_changed();
                }
            }
        }
    }

    fn put_pending(
        &mut self,
        thread: ThreadId,
        listed: Option<Box<Listed>>,
        pending: &mut Vec<PendingNews>,
    ) {
        let was = self.index.threads.get(&thread);
        let place = |listed: &Listed| (listed.worker, listed.project);
        let is_elsewhere = was.map(place) != listed.as_deref().map(place);
        let around = self.for_apps.is_put(thread, was, listed.as_deref());
        let was_listed = self.for_apps.has(thread);
        self.index.apply(match listed {
            Some(listed) => News::Thread { thread, listed },
            None => News::ThreadGone { thread },
        });
        if is_elsewhere {
            self.who_may_changed();
        }
        let came = self.settle_pending(around, pending).contains(&thread);
        if came {
            return;
        }
        if self.index.threads.contains_key(&thread) {
            if self.for_apps.has(thread) {
                pending.push(PendingNews::Thread(thread));
            } else {
                pending.push(PendingNews::NotOnTheList(thread));
            }
        } else if was_listed {
            pending.push(PendingNews::Say(News::ThreadGone { thread }));
        } else {
            pending.push(PendingNews::ThreadRemovedNotListed(thread));
        }
    }

    fn settle_pending(
        &mut self,
        around: impl IntoIterator<Item = ThreadId>,
        pending: &mut Vec<PendingNews>,
    ) -> Vec<ThreadId> {
        let changed = self.for_apps.settle(&self.index, around, now_ms());
        let came = changed.came.clone();
        for thread in changed.came {
            pending.push(PendingNews::Thread(thread));
        }
        if !changed.left.is_empty() {
            pending.push(PendingNews::Say(News::LeftTheList {
                threads: changed.left,
            }));
        }
        came
    }

    fn tell_all(&mut self, news: News) {
        match news {
            News::Thread { thread, listed } => self.put(thread, Some(listed)),
            News::ThreadGone { thread } => self.put(thread, None),
            News::Notified { thread, .. } => {
                self.index.apply(news.clone());
                self.settle([thread]);
                self.say(news);
            }
            news => {
                let is_who_may = matches!(news, News::State { .. } | News::All { .. });
                self.index.apply(news.clone());
                self.say(news);
                if is_who_may {
                    self.who_may_changed();
                }
            }
        }
    }

    fn put(&mut self, thread: ThreadId, listed: Option<Box<Listed>>) {
        let was = self.index.threads.get(&thread);
        let place = |listed: &Listed| (listed.worker, listed.project);
        let is_elsewhere = was.map(place) != listed.as_deref().map(place);
        let around = self.for_apps.is_put(thread, was, listed.as_deref());
        let was_listed = self.for_apps.has(thread);
        self.index.apply(match listed.clone() {
            Some(listed) => News::Thread { thread, listed },
            None => News::ThreadGone { thread },
        });
        if is_elsewhere {
            self.who_may_changed();
        }
        let came = self.settle(around).contains(&thread);
        match listed {
            _ if came => {}
            Some(listed) if self.for_apps.has(thread) => self.say(News::Thread { thread, listed }),
            None if was_listed => self.say(News::ThreadGone { thread }),
            listed => self.tell_who_asked(thread, listed),
        }
    }

    fn settle(&mut self, around: impl IntoIterator<Item = ThreadId>) -> Vec<ThreadId> {
        let changed = self.for_apps.settle(&self.index, around, now_ms());
        let came = changed.came.clone();
        self.says_whats_listed(changed);
        came
    }

    fn says_whats_listed(&self, changed: listed::Changed) {
        for thread in changed.came {
            let listed = Box::new(self.index.threads[&thread].clone());
            self.say(News::Thread { thread, listed });
        }
        if !changed.left.is_empty() {
            let threads = changed.left;
            self.say(News::LeftTheList { threads });
        }
    }

    fn tell_who_asked(&mut self, thread: ThreadId, listed: Option<Box<Listed>>) {
        for (app, _) in self.asked_for.iter().filter(|(_, its)| its.has(thread)) {
            let listed = listed.clone();
            self.tell(*app, News::NotOnTheList { thread, listed });
        }
        if listed.is_none() {
            self.asked_for
                .values_mut()
                .for_each(|its| its.forget(thread));
        }
    }

    fn say(&self, news: News) {
        let _ = self.news.send((None, news));
    }

    pub fn tell(&self, client: DeviceId, news: News) {
        let _ = self.news.send((Some(client), news));
    }

    pub fn follow(&mut self) -> (Index, broadcast::Receiver<Heard>) {
        (self.for_apps(), self.news.subscribe())
    }

    pub fn who_may_changed(&self) {
        self.who_may.send_replace(());
    }

    pub fn hears_who_may(&self) -> watch::Receiver<()> {
        self.who_may.subscribe()
    }

    pub fn hear(&self) -> broadcast::Receiver<Heard> {
        self.news.subscribe()
    }

    pub fn for_apps(&mut self) -> Index {
        let all = std::mem::take(&mut self.index.threads);
        let mut index = self.index.clone();
        index.threads = self.for_apps.only(&all);
        self.index.threads = all;
        index
    }

    pub fn is_listed(&self, thread: ThreadId) -> bool {
        self.for_apps.has(thread)
    }

    pub fn asks_for(&mut self, app: DeviceId, thread: ThreadId) -> Threads {
        let family = self.for_apps.family(&self.index.threads, thread);
        if self.index.apps.get(&app).is_some_and(|its| its.online) {
            let its = self.asked_for.entry(app).or_default();
            its.adds(&family);
        }
        let all = family.into_iter();
        all.map(|id| (id, self.index.threads[&id].clone()))
            .collect()
    }

    pub fn asks_no_more(&mut self, app: DeviceId) {
        self.asked_for.remove(&app);
    }

    pub fn index_mut(&mut self) -> &mut Index {
        &mut self.index
    }
}

impl Deref for Board {
    type Target = Index;

    fn deref(&self) -> &Index {
        &self.index
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use meh_link::{
        api::{WorkerInfo, devices::DeviceIs, profiles::Room},
        load::Load,
        shared::Profile,
    };
    use meh_proto::{
        id::ProfileId,
        profile::{Account, Harness},
        quota::Reading,
    };

    #[test]
    fn what_clients_hear_is_what_the_index_has() {
        let mut board = Board::new(Index::default());
        let (mut index, mut news) = board.follow();
        let (worker, client) = (DeviceId::made_at(1), DeviceId::made_at(2));
        let load = Load::default();
        board.show(News::Load { worker, load });
        board.tell(client, News::NotificationsSeen { at_ms: 7 });
        let (to, heard) = news.try_recv().unwrap();
        index.apply(heard);
        assert_eq!((to, &index), (None, &*board));
        assert_eq!(board.loads.len(), 1);
        assert_eq!(news.try_recv().unwrap().0, Some(client));
        assert_eq!(board.notifications.seen_ms, 0, "it's for one, not saved");
    }

    fn told(news: &mut broadcast::Receiver<Heard>) -> Vec<News> {
        std::iter::from_fn(|| news.try_recv().ok())
            .map(|(_, news)| news)
            .collect()
    }

    #[test]
    fn a_state_is_told_when_it_changes_and_at_no_other_time() {
        let worker = DeviceId::made_at(1);
        let mut board = Board::new(Index::default());
        let (mut index, mut news) = board.follow();
        let mut info = WorkerInfo {
            online: true,
            ..WorkerInfo::default()
        };
        let mut shows = |board: &mut Board, info: &WorkerInfo| {
            let info = Box::new(info.clone());
            board.show(News::Worker { worker, info });
            let told = told(&mut news);
            told.iter().for_each(|news| index.apply(news.clone()));
            assert_eq!(index, **board);
            let states = told.into_iter().filter_map(|news| match news {
                News::DeviceIs { device, state } => Some((device, state?.is)),
                _ => None,
            });
            states.collect::<Vec<_>>()
        };
        assert_eq!(shows(&mut board, &info), [(worker, DeviceIs::Online)]);
        info.threads.disk_bytes = 7;
        assert_eq!(shows(&mut board, &info), [], "that says nothing about it");
        (info.online, info.update.is_restarting) = (false, true);
        assert_eq!(shows(&mut board, &info), [(worker, DeviceIs::Restarting)]);
        info.update.is_restarting = false;
        assert_eq!(shows(&mut board, &info), [(worker, DeviceIs::Offline)]);
    }

    #[test]
    fn usage_that_is_out_comes_back_once_its_time_is_over() {
        let (now, profile) = (now_ms(), ProfileId::made_at(1));
        let mut index = Index::default();
        let account = Account::Subscription {
            email: None,
            plan: None,
            organization: None,
        };
        let its = Profile {
            name: "Claude".into(),
            harness: Harness::ClaudeCode,
            account,
            group: None,
        };
        index.state.profiles.insert(profile, its);
        let mut board = Board::new(index);
        let until_ms = now + 60_000;
        let readings = vec![Reading {
            limit: "all".into(),
            name: None,
            window: "5-hour".into(),
            used_percent: 100.,
            resets_at_ms: Some(until_ms),
            as_of_ms: now,
        }];
        board.show(News::Quota { profile, readings });
        let room = |board: &Board| board.profile(profile, now).room.clone();
        assert_eq!(room(&board), Room::Out { until_ms });
        let (_, mut news) = board.follow();
        board.show_whats_due(until_ms - 1);
        assert_eq!(told(&mut news), []);
        board.show_whats_due(until_ms);
        assert_eq!(told(&mut news).len(), 1);
        assert_eq!(room(&board), Room::Unknown);
    }
}
