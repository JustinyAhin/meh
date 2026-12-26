use crate::id::ThreadId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ThreadLayout {
    #[default]
    Full,
    Coordinator,
    #[serde(other)]
    Unknown,
}

impl ThreadLayout {
    pub fn is_full(&self) -> bool {
        matches!(self, Self::Full)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ChildBlockerReason {
    SignIn,
    Secret,
    Approval,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
pub struct ChildBlocker {
    pub thread_id: ThreadId,
    pub title: String,
    pub reason: ChildBlockerReason,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

fn is_zero(count: &u32) -> bool {
    *count == 0
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "typescript", derive(ts_rs::TS))]
#[serde(default)]
pub struct ThreadDisplay {
    #[serde(skip_serializing_if = "ThreadLayout::is_full")]
    pub layout: ThreadLayout,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden_in_sidebar: bool,
    #[serde(skip_serializing_if = "is_zero")]
    pub working_count: u32,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub child_blockers: Vec<ChildBlocker>,
}

impl ThreadDisplay {
    pub fn is_default(&self) -> bool {
        self.layout.is_full()
            && !self.hidden_in_sidebar
            && self.working_count == 0
            && self.child_blockers.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_str, json, to_string};

    #[test]
    fn default_thread_display_serializes_empty_and_round_trips() {
        let display = ThreadDisplay::default();
        assert!(display.is_default());
        let json = to_string(&display).unwrap();
        assert_eq!(json, "{}");
        let parsed: ThreadDisplay = from_str(&json).unwrap();
        assert_eq!(parsed, display);
    }

    #[test]
    fn unknown_layout_and_blocker_reason_deserialize_gracefully() {
        let layout: ThreadLayout = from_str(r#""future_layout""#).unwrap();
        assert_eq!(layout, ThreadLayout::Unknown);
        assert!(!layout.is_full());

        let reason: ChildBlockerReason = from_str(r#""future_reason""#).unwrap();
        assert_eq!(reason, ChildBlockerReason::Unknown);

        let display: ThreadDisplay = serde_json::from_value(json!({
            "layout": "coordinator",
            "hidden_in_sidebar": false,
            "working_count": 2,
            "child_blockers": [{
                "thread_id": ThreadId::made_at(1),
                "title": "Build",
                "reason": "approval"
            }]
        }))
        .unwrap();
        assert!(!display.is_default());
        assert_eq!(display.layout, ThreadLayout::Coordinator);
        assert_eq!(display.working_count, 2);
        assert_eq!(display.child_blockers.len(), 1);
        assert_eq!(display.child_blockers[0].detail, "");
    }
}
