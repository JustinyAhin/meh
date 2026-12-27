mod details;
mod work;

use self::work::Up;
use crate::{
    look::{Look, MONO, look},
    names::Named as _,
    over::{Kind, Line},
    shell::Shell,
    ui::{self, Ring as _},
};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use meh_client::{
    overview::{self, Buttons, NOTHING_YET, Row, icon_or_puzzle},
    subthreads,
    tabs::{Key, Tab, is_same_key},
    views::CHANGE,
    words,
};
use meh_proto::{
    pr::PULL_REQUEST_PANEL,
    thing::Thing,
    ui::{Glance, Tab as Plugin},
};
use serde_json::Value;
use std::fmt::Display;

pub(super) const BESIDE_A_ROW: f32 = 8.;
const ALL_PANELS: &str = "all-panels";

impl Shell {
    pub fn render_overview(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let new_items = self.side_news(cx);
        let up = self.what_is_up(cx);
        let changes = self.that_opens(CHANGE, cx);
        let (say, tools) = self.without_a_place(changes.as_ref());
        let tools = self.render_buttons(&tools, &new_items, cx);
        let say: Vec<_> = say
            .into_iter()
            .map(|it| {
                let is_new = has_new_key(&new_items, &Key::Tool(it.id.clone()));
                render_glance(it, is_new, cx)
            })
            .collect();
        let work = self.render_work(changes.as_deref(), cx);
        let running = self.render_running(&up, &new_items, cx);
        let subthreads = self.render_subthreads(cx);
        let made = self.render_made(&up, &new_items, cx);
        let transcript = self.render_transcript(cx);
        let is_empty = transcript.is_none()
            && work.is_none()
            && running.is_none()
            && subthreads.is_none()
            && made.is_none()
            && say.is_empty();
        let trouble = self.side_trouble(cx);
        let is_empty = is_empty && trouble.is_none() && self.newest_things().here().is_some();
        let is_heard = self.has_heard_of_panels(cx);
        let body = div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .px(px(16.))
            .pb(px(18.))
            .children(transcript)
            .when(is_heard, |body| {
                body.children(tools)
                    .children(work)
                    .children(running)
                    .children(subthreads)
                    .children(made)
                    .when(!say.is_empty(), |body| body.child(list(say)))
                    .when(is_empty, |body| {
                        let nothing = ui::quiet(NOTHING_YET, cx);
                        body.child(nothing.py(px(36.)).flex().justify_center())
                    })
            })
            .children(trouble.map(|trouble| ui::quiet(trouble, cx)));
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("overview-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.side.overview_scroll)
                    .vertical_scrollbar(&self.side.overview_scroll)
                    .child(body),
            )
            .children(self.render_details(&up, window, cx))
            .into_any_element()
    }

    fn render_transcript(&self, cx: &mut Context<Self>) -> Option<Div> {
        let thread = self.side.thread?;
        if !subthreads::has_transcript(&self.hub.read(cx).index, thread) {
            return None;
        }
        let look = look(cx);
        let row = line("transcript", "Transcript".into(), cx)
            .items_center()
            .h(px(32.))
            .child(ui::icon("scroll-text").text_color(look.quiet))
            .child(name("Transcript".into()))
            .on_click(cx.listener(move |shell, _, window, cx| {
                shell.open_transcript(thread, None, window, cx);
            }));
        Some(list(vec![row.into_any_element()]))
    }

    fn without_a_place(&self, changes: Option<&String>) -> (Vec<&Plugin>, Vec<&Plugin>) {
        let has_a_place = |plugin: &&Plugin| {
            plugin.below
                || plugin.id == PULL_REQUEST_PANEL
                || plugin.url.is_some()
                || Some(&plugin.id) == changes
        };
        let others = self.side.there.tabs.iter().filter(|it| !has_a_place(it));
        others.partition(|it| it.glance.is_some())
    }

    fn render_buttons(
        &self,
        tools: &[&Plugin],
        new_items: &[Tab],
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let opened = self.hub.read(cx).index.panels_opened.clone();
        let Buttons { panels, all } = overview::buttons(tools, &opened.unwrap_or_default());
        let hidden_has_new = tools.iter().any(|tool| {
            !panels.iter().any(|shown| shown.id == tool.id)
                && has_new_key(new_items, &Key::Tool(tool.id.clone()))
        });
        let mut its: Vec<_> = panels
            .into_iter()
            .map(|it| {
                let is_new = has_new_key(new_items, &Key::Tool(it.id.clone()));
                render_tool(it, is_new, cx)
            })
            .collect();
        its.extend(all.map(|says| {
            button(ALL_PANELS, "layout-grid", says, hidden_has_new, cx)
                .relative()
                .child(self.spots.record(ALL_PANELS.into()))
                .on_click(cx.listener(|shell, _, window, cx| {
                    let at = shell.spots.menu_from_the_left(ALL_PANELS);
                    shell.show_list(Kind::Panels(at), window, cx);
                }))
                .into_any_element()
        }));
        let has_some = !its.is_empty();
        has_some.then(|| div().flex().flex_wrap().gap(px(6.)).children(its))
    }

