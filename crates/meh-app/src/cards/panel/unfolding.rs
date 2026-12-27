use super::{PanelView, PanelViewHost};
use crate::{
    cards::CardEvent,
    look::{MONO, look},
    names::{self, Named as _},
    panel::{code, surface::Seen, view},
    ui::{self, Ring as _},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use meh_client::{
    find::is_many,
    query::Shows,
    views::{FILE, unfolding_rows, what_opens},
    words,
};
use meh_link::{
    api::views::{LookAtPanel, Looked, Saw},
    find,
};
use meh_proto::ui::{Row, View};
use serde_json::Value;
use std::sync::Arc;

const MOST_UNFOLDED: usize = 64;
const FILTER_LABEL: &str = "Filter files";

fn collect_unfolding<'a>(view: &'a View, out: &mut Vec<&'a Row>) {
    match view {
        View::Column { children } => {
            for child in children {
                collect_unfolding(child, out);
            }
        }
        other => {
            if let Some(rows) = unfolding_rows(other) {
                out.extend(rows);
            }
        }
    }
}

fn looked_in(now: &Shows<Looked>) -> Option<&Arc<Looked>> {
    match now {
        Shows::Here { answer, .. } | Shows::Before { answer, .. } => Some(answer),
        Shows::NotYet { .. } | Shows::Not { .. } => None,
    }
}

pub(super) struct UnfoldingSpec<'a> {
    pub entity: Entity<PanelView>,
    pub holes: &'a ui::Holes,
    pub spots: &'a ui::Spots,
    pub rows: &'a [Row],
    pub find: Option<&'a str>,
    pub key: &'a str,
}

impl PanelView {
    pub(super) fn toggle_unfolded(&mut self, open: Value) {
        if let Some(at) = self.unfolded.iter().position(|it| it == &open) {
            self.unfolded.remove(at);
        } else {
            self.unfolded.push(open);
            if self.unfolded.len() > MOST_UNFOLDED {
                self.unfolded.remove(0);
            }
        }
    }

    pub(super) fn diff_limit_for(&self, key: &str) -> usize {
        self.diff_limit
            .get(key)
            .copied()
            .unwrap_or(code::INITIAL_LINES)
    }

    pub(super) fn show_more_diff_lines(&mut self, key: String) {
        let next = self.diff_limit_for(&key).saturating_add(code::LINE_CHUNK);
        self.diff_limit.insert(key, next);
    }

    pub(super) fn follow_unfolded(&mut self, cx: &App) {
        if !self.is_shown || !self.looking.is_null() || self.around.search.is_some() {
            self.unfolded_views
                .are(&self.hub.read(cx).board, None::<LookAtPanel>);
            return;
        }
        let opens: Vec<Value> = match self.view() {
            Some(view) => {
                let mut rows = Vec::new();
                collect_unfolding(view, &mut rows);
                rows.into_iter()
                    .filter_map(|row| row.open.clone())
                    .collect()
            }
            None => Vec::new(),
        };
        if opens.is_empty() {
            self.unfolded_views
                .are(&self.hub.read(cx).board, None::<LookAtPanel>);
            return;
        }
        self.unfolded.retain(|it| opens.contains(it));
        if !self.unfolded_initialized {
            if let Some(first) = opens.first() {
                self.unfolded.push(first.clone());
            }
            self.unfolded_initialized = true;
        }
        let thread = self.thread;
        let panel = self.panel.clone();
        let queries = self
            .unfolded
            .iter()
            .take(MOST_UNFOLDED)
            .map(|open| LookAtPanel {
                thread,
                panel: panel.clone(),
                at: Some(open.clone()),
                page_hash: None,
                supports_prompt: false,
            });
        self.unfolded_views.are(&self.hub.read(cx).board, queries);
    }

    pub(super) fn render_unfolding_files(
        &mut self,
        spec: UnfoldingSpec<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let UnfoldingSpec {
            entity,
            holes,
            spots,
            rows,
            find,
            key,
        } = spec;
        let look = look(cx);
        let filter_label = find
            .map(str::to_owned)
            .or_else(|| is_many(rows.len()).then(|| FILTER_LABEL.to_owned()));
        let field = filter_label.as_deref().map(|label| {
            let mut host = PanelViewHost::new(self, entity.clone(), holes.clone(), spots.clone());
            view::find_field(&mut host, key, label, window, cx)
        });
        let words = field
            .as_ref()
            .map(|field| field.read(cx).value())
            .unwrap_or_default();

        let (total_added, total_removed) = rows.iter().fold((0_u64, 0_u64), |sum, row| {
            let (added, removed) = row.counts.unwrap_or_default();
            (sum.0 + u64::from(added), sum.1 + u64::from(removed))
        });

        let matching: Vec<(usize, &Row)> = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| words.is_empty() || find::score(&words, &row.title, "").is_some())
            .collect();

