use super::{Side, finding::Places};
use meh_client::tabs::Tabs;
use meh_proto::id::ThreadId;
use serde_json::Value;
use std::{
    collections::{BTreeMap, VecDeque},
    mem::take,
};

const MOST: usize = 20;

#[derive(Default)]
pub struct ToolLeft {
    pub looking: Value,
    pub places: Places,
}

pub type Left = BTreeMap<String, ToolLeft>;

#[derive(Default)]
pub struct Remembered(VecDeque<(ThreadId, Left)>);

impl Remembered {
    fn keep(&mut self, thread: ThreadId, left: Left) {
        self.0.retain(|(of, _)| *of != thread);
        self.0.push_front((thread, left));
        self.0.truncate(MOST);
    }

    fn take(&mut self, thread: ThreadId) -> Option<Left> {
        let at = self.0.iter().position(|(of, _)| *of == thread)?;
        self.0.remove(at).map(|(_, left)| left)
    }
}

impl Side {
    pub(super) fn go_to(&mut self, thread: Option<ThreadId>, tabs: Tabs) {
        self.leave();
        let mut remembered = take(&mut self.remembered);
        if let Some(before) = self.thread {
            remembered.keep(before, take(&mut self.left));
        }
        let left = thread.and_then(|thread| remembered.take(thread));
        *self = Self {
            thread,
            tabs,
            left: left.unwrap_or_default(),
            remembered,
            quiet: true,
            ..Self::default()
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, px};
    use meh_client::tabs::{Key, Tab};
    use meh_proto::ui::View;
    use serde_json::json;
    use std::prelude::v1::test;

    fn goes(side: &mut Side, to: impl Into<Option<ThreadId>>) {
        let mut tabs = Tabs::default();
        tabs.open(Tab::new(Key::Tool("notes".to_owned()), "Notes", "box"));
        side.go_to(to.into(), tabs);
    }

    fn looks_at(side: &mut Side, thread: ThreadId, at: Value) {
        goes(side, thread);
        side.looking = at;
    }

    #[test]
    fn a_thread_you_come_back_to_is_where_you_left_it() {
        let [first, second] = [1, 2].map(ThreadId::made_at);
        let mut side = Side::default();
        looks_at(&mut side, first, json!({"file": "src"}));
        goes(&mut side, second);
        assert!(side.left.is_empty() && side.looking.is_null());
        goes(&mut side, None);
        goes(&mut side, first);
        assert_eq!(side.left["notes"].looking, json!({"file": "src"}));
        looks_at(&mut side, second, Value::Null);
        goes(&mut side, first);
        goes(&mut side, second);
        assert!(side.left.is_empty(), "it was at the start");
    }

    #[test]
    fn leaving_keeps_a_tools_scroll_position_and_overview_scroll_stays_separate() {
        let thread = ThreadId::made_at(1);
        let mut side = Side::default();
        goes(&mut side, thread);
        side.overview_scroll.set_offset(point(px(0.), px(-140.)));
        side.looking = json!({"file": "src/main.rs"});
        side.show(super::super::looks::tests::drawn_as(View::Text {
            text: "hi".into(),
        }));
        side.scroll.set_offset(point(px(0.), px(-85.)));
        side.leave();
        assert_eq!(side.overview_scroll.offset().y, px(-140.));
        assert_eq!(side.scroll.offset().y, px(0.));
        let saved = side.left.remove("notes").unwrap();
        assert_eq!(saved.looking, json!({"file": "src/main.rs"}));
        assert_eq!(
            saved.places.of(&json!({"file": "src/main.rs"})),
            Some(point(px(0.), px(-85.)))
        );
        side.looking = saved.looking;
        side.places = saved.places;
        side.show(super::super::looks::tests::drawn_as(View::Text {
            text: "hi".into(),
        }));
        assert_eq!(side.scroll.offset().y, px(-85.));
    }

    #[test]
    fn leaving_twice_when_hiding_then_switching_threads_keeps_saved_tool_state() {
        let [first, second] = [1, 2].map(ThreadId::made_at);
        let mut side = Side::default();
        looks_at(&mut side, first, json!({"file": "src"}));
        side.show(super::super::looks::tests::drawn_as(View::Text {
            text: "hi".into(),
        }));
        side.scroll.set_offset(point(px(0.), px(-60.)));
        side.leave();
        goes(&mut side, second);
        goes(&mut side, first);
        let saved = &side.left["notes"];
        assert_eq!(saved.looking, json!({"file": "src"}));
        assert_eq!(
            saved.places.of(&json!({"file": "src"})),
            Some(point(px(0.), px(-60.)))
        );
    }

    #[test]
    fn search_result_scroll_position_survives_leaving_even_while_typing_flag_is_set() {
        let thread = ThreadId::made_at(1);
        let mut side = Side::default();
        goes(&mut side, thread);
        let search = meh_proto::ui::Search {
            label: "Find".into(),
            typed: String::new(),
            open: None,
        };
        assert!(side.types(&search, "unit"));
        assert!(side.is_typing());
        side.show(super::super::looks::tests::drawn_as(View::Text {
            text: "results".into(),
        }));
        side.scroll.set_offset(point(px(0.), px(-120.)));
        side.leave();
        let saved = side.left.remove("notes").unwrap();
        assert_eq!(saved.looking, search.at("unit"));
        assert_eq!(
            saved.places.of(&search.at("unit")),
            Some(point(px(0.), px(-120.)))
        );
    }

    #[test]
    fn only_the_latest_threads_are_remembered() {
        let all: Vec<_> = (0..=MOST as u64).map(ThreadId::made_at).collect();
        let mut side = Side::default();
        for thread in &all {
            looks_at(&mut side, *thread, json!(1));
        }
        goes(&mut side, None);
        assert_eq!(side.remembered.0.len(), MOST);
        goes(&mut side, all[0]);
        assert!(side.left.is_empty(), "that's too long ago");
        goes(&mut side, all[MOST]);
        assert_eq!(side.left["notes"].looking, json!(1));
    }
}