    pub fn panel_lines(&self, cx: &App) -> Vec<Line> {
        let changes = self.that_opens(CHANGE, cx);
        let (_, tools) = self.without_a_place(changes.as_ref());
        let lines = tools.into_iter().map(|its| {
            let id = its.id.clone();
            Line {
                icon: Some(ui::known_icon(&its.icon)),
                ..Line::new(its.name.clone(), move |shell, window, cx| {
                    shell.open_tool(&id, Value::Null, window, cx);
                })
            }
        });
        lines.collect()
    }

    fn render_made(
        &self,
        up: &[Up],
        new_items: &[Tab],
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let is_up = |thing: &Thing| {
            up.iter().any(|up| {
                up.opens
                    .as_ref()
                    .is_some_and(|tab| is_same_key(&tab.key, &Tab::thing(thing).key))
            })
        };
        let all = &self.side.things;
        let icon_of = |by: &str| self.icon_of_screens(by, cx);
        let made = overview::made(all, &self.side.on_screen, is_up, icon_of);
        let shown_keys: Vec<_> = made
            .things
            .iter()
            .map(|row| row.tab.key.clone())
            .chain(
                up.iter()
                    .filter_map(|up| up.opens.as_ref().map(|t| t.key.clone())),
            )
            .collect();
        let all_has_news = new_items.iter().any(|item| {
            matches!(item.key, Key::Block { .. } | Key::Page(_))
                && !shown_keys.iter().any(|shown| is_same_key(shown, &item.key))
        });
        let live = made.live.into_iter().enumerate();
        let live = live.map(|(at, row)| {
            let is_new = has_new_key(new_items, &row.tab.key);
            self.render_shown(("on-screen", at), row, is_new, cx)
        });
        let mut rows: Vec<_> = live.collect();
        let things = made.things.into_iter().enumerate();
        rows.extend(things.map(|(at, row)| {
            let is_new = has_new_key(new_items, &row.tab.key);
            self.render_shown(("thing", at), row, is_new, cx)
        }));
        if let Some(says) = made.all {
            rows.push(self.render_all(says, all_has_news, cx));
        }
        if all.items.is_empty() && self.side_trouble(cx).is_none() {
            let why = self.newest_things().why_not();
            let why = why.map(|why| ui::quiet(why, cx).px(px(BESIDE_A_ROW)));
            rows.extend(why.map(IntoElement::into_any_element));
        }
        (!rows.is_empty()).then(|| section(ui::label(self.shown_by(cx), cx), rows))
    }

    pub(super) fn render_shown(
        &self,
        id: impl Into<ElementId>,
        row: Row,
        is_new: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let when = row.when(words::ago);
        let Row { tab, about, .. } = row;
        self.render_opens(id, tab, about, when, is_new, cx)
            .into_any_element()
    }

    fn render_all(&self, says: String, is_new: bool, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx);
        line("all-of-them", says.clone(), cx)
            .items_center()
            .h(px(32.))
            .child(ui::icon("list").text_color(look.quiet))
            .child(quietly(says, &look))
            .when(is_new, |row| row.child(ui::dot(look.news).size(px(7.))))
            .child(ui::icon("chevron-right").text_color(look.faint))
            .on_click(cx.listener(|shell, _, window, cx| shell.open_all_things(window, cx)))
            .into_any_element()
    }

    pub(super) fn shown_by(&self, cx: &App) -> String {
        let profiles = &self.hub.read(cx).index.state.profiles;
        let profile = self.profile(cx).and_then(|id| profiles.get(&id));
        overview::shown_by(profile)
    }

    fn render_opens(
        &self,
        id: impl Into<ElementId>,
        tab: Tab,
        more: String,
        when: String,
        is_new: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let look = look(cx);
        line(id, tab.name.clone(), cx)
            .items_center()
            .h(px(32.))
            .child(ui::icon(&tab.icon).text_color(look.quiet))
            .child(name(tab.name.clone()))
            .child(quietly(more, &look))
            .when(is_new, |row| row.child(ui::dot(look.news).size(px(7.))))
            .child(note(when, &look))
            .on_click(
                cx.listener(move |shell, _, window, cx| shell.open_tab(tab.clone(), window, cx)),
            )
    }
}