        let all_opens: Vec<Value> = rows
            .iter()
            .filter_map(|row| row.open.clone())
            .take(MOST_UNFOLDED)
            .collect();
        let all_open =
            !all_opens.is_empty() && all_opens.iter().all(|open| self.unfolded.contains(open));

        let wrap = !self.diff_nowrap;
        let can_open_file = what_opens(&self.hub.read(cx).index, FILE).is_some();

        let wrap_entity = entity.clone();
        let summary = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(12.))
            .child(
                div()
                    .text_color(look.quiet)
                    .child(words::count(rows.len() as u64, "file")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .font_family(MONO)
                    .font_features(ui::even_digits())
                    .child(
                        div()
                            .text_color(look.added)
                            .child(format!("+{total_added}")),
                    )
                    .child(
                        div()
                            .text_color(look.removed)
                            .child(format!("−{total_removed}")),
                    ),
            )
            .child(div().flex_1())
            .child(code::tool_pill(
                SharedString::from(format!("wrap-{key}")),
                "Wrap",
                "Wrap",
                wrap,
                &look,
                move |_, _, cx| {
                    wrap_entity.update(cx, |this, cx| {
                        this.diff_nowrap = !this.diff_nowrap;
                        cx.notify();
                    });
                },
            ))
            .when(all_opens.len() > 1, |bar| {
                let label = if all_open {
                    "Collapse all"
                } else {
                    "Expand all"
                };
                let targets = all_opens.clone();
                let toggle_entity = entity.clone();
                bar.child(code::tool_pill(
                    SharedString::from(format!("toggle-all-{key}")),
                    label,
                    label,
                    false,
                    &look,
                    move |_, _, cx| {
                        toggle_entity.update(cx, |this, cx| {
                            if all_open {
                                this.unfolded.retain(|it| !targets.contains(it));
                            } else {
                                for target in &targets {
                                    if !this.unfolded.contains(target) {
                                        this.unfolded.push(target.clone());
                                    }
                                }
                                if this.unfolded.len() > MOST_UNFOLDED {
                                    let drop_count = this.unfolded.len() - MOST_UNFOLDED;
                                    this.unfolded.drain(0..drop_count);
                                }
                            }
                            this.follow_unfolded(cx);
                            cx.notify();
                        });
                    },
                ))
            });

        let cards: Vec<AnyElement> = matching
            .iter()
            .map(|(at, row)| {
                let card_key = format!("{key}.{at}");
                let open = row.open.clone();
                let is_open = open
                    .as_ref()
                    .is_some_and(|open| self.unfolded.contains(open));
                let open_for_toggle = open.clone();
                let toggle_entity = entity.clone();
                let on_toggle: code::ClickHandler = Box::new(move |_, _, cx| {
                    if let Some(open) = open_for_toggle.clone() {
                        toggle_entity.update(cx, |this, cx| {
                            this.toggle_unfolded(open);
                            this.follow_unfolded(cx);
                            cx.notify();
                        });
                    }
                });
                let open_file_path = row.title.clone();
                let open_file_entity = entity.clone();
                let on_open_file = (is_open && can_open_file).then(|| -> code::ClickHandler {
                    Box::new(move |_, _, cx| {
                        cx.stop_propagation();
                        open_file_entity.update(cx, |_, cx| {
                            cx.emit(CardEvent::OpenFile(open_file_path.clone()));
                        });
                    })
                });
                let head = code::file_card_header(
                    code::FileHeader {
                        id: SharedString::from(format!("file-head-{card_key}")),
                        path: &row.title,
                        counts: row.counts,
                        unfolded: Some(is_open),
                        wrap: None,
                        on_open_file,
                        on_toggle: Some(on_toggle),
                        holes,
                    },
                    &look,
                );
                let body = is_open.then(|| {
                    self.render_unfolded_body(
                        entity.clone(),
                        holes,
                        spots,
                        open.as_ref(),
                        &row.title,
                        &card_key,
                        window,
                        cx,
                    )
                });
                div()
                    .flex()
                    .flex_col()
                    .rounded(px(8.))
                    .overflow_hidden()
                    .bg(look.panel)
                    .child(head)
                    .children(body)
                    .into_any_element()
            })
            .collect();

        let none = cards.is_empty() && !words.is_empty();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .children(field.zip(filter_label).map(|(field, name)| {
                let input = ui::input(&field).cleanable().aria_label(name.clone());
                names::field(name, input)
            }))
            .child(summary)
            .children(cards)
            .when(none, |list| list.child(ui::quiet("Nothing matches.", cx)))
            .into_any_element()
    }

    #[expect(clippy::too_many_arguments, reason = "internal render helper")]
    fn render_unfolded_body(
        &mut self,
        entity: Entity<PanelView>,
        holes: &ui::Holes,
        spots: &ui::Spots,
        open: Option<&Value>,
        fallback_path: &str,
        card_key: &str,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let look = look(cx);
        let Some(open) = open else {
            return div().into_any_element();
        };
        let query = LookAtPanel {
            thread: self.thread,
            panel: self.panel.clone(),
            at: Some(open.clone()),
            page_hash: None,
            supports_prompt: false,
        };
        let now = self.unfolded_views.now(&query);
        if let Some(looked) = looked_in(&now) {
            match &looked.is {
                Saw::View(view) => match view.as_ref() {
                    View::Diff { path, text } => {
                        let expand_key = card_key.to_owned();
                        let limit = self.diff_limit_for(&expand_key);
                        let wrap = !self.diff_nowrap;
                        let expand_entity = entity.clone();
                        let on_show_more: code::ClickHandler = Box::new(move |_, _, cx| {
                            expand_entity.update(cx, |this, cx| {
                                this.show_more_diff_lines(expand_key.clone());
                                cx.notify();
                            });
                        });
                        return code::diff_body(
                            code::DiffBody {
                                path: if path.is_empty() { fallback_path } else { path },
                                text,
                                key: card_key,
                                wrap,
                                limit,
                                on_show_more,
                                holes,
                            },
                            &look,
                        );
                    }
                    other => {
                        let other = other.clone();
                        let nested = Seen {
                            from: looked.from.clone(),
                            at: Some(open.clone()),
                        };
                        let previous = self.unfolded_seen.replace(nested);
                        let rendered = {
                            let mut host =
                                PanelViewHost::new(self, entity, holes.clone(), spots.clone());
                            view::render_view(
                                &mut host,
                                &other,
                                format!("{card_key}.view"),
                                window,
                                cx,
                            )
                        };
                        self.unfolded_seen = previous;
                        return div().p(px(12.)).child(rendered).into_any_element();
                    }
                },
                Saw::Failed(why) => {
                    return render_unfolded_error(entity, card_key, why, cx);
                }
            }
        }
        match now {
            Shows::Not { why } => render_unfolded_error(entity, card_key, &why, cx),
            Shows::NotYet { is_slow: true } => div()
                .px(px(12.))
                .py(px(10.))
                .text_size(ui::CONTROL)
                .text_color(look.quiet)
                .child(ui::busy("Loading", cx))
                .into_any_element(),
            _ => div().h(px(36.)).into_any_element(),
        }
    }
}

fn render_unfolded_error(
    entity: Entity<PanelView>,
    card_key: &str,
    why: &str,
    cx: &App,
) -> AnyElement {
    let look = look(cx);
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(12.))
        .py(px(10.))
        .text_size(ui::CONTROL)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(look.quiet)
                .child(ui::sentence(why)),
        )
        .child(
            div()
                .id(SharedString::from(format!("retry-{card_key}")))
                .role(Role::Button)
                .named("Try again")
                .tab_index(0)
                .cursor_pointer()
                .px(px(8.))
                .py(px(4.))
                .rounded(px(6.))
                .text_size(px(12.))
                .text_color(look.text)
                .bg(look.raise)
                .hover(|s| s.bg(look.raise_2))
                .ring(look.focus)
                .child("Try again")
                .on_click(move |_, _, cx| {
                    entity.update(cx, |this, cx| {
                        this.unfolded_views.asks_again();
                        cx.notify();
                    });
                }),
        )
        .into_any_element()
}
