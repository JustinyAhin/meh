use crate::{project_elsewhere, project_name, pull_request::Together};
use meh_link::api::{Index, Listed};
use meh_proto::{
    id::ThreadId,
    thread::{Needs, State, ThreadLayout},
};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "SubthreadNow"))]
pub struct Now {
    pub title: String,
    pub began_ms: u64,
    pub state: State,
    pub is_working: bool,
    pub is_away: bool,
    pub asks: Option<String>,
    pub device: Option<String>,
    pub project: Option<String>,
    pub pr: Option<Together>,
}

impl Now {
    fn detail(&self) -> String {
        [
            self.asks.as_deref(),
            self.project.as_deref(),
            self.device.as_deref(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    }
}

#[derive(Serialize)]
pub struct OverviewRow {
    pub thread: ThreadId,
    #[serde(flatten)]
    pub child: Now,
    pub detail: String,
    pub turn_index: usize,
    pub turn_count: usize,
    pub says: &'static str,
}

#[derive(Default)]
pub struct Overview {
    pub has_transcript: bool,
    pub subthreads: Vec<OverviewRow>,
}

impl Overview {
    pub fn is_empty(&self) -> bool {
        !self.has_transcript && self.subthreads.is_empty()
    }
}

pub fn in_overview(index: &Index, thread: ThreadId, connected: bool) -> Overview {
    let Some(listed) = index.threads.get(&thread) else {
        return Overview::default();
    };
    let has_transcript = listed.display.layout == ThreadLayout::Coordinator;
    if !has_transcript && !listed.display.hidden_in_sidebar {
        return Overview::default();
    }
    let children = of(index, thread);
    let moves = |child: &Now| connected && child.state == State::Working && child.is_working;
    let turn_count = children.values().filter(|child| moves(child)).count();
    let mut next = 0;
    let rows = children.into_iter().map(|(thread, mut child)| {
        child.is_working &= connected;
        let turn_index = next;
        if moves(&child) {
            next += 1;
        }
        OverviewRow {
            thread,
            detail: child.detail(),
            child,
            turn_index,
            turn_count,
            says: crate::sidebar::says(&index.threads[&thread].status),
        }
    });
    Overview {
        has_transcript,
        subthreads: rows.collect(),
    }
}

pub fn of(index: &Index, parent: ThreadId) -> BTreeMap<ThreadId, Now> {
    let Some(its) = index.threads.get(&parent) else {
        return BTreeMap::new();
    };
    let elsewhere = |listed: &Listed| {
        let device = index.state.devices.get(&listed.worker);
        let device = device.filter(|_| listed.worker != its.worker);
        device.map(|device| device.name.clone())
    };
    index
        .threads
        .iter()
        .filter(|(_, listed)| listed.summary.parent == Some(parent))
        .map(|(id, listed)| {
            let summary = &listed.summary;
            let now = Now {
                title: summary.title.clone(),
                began_ms: id.created_ms(),
                state: listed.status.is,
                is_working: listed.status.moves(),
                is_away: listed.status.is_away,
                asks: asks(listed),
                device: elsewhere(listed),
                project: project_elsewhere(index, *id).map(|its| project_name(index, its)),
                pr: Together::of(summary),
            };
            (*id, now)
        })
        .collect()
}

pub(crate) fn asks(listed: &Listed) -> Option<String> {
    let summary = &listed.summary;
    match listed.status.needs? {
        Needs::Answer => summary.said.clone(),
        Needs::SignIn => summary.sign_in.clone(),
        Needs::Message => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sidebar::tests::Bench;
    use meh_link::{keys::DeviceKey, pairing::DeviceKind, shared::Device};
    use meh_proto::id::{DeviceId, QuestionId};
    use meh_testing::Pretend as _;
    use serde_json::json;

    #[test]
    fn hidden_subthreads_list_their_children_without_a_transcript() {
        let mut bench = Bench::new();
        let parent = bench.thread("Release", |_| {});
        let child = bench.thread("Build", |s| s.parent = Some(parent));
        let nested = bench.thread("Test", |s| s.parent = Some(child));
        let index = &mut bench.index;
        index.threads.get_mut(&parent).unwrap().display.layout = ThreadLayout::Coordinator;
        for id in [child, nested] {
            index
                .threads
                .get_mut(&id)
                .unwrap()
                .display
                .hidden_in_sidebar = true;
        }
        let overview = in_overview(index, parent, true);
        assert!(overview.has_transcript);
        assert_eq!(overview.subthreads.len(), 1);
        assert_eq!(overview.subthreads[0].thread, child);
        let overview = in_overview(index, child, true);
        assert!(!overview.has_transcript);
        assert_eq!(overview.subthreads[0].thread, nested);
        assert!(in_overview(index, nested, true).is_empty());
        index
            .threads
            .get_mut(&child)
            .unwrap()
            .display
            .hidden_in_sidebar = false;
        assert!(in_overview(index, child, true).is_empty());
    }

    #[test]
    fn a_subthread_says_what_it_asks_and_where_it_is_only_when_thats_elsewhere() {
        let mut bench = Bench::new();
        let mac = DeviceId::made_at(2);
        for (id, name) in [(bench.worker, "desk"), (mac, "mac-mini")] {
            let key = DeviceKey::generate().public();
            let device = Device::new(name.into(), DeviceKind::Computer, key);
            bench.index.state.devices.insert(id, device);
        }
        let parent = bench.thread("Release", |_| {});
        let here = bench.thread("Linux", |summary| {
            summary.parent = Some(parent);
            summary.pretend("running", true);
            summary.said = Some("Looking.".into());
        });
        let there = bench.thread("macOS", |summary| {
            summary.parent = Some(parent);
            summary.question = Some(QuestionId::made_at(1));
            summary.said = Some("Which certificate?".into());
        });
        let signed_out = bench.thread("Windows", |summary| {
            summary.parent = Some(parent);
            summary.sign_in = Some("Sign in to Claude again".into());
        });
        let both = bench.thread("iOS", |summary| {
            summary.parent = Some(parent);
            summary.question = Some(QuestionId::made_at(2));
            summary.said = Some("Which phone?".into());
            summary.sign_in = Some("Sign in to Codex again".into());
        });
        let other = bench.thread("Another", |_| {});
        let web = bench.another_project("web");
        let its = bench.index.threads.get_mut(&there).unwrap();
        (its.worker, its.project) = (mac, web);

        let now = of(&bench.index, parent);
        assert_eq!(now.len(), 4);
        let told = |id| serde_json::to_value(&now[&id]).unwrap();
        assert_eq!(
            told(here),
            json!({"title": "Linux", "began_ms": here.created_ms(), "state": "working", "is_working": true, "is_away": false, "asks": null, "device": null, "project": null, "pr": null})
        );
        assert_eq!(
            told(there),
            json!({"title": "macOS", "began_ms": there.created_ms(), "state": "needs_you", "is_working": false, "is_away": false, "asks": "Which certificate?", "device": "mac-mini", "project": "web", "pr": null})
        );
        assert_eq!(told(signed_out)["asks"], "Sign in to Claude again");
        assert_eq!(told(both)["asks"], "Sign in to Codex again");
        assert!(of(&bench.index, other).is_empty());
    }
}
