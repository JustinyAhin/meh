use crate::for_nobody::NOTHING_FOR_YOU;
use meh_proto::{
    content::Block,
    event::{Event, EventKind, ReplyTarget, WaitEnd},
    id::{MessageId, ThreadId},
};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

pub const INSTRUCTIONS: &str = "You're a coordinator in meh. The person hears from you only when you have the answer, the result, or a question only they can decide (`user_ask`). Never say what you're about to do, that you started work, or who does it. Answer read-only questions yourself. Never edit files or commit in this worktree: hand every code change or longer task to a thread without asking (`thread_send` if one is on it, otherwise `thread_start`), then end your turn with only: Nothing for you. You're woken when it's done.\n\n\
Each message comes with a list of your threads. Send a follow-up on the same work to that thread with `thread_send` while it's active or unmerged. Once its pull request is merged, or for unrelated work, start a new thread with `thread_start` (it branches from the newest main branch). Never have two threads change the same thing.\n\n\
When a thread finishes, answer what the person asked: what's different now and what they can do with it, in a sentence or two. If it failed, say so, and what you suggest. If a thread has a question, use `thread_answer` if you know, and otherwise ask the person (`user_ask`).\n\n\
Each thread lands its own work, the way the project says. If the person asks how something was done or who did it, tell them.";

pub const THREAD_START_DESCRIPTION: &str = "Start a thread on code changes or longer work, in its own worktree branched from the newest main branch (unless you committed here).";

pub const ANSWER_RETRY_PROMPT: &str = "You ended without answering, and no thread is working on this request. Answer the person directly, or hand the work to a thread and then end with only \"Nothing for you.\"";

pub const MAX_CONTEXT_SUBTHREADS: usize = 20;
pub const MAX_PROMPT_EXCERPT_CHARS: usize = 160;
pub const MAX_TITLE_EXCERPT_CHARS: usize = 120;
pub const MAX_REQUEST_EXCERPT_CHARS: usize = 200;
pub const MAX_CONTEXT_CHARS: usize = 4000;
pub const MAX_TRACKED_ENTRIES: usize = 50;

#[must_use]
pub fn session_note(is_coordinator: bool) -> Option<&'static str> {
    is_coordinator.then_some(INSTRUCTIONS)
}

#[must_use]
pub fn is_tool_allowed(is_coordinator: bool, tool_name: &str) -> bool {
    !(is_coordinator && tool_name == "thread_offer")
}

#[must_use]
pub fn applies_to_new_thread(
    coordinator_enabled: bool,
    has_parent: bool,
    is_chat: bool,
    is_folder: bool,
) -> bool {
    coordinator_enabled && !has_parent && !is_chat && !is_folder
}

#[must_use]
pub fn should_branch_from_default(
    is_coordinator: bool,
    is_same_project: bool,
    has_own_commits: Option<bool>,
) -> bool {
    is_coordinator && is_same_project && has_own_commits == Some(false)
}

