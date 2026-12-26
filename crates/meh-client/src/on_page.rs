use meh_proto::{
    event::{BackgroundTask, PullRequest, Wait, WakeUp},
    goal::Goal,
    id::{MessageId, ProfileId},
    thread::{ChildBlocker, Summary, ThreadLayout, WaitsForYou},
};
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct OutOfReach {
    pub says: String,
    pub since_ms: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "Goal"))]
pub struct GoalOnPage {
    pub id: MessageId,
    pub text: String,
    pub since_ms: u64,
    pub turns: u32,
    pub note: Option<String>,
    pub needs_you: bool,
    pub can_resume: bool,
}

impl GoalOnPage {
    fn new(goal: &Goal, summary: &Summary) -> Self {
        let is_stopped = summary.waits_for_you == Some(WaitsForYou::YouStoppedIt);
        let note = match &goal.stuck {
            Some(stuck) => Some(stuck.words()),
            None => is_stopped.then_some("Goes on after your next message"),
        };
        Self {
            id: goal.id,
            text: goal.text.clone(),
            since_ms: goal.since_ms,
            turns: goal.turns,
            note: note.map(str::to_owned),
            needs_you: goal.stuck.is_some() && !goal.is_paused(),
            can_resume: goal.stuck.is_some(),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ConversationFilter {
    #[default]
    All,
    AnswersOnly,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ConversationView {
    pub filter: ConversationFilter,
    pub read_only: bool,
}

impl ConversationView {
    pub fn for_layout(layout: ThreadLayout) -> Self {
        let filter = match layout {
            ThreadLayout::Coordinator => ConversationFilter::AnswersOnly,
            ThreadLayout::Full | ThreadLayout::Unknown => ConversationFilter::All,
        };
        Self {
            filter,
            read_only: false,
        }
    }

    pub const TRANSCRIPT: Self = Self {
        filter: ConversationFilter::All,
        read_only: true,
    };
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "Summary"))]
pub struct OnPage {
    pub filter: ConversationFilter,
    pub read_only: bool,
    pub working_count: u32,
    pub child_blockers: Vec<ChildBlocker>,
    pub seq: u64,
    pub title: String,
    pub profile: ProfileId,
    pub pr: Option<PullRequest>,
    pub away_since_ms: Option<u64>,
    pub cut_off: Option<OutOfReach>,
    pub is_about_to_start: bool,
    pub asks_nothing: bool,
    pub has_expired: bool,
    pub goal: Option<GoalOnPage>,
    pub background: Vec<BackgroundTask>,
    pub waits: Vec<Wait>,
    pub wake_ups: Vec<WakeUp>,
}

impl OnPage {
    pub fn new(
        summary: &Summary,
        away_since_ms: Option<u64>,
        cut_off: Option<&OutOfReach>,
        is_about_to_start: bool,
    ) -> Self {
        Self {
            filter: ConversationFilter::All,
            read_only: false,
            working_count: 0,
            child_blockers: vec![],
            seq: summary.seq,
            title: summary.title.clone(),
            profile: summary.profile,
            pr: summary.pr.clone(),
            away_since_ms,
            cut_off: cut_off.cloned(),
            is_about_to_start,
            asks_nothing: !summary.asks_something() && summary.archived.is_none(),
            has_expired: summary.has_expired(),
            goal: summary
                .goal
                .as_ref()
                .map(|goal| GoalOnPage::new(goal, summary)),
            background: summary.background.clone(),
            waits: summary.waits.clone(),
            wake_ups: summary.wake_ups.clone(),
        }
    }
}