pub(super) fn has_new_key(new_items: &[Tab], key: &Key) -> bool {
    new_items.iter().any(|item| is_same_key(&item.key, key))
}

fn render_tool(plugin: &Plugin, is_new: bool, cx: &mut Context<Shell>) -> AnyElement {
    let id = plugin.id.clone();
    let key = SharedString::from(format!("tool-{id}"));
    button(
        key,
        icon_or_puzzle(&plugin.icon),
        plugin.name.clone(),
        is_new,
        cx,
    )
    .on_click(cx.listener(move |shell, _, window, cx| {
        shell.open_tool(&id, Value::Null, window, cx);
    }))
    .into_any_element()
}

fn button(
    id: impl Into<ElementId>,
    icon: &str,
    name: String,
    is_new: bool,
    cx: &App,
) -> Stateful<Div> {
    let look = look(cx);
    div()
        .id(id.into())
        .role(Role::Button)
        .named(name.clone())
        .tab_index(0)
        .flex()
        .flex_1()
        .min_w(px(110.))
        .items_center()
        .justify_center()
        .gap(px(7.))
        .h(px(32.))
        .px(px(9.))
        .rounded(px(6.))
        .bg(look.raise)
        .text_size(ui::CONTROL)
        .cursor_pointer()
        .hover(|style| style.bg(look.raise_2))
        .ring(look.focus)
        .child(ui::icon(icon).size(px(14.)).text_color(look.quiet))
        .child(div().min_w_0().truncate().child(name))
        .when(is_new, |button| {
            button.child(ui::dot(look.news).size(px(7.)))
        })
}

fn render_glance(plugin: &Plugin, is_new: bool, cx: &mut Context<Shell>) -> AnyElement {
    let look = look(cx);
    let Glance {
        says,
        counts,
        more,
        failed,
    } = plugin.glance.clone().unwrap_or_default();
    let id = plugin.id.clone();
    line(
        SharedString::from(format!("plugin-{id}")),
        plugin.name.clone(),
        cx,
    )
    .items_center()
    .min_h(px(32.))
    .child(ui::icon(icon_or_puzzle(&plugin.icon)).text_color(look.quiet))
    .child(name(plugin.name.clone()))
    .child(quietly(more, &look))
    .when(failed, |row| row.child(ui::dot(look.failed)))
    .when(!failed && is_new, |row| {
        row.child(ui::dot(look.news).size(px(7.)))
    })
    .child(note(says, &look))
    .children(counts.map(|counts| added_and_removed(counts, &look)))
    .on_click(cx.listener(move |shell, _, window, cx| {
        shell.open_tool(&id, Value::Null, window, cx);
    }))
    .into_any_element()
}

pub(super) fn section(head: impl IntoElement, rows: Vec<AnyElement>) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(head)
        .child(list(rows))
        .into_any_element()
}

fn list(rows: Vec<AnyElement>) -> Div {
    div().flex().flex_col().mx(px(-BESIDE_A_ROW)).children(rows)
}

fn name(name: String) -> Div {
    div()
        .flex_none()
        .max_w(relative(0.6))
        .truncate()
        .font_weight(FontWeight::MEDIUM)
        .child(name)
}

pub(super) fn quietly(words: String, look: &Look) -> Div {
    let words = div().truncate().text_color(look.quiet).child(words);
    div().flex_1().min_w_0().child(words)
}

pub(super) fn note(words: String, look: &Look) -> Div {
    div()
        .flex_none()
        .text_size(px(12.))
        .text_color(look.faint)
        .child(words)
}

pub fn added_and_removed((added, removed): (impl Display, impl Display), look: &Look) -> Div {
    div()
        .flex()
        .flex_none()
        .gap(px(6.))
        .font_family(MONO)
        .text_size(px(12.))
        .child(div().text_color(look.added).child(format!("+{added}")))
        .child(div().text_color(look.removed).child(format!("−{removed}")))
}

fn row(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex()
        .gap(px(12.))
        .px(px(7.))
        .rounded(px(6.))
        .text_size(ui::CONTROL)
        .line_height(px(20.))
}

pub(super) fn line(id: impl Into<ElementId>, name: String, cx: &App) -> Stateful<Div> {
    let look = look(cx);
    row(id)
        .role(Role::Button)
        .named(name)
        .tab_index(0)
        .cursor_pointer()
        .hover(|style| style.bg(look.raise_2))
        .ring(look.focus)
}