#[must_use]
pub fn truncate_excerpt(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() <= max_chars {
        return collapsed;
    }
    if max_chars == 1 {
        return "…".to_owned();
    }
    let mut truncated: String = collapsed.chars().take(max_chars - 1).collect();
    let trimmed_len = truncated.trim_end().len();
    truncated.truncate(trimmed_len);
    truncated.push('…');
    truncated
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubthreadSummary {
    pub thread_id: ThreadId,
    pub title: String,
    pub state: String,
    pub pr: Option<String>,
    pub last_prompt: Option<String>,
    pub is_active: bool,
    pub has_open_pr: bool,
    pub last_active_ms: u64,
}

#[must_use]
pub fn format_subthread_context(subthreads: &[SubthreadSummary]) -> Option<String> {
    if subthreads.is_empty() {
        return None;
    }
    let mut ordered: Vec<&SubthreadSummary> = subthreads.iter().collect();
    ordered.sort_by_key(|item| {
        (
            Reverse(item.is_active),
            Reverse(item.has_open_pr),
            Reverse(item.last_active_ms),
            item.thread_id,
        )
    });

    let mut out = String::from("Your threads:");
    let mut used_chars = out.chars().count();
    for item in ordered.into_iter().take(MAX_CONTEXT_SUBTHREADS) {
        let title = truncate_excerpt(&item.title, MAX_TITLE_EXCERPT_CHARS);
        let state = truncate_excerpt(&item.state, 40);
        let mut line = format!("\n- {} \"{}\" [{}]", item.thread_id, title, state);
        if let Some(pr) = item.pr.as_deref() {
            let pr = truncate_excerpt(pr, 80);
            if !pr.is_empty() {
                line.push_str(&format!(" (PR: {pr})"));
            }
        }
        if let Some(prompt) = item.last_prompt.as_deref() {
            let prompt = truncate_excerpt(prompt, MAX_PROMPT_EXCERPT_CHARS);
            if !prompt.is_empty() {
                line.push_str(&format!(" — {prompt}"));
            }
        }
        let line_chars = line.chars().count();
        if used_chars + line_chars > MAX_CONTEXT_CHARS {
            let remaining = MAX_CONTEXT_CHARS.saturating_sub(used_chars);
            if remaining > 2 && out == "Your threads:" {
                out.push('\n');
                out.push_str(&truncate_excerpt(
                    line.trim_start_matches('\n'),
                    remaining - 1,
                ));
            }
            break;
        }
        out.push_str(&line);
        used_chars += line_chars;
    }
    Some(out)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnSilence {
    Answered,
    AllowedPending,
    RetryNeeded,
    FallbackFailure,
}

#[must_use]
pub fn evaluate_turn_silence(
    turn: &[Event],
    dispatched_work_in_turn: bool,
    has_waiting_starts_item: bool,
    retries_used: u8,
) -> TurnSilence {
    let mut last_agent_message: Option<&[Block]> = None;
    let mut requires_answer = false;
    let mut has_thread_or_news = false;
    let mut has_begun = false;

    for event in turn {
        match &event.kind {
            EventKind::Replied { .. }
            | EventKind::Asked { .. }
            | EventKind::SecretAsked(_)
            | EventKind::GoalStuck { .. }
            | EventKind::GoalOver { .. } => return TurnSilence::Answered,
            EventKind::AgentMessage { content, .. } => {
                last_agent_message = Some(content.as_slice());
            }
            EventKind::TurnStarted => {
                has_begun = true;
            }
            EventKind::UserMessage {
                queued: false,
                from: None,
                ..
            }
            | EventKind::Delivered { .. }
            | EventKind::Answered {
                queued: false,
                from: None,
                ..
            }
            | EventKind::SecretGiven { .. }
            | EventKind::SecretDeclined { .. }
            | EventKind::SubthreadFinished { .. }
            | EventKind::Answering { .. } => {
                requires_answer = true;
            }
            EventKind::UserMessage {
                queued: false,
                from: Some(_),
                ..
            }
            | EventKind::Answered {
                queued: false,
                from: Some(_),
                ..
            } => {
                has_thread_or_news = true;
            }
            kind if !has_begun && is_non_person_news(kind) => {
                has_thread_or_news = true;
            }
            _ => {}
        }
    }

    if let Some(content) = last_agent_message
        && !is_silent_content(content)
    {
        return TurnSilence::Answered;
    }

    if dispatched_work_in_turn || has_waiting_starts_item {
        return TurnSilence::AllowedPending;
    }

    if retries_used == 0 && has_thread_or_news && !requires_answer {
        return TurnSilence::AllowedPending;
    }

    if retries_used == 0 {
        TurnSilence::RetryNeeded
    } else {
        TurnSilence::FallbackFailure
    }
}

fn is_non_person_news(kind: &EventKind) -> bool {
    match kind {
        EventKind::WaitOver { end, .. } => *end != WaitEnd::Cancelled,
        EventKind::PrChanged { note, .. } => !note.is_empty(),
        _ => false,
    }
}

fn is_silent_content(content: &[Block]) -> bool {
    match content {
        [] => true,
        [Block::Text { text }] => {
            let trimmed = text.trim();
            trimmed.is_empty() || matches_nothing_for_you(trimmed)
        }
        blocks
            if blocks
                .iter()
                .all(|block| matches!(block, Block::Text { text } if text.trim().is_empty())) =>
        {
            true
        }
        _ => false,
    }
}

fn matches_nothing_for_you(text: &str) -> bool {
    let normalize = |value: &str| {
        value
            .trim_matches(|c: char| !c.is_alphanumeric())
            .to_lowercase()
    };
    normalize(text) == normalize(NOTHING_FOR_YOU)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
pub struct DispatchRecord {
    pub request_id: MessageId,
    #[serde(default)]
    pub request_seq: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub request_excerpt: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_prompt: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(default)]
pub struct CoordinatorTracker {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub dispatches: BTreeMap<ThreadId, DispatchRecord>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub retries: BTreeMap<MessageId, u8>,
}

impl CoordinatorTracker {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.dispatches.is_empty() && self.retries.is_empty()
    }

    pub fn record_dispatch(
        &mut self,
        thread_id: ThreadId,
        request_id: MessageId,
        request_seq: u64,
        request_excerpt: impl AsRef<str>,
        prompt: impl AsRef<str>,
    ) {
        let record = DispatchRecord {
            request_id,
            request_seq,
            request_excerpt: truncate_excerpt(request_excerpt.as_ref(), MAX_REQUEST_EXCERPT_CHARS),
            last_prompt: truncate_excerpt(prompt.as_ref(), MAX_PROMPT_EXCERPT_CHARS),
        };
        self.dispatches.insert(thread_id, record);
        self.prune_old(MAX_TRACKED_ENTRIES);
    }

    #[must_use]
    pub fn resolve_reply_targets(&self, subthread_ids: &[ThreadId]) -> Vec<ReplyTarget> {
        let mut seen = BTreeSet::new();
        let mut targets = Vec::new();
        for thread_id in subthread_ids {
            let Some(record) = self.dispatches.get(thread_id) else {
                continue;
            };
            if seen.insert(record.request_id) {
                targets.push(ReplyTarget {
                    message_id: record.request_id,
                    message_seq: record.request_seq,
                    excerpt: record.request_excerpt.clone(),
                });
            }
        }
        targets
    }

    #[must_use]
    pub fn retry_count(&self, request_id: MessageId) -> u8 {
        self.retries.get(&request_id).copied().unwrap_or(0)
    }

    pub fn increment_retry(&mut self, request_id: MessageId) -> u8 {
        let count = self.retries.entry(request_id).or_insert(0);
        *count = count.saturating_add(1);
        let updated = *count;
        self.prune_old(MAX_TRACKED_ENTRIES);
        updated
    }

    pub fn clear_retry(&mut self, request_id: MessageId) {
        self.retries.remove(&request_id);
    }

    pub fn prune_old(&mut self, max_entries: usize) {
        while self.retries.len() > max_entries {
            self.retries.pop_first();
        }
        if self.dispatches.len() > max_entries {
            let mut order: Vec<(u64, MessageId, ThreadId)> = self
                .dispatches
                .iter()
                .map(|(thread_id, record)| (record.request_seq, record.request_id, *thread_id))
                .collect();
            order.sort_unstable();
            let remove_count = self.dispatches.len() - max_entries;
            for (_, _, thread_id) in order.into_iter().take(remove_count) {
                self.dispatches.remove(&thread_id);
            }
        }
    }
}

#[cfg(test)]
mod tests;
