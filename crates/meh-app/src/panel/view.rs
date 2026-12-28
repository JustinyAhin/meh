use super::{
    code, numbers, pick,
    surface::{ShellViewHost, ViewHost},
    typed::{self, Typed},
};
use crate::{
    look::{Look, look},
    names::{self, Named as _},
    rows::{self, group, panel},
    shell::Shell,
    ui::{self, Ring as _, Weight, mono},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{component::input::InputState, *};
use meh_client::{
    views::{Leads, Pick, To, leads_to},
    words,
};
use meh_link::find;
use meh_proto::{
    thread::State,
    ui::{Button, Does, Icon, Row, Tone, View},
};

pub(crate) fn render_view<H: ViewHost>(
    host: &mut H,
    view: &View,
    key: String,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let look = look(cx);
    let card_look = if host.on_panel_ground() {
        look.on_panel()
    } else {
        look
    };
    match view {
        View::Column { children } => {
            let children = render_each(host, children, &key, window, cx);
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .children(children)
                .into_any_element()
        }
        View::Heading { text } => ui::label(text.clone(), cx).pt(px(6.)).into_any_element(),
        View::Text { text } => div()
            .text_size(ui::CONTROL)
            .line_height(relative(1.5))
            .child(text.clone())
            .into_any_element(),
        View::Markdown { text } => markdown_with(text, &key, host.on_open_link_url(), cx),
        View::Quiet { text } => ui::quiet(text.clone(), cx)
            .line_height(relative(1.5))
            .into_any_element(),
        View::Facts { rows, code } => div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .text_size(ui::CONTROL)
            .children(rows.iter().map(|(name, value)| {
                let value = if code.contains(name) {
                    mono(value.clone())
                } else {
                    div().child(value.clone())
                };
                div()
                    .flex()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_none()
                            .w(px(64.))
                            .text_color(look.quiet)
                            .child(name.clone()),
                    )
                    .child(value.flex_1().min_w_0())
            }))
            .into_any_element(),
        View::Rows { rows, find } => {
            let field = find
                .as_ref()
                .map(|find| find_field(host, &key, find, window, cx));
            let words = field
                .as_ref()
                .map(|field| field.read(cx).value())
                .unwrap_or_default();
            let found = rows.iter().enumerate();
            let found = found.filter(|(_, row)| has_words(row, &words));
            let keyed = found.map(|(at, row)| (row, format!("{key}.{at}")));
            let is_told = |row: &Row| !row.trend.is_empty() || !row.says.is_empty();
            let found: Vec<_> = match rows.iter().any(is_told) {
                true => {
                    let hub = host.hub();
                    let index = &hub.read(cx).index;
                    let opens = rows.iter().any(|row| leads_to(index, row).to.is_some());
                    let rows: Vec<_> = keyed
                        .map(|(row, key)| render_told_row(host, row, &key, opens, cx))
                        .collect();
                    (!rows.is_empty())
                        .then(|| group(rows))
                        .into_iter()
                        .collect()
                }
                false => keyed
                    .map(|(row, key)| render_view_row(host, row, key, cx))
                    .collect(),
            };
            let none = found.is_empty() && !words.is_empty();
            div()
                .flex()
                .flex_col()
                .children(field.zip(find.clone()).map(|(field, name)| {
                    let input = ui::input(&field).cleanable().aria_label(name.clone());
                    div().pb(px(8.)).child(names::field(name, input))
                }))
                .children(found)
                .when(none, |rows| rows.child(ui::quiet("Nothing matches.", cx)))
                .into_any_element()
        }
        View::Diff { path, text } => {
            if let Some(diff) = host.render_panel_diff(path, text, &key, cx) {
                return diff;
            }
            let holes = host.holes();
            code::diff(
                code::StandaloneDiff {
                    path,
                    text,
                    key: &key,
                    wrap: true,
                    limit: code::INITIAL_LINES,
                    on_toggle_wrap: Box::new(|_, _, _| {}),
                    on_open_file: None,
                    on_show_more: Box::new(|_, _, _| {}),
                    holes: &holes,
                },
                &card_look,
            )
        }
        View::Code {
            path, text, line, ..
        } => {
            let line = line.map(|line| (line, host.code_highlight(path, line)));
            let name = path.rsplit('/').next();
            let is_said_above = host.trail_last_label() == name && name.is_some();
            let path = (!is_said_above).then_some(path.as_str());
            code::code(path, text, line, &key, &card_look)
        }
        View::Buttons { buttons } => div()
            .flex()
            .flex_wrap()
            .gap(px(8.))
            .children(buttons.iter().enumerate().map(|(at, button)| {
                let key = format!("{key}.{at}");
                match Typed::asked_by(button) {
                    Some(typed) => {
                        typed::render_typed(host, typed, &key, window, cx).into_any_element()
                    }
                    None => render_view_button(host, button, key, cx).into_any_element(),
                }
            }))
            .into_any_element(),
        View::Input {
            placeholder,
            button,
            action,
        } => {
            let typed = Typed::comment(placeholder, button, action);
            typed::render_typed(host, typed, &key, window, cx).into_any_element()
        }
        View::Pick { .. } => {
            let pick = Pick::of(view).map(|pick| pick::render_pick(host, pick, key, cx));
            group(pick)
        }
        View::Bars {
            label,
            values,
            first,
            last,
        } => {
            let say = |at: usize| words::tokens(values[at].max(0.) as u64);
            let holes = host.holes();
            numbers::bars(label, values, [first, last], say, &holes, cx)
        }
        View::Meter { label, percent } => {
            numbers::meter(format!("{}.{key}", host.meter_scope()), label, *percent, cx)
        }
        View::Shares { shares } => numbers::shares(shares, card_look.panel, cx),
        View::Stats { stats } => numbers::stats(stats, card_look.panel, cx),
        View::Chart {
            label,
            labels,
            series,
            markers,
            unit,
        } => {
            let holes = host.holes();
            numbers::chart(
                label,
                labels,
                series,
                markers,
                *unit,
                &key,
                card_look.panel,
                &holes,
                cx,
            )
        }
        View::Table { head, rows } => numbers::table(head, rows, card_look.panel, cx),
        View::Nothing {
            title,
            text,
            button,
        } => nothing(title, text, cx)
            .children(button.as_ref().map(|button| {
                let key = format!("{key}.button");
                div()
                    .pt(px(8.))
                    .child(render_view_button(host, button, key, cx))
            }))
            .into_any_element(),
        View::Page { .. } => ui::quiet("Nothing is running.", cx).into_any_element(),
        View::Terminal { .. } | View::PullRequest(_) | View::PullRequests { .. } => {
            div().into_any_element()
        }
        View::File { path } => host.render_file(path, cx),
        View::Graph { .. } | View::Html(_) | View::Unknown => {
            ui::quiet("Update meh to see this.", cx).into_any_element()
        }
    }
}

pub(crate) fn find_field<H: ViewHost>(
    host: &mut H,
    key: &str,
    placeholder: &str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<InputState> {
    let key = format!("find-{key}");
    if let Some(field) = host.inputs_in_view().get(&key) {
        return field.clone();
    }
    let placeholder = placeholder.to_owned();
    let field = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
    host.subscribe_input_change(&field, window, cx);
    host.inputs_in_view().insert(key, field.clone());
    field
}

pub(crate) fn render_view_button<H: ViewHost>(
    host: &H,
    button: &Button,
    key: String,
    cx: &App,
) -> Stateful<Div> {
    let weight = if button.primary {
        Weight::Main
    } else {
        Weight::Plain
    };
    let clicked = host.view_now();
    let waits = host.waits_in_view(cx);
    let click = match &button.does {
        Does::Link(url) => host.on_open_link(url.clone()),
        Does::Prompt(prompt) => host.on_open_prompt(prompt.clone()),
        Does::Action(action) => host.on_act(
            action.clone(),
            button.confirm.clone(),
            button.label.clone(),
            clicked,
        ),
    };
    ui::button(
        SharedString::from(format!("does-{key}")),
        button.label.clone(),
        weight,
        cx,
    )
    .max_w_full()
    .children(names::room(button.label.clone().into()))
    .when(waits, |button| button.opacity(0.6))
    .on_click(move |event, window, cx| click(event, window, cx))
}

fn render_as_a_row<H: ViewHost>(
    host: &mut H,
    view: &View,
    key: &str,
    window: &mut Window,
    cx: &mut App,
) -> Option<Stateful<Div>> {
    if let Some(pick) = Pick::of(view) {
        return Some(pick::render_pick(host, pick, key.to_owned(), cx));
    }
    let View::Buttons { buttons } = view else {
        return None;
    };
    let asks = matches!(&buttons[..], [Button { ask: Some(_), .. }]);
    asks.then(|| {
        let its = render_view(host, view, key.to_owned(), window, cx);
        let ground = if host.on_panel_ground() {
            look(cx).ink
        } else {
            look(cx).panel
        };
        row_of(its, key, ground, cx)
    })
}

fn render_each<H: ViewHost>(
    host: &mut H,
    children: &[View],
    key: &str,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let mut parts = vec![];
    let mut rows = vec![];
    for (at, child) in children.iter().enumerate() {
        let key = format!("{key}.{at}");
        if let Some(row) = render_as_a_row(host, child, &key, window, cx) {
            rows.push(row);
            continue;
        }
        if !rows.is_empty() {
            parts.push(group(std::mem::take(&mut rows)));
        }
        parts.push(render_view(host, child, key, window, cx));
    }
    parts.extend((!rows.is_empty()).then(|| group(rows)));
    parts
}

fn render_mark((state, moves): (State, bool), cx: &App) -> AnyElement {
    let place = div().flex().flex_none().justify_center().w(ui::MARK);
    let mark = ui::mark(state, moves, &look(cx), cx);
    place.child(mark).into_any_element()
}

fn follow<H: ViewHost>(host: &H, to: To) -> rows::Open {
    let clicked = host.view_now();
    host.on_open(to, clicked)
}

fn tone_dot(tone: Option<Tone>, look: &Look) -> Option<Div> {
    let tone = tone.filter(|tone| *tone != Tone::Unknown)?;
    Some(ui::dot(numbers::tone_colour(tone, look)).size(px(6.)))
}

fn render_told_row<H: ViewHost>(
    host: &H,
    row: &Row,
    key: &str,
    others_open: bool,
    cx: &App,
) -> Stateful<Div> {
    let look = look(cx);
    let hub = host.hub();
    let Leads { title, mark, to } = leads_to(&hub.read(cx).index, row);
    let state = mark.map(|mark| render_mark(mark, cx));
    let icon = row.icon.filter(|_| row.thread.is_none());
    let icon = icon.map(|icon| icon_of(icon, &look));
    let dot = tone_dot(row.tone, &look);
    let buttons =
        (!row.buttons.is_empty()).then(|| {
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.))
                .children(row.buttons.iter().enumerate().map(|(at, button)| {
                    render_view_button(host, button, format!("{key}.b{at}"), cx)
                }))
        });
    let holes = host.holes();
    let trend = (!row.trend.is_empty()).then(|| numbers::trend(&row.trend, key, &holes, cx));
    let says = (!row.says.is_empty()).then(|| numbers::number(row.says.clone()).flex_none());
    let mut its = rows::Row::new(title)
        .detail(row.detail.clone())
        .below(
            row.body
                .clone()
                .map(|body| ui::quiet(body, cx).into_any_element()),
        )
        .show_some(state)
        .show_some(trend)
        .show_some(says)
        .a_thing()
        .others_open(others_open);
    if let Some(buttons) = buttons {
        its = its.control(buttons);
    }
    its = match (icon, dot) {
        (Some(icon), dot) => its.lead(icon).beside(dot),
        (None, Some(dot)) => its.lead(dot),
        (None, None) => its,
    };
    match to {
        Some(to) => {
            let open = follow(host, to);
            its.opens(SharedString::from(format!("row-{key}")), open)
        }
        None => its,
    }
    .render(cx)
    .when(host.on_panel_ground(), |row| row.bg(look.ink))
}

fn buttons_of_row<H: ViewHost>(host: &H, row: &Row, key: &str, cx: &App) -> Option<Div> {
    (!row.buttons.is_empty()).then(|| {
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .pt(px(4.))
            .pb(px(8.))
            .children(
                row.buttons.iter().enumerate().map(|(at, button)| {
                    render_view_button(host, button, format!("{key}.b{at}"), cx)
                }),
            )
    })
}

fn render_view_row<H: ViewHost>(host: &H, row: &Row, key: String, cx: &App) -> AnyElement {
    let look = look(cx);
    let hub = host.hub();
    let Leads {
        title: name,
        mark,
        to,
    } = leads_to(&hub.read(cx).index, row);
    let mark = mark.map(|mark| render_mark(mark, cx));
    let icon = row.icon.filter(|_| row.thread.is_none());
    let icon = mark.or_else(|| icon.map(|icon| icon_of(icon, &look)));
    let dot = tone_dot(row.tone, &look);
    let title = if row.mono {
        mono(name.clone())
    } else {
        div().text_size(ui::CONTROL).child(name.clone())
    };
    let title = title.children(names::room(name.clone().into()));
    let is_a_place = row.mono && !row.detail.is_empty();
    let head = div()
        .flex()
        .items_center()
        .gap(px(8.))
        .min_h(px(28.))
        .children(icon)
        .children(dot)
        .child(match is_a_place {
            true => title.flex_none().max_w(relative(0.6)).truncate(),
            false => title.flex_1().min_w_0().truncate(),
        })
        .when(!row.detail.is_empty(), |head| {
            head.child(
                div()
                    .map(|detail| match is_a_place {
                        true => detail.flex_1().min_w_0().text_right().truncate(),
                        false => detail.flex_none().max_w(relative(0.5)).truncate(),
                    })
                    .text_color(look.faint)
                    .text_size(px(12.))
                    .child(row.detail.clone()),
            )
        })
        .when_some(row.counts, |head, (added, removed)| {
            head.child(
                div()
                    .flex()
                    .flex_none()
                    .gap(px(6.))
                    .font_family(crate::look::MONO)
                    .text_size(px(12.))
                    .child(div().text_color(look.added).child(format!("+{added}")))
                    .child(div().text_color(look.removed).child(format!("−{removed}"))),
            )
        });
    let buttons = buttons_of_row(host, row, &key, cx);
    let body = row.body.clone().map(|body| {
        div()
            .pb(px(6.))
            .pl(px(22.))
            .text_size(ui::CONTROL)
            .text_color(look.quiet)
            .line_height(relative(1.5))
            .child(body)
    });
    let is_marked = host.is_marked(row.open.as_ref());
    let into_view = is_marked.then(|| host.brings_marked_into_view());
    let line = div()
        .id(SharedString::from(format!("row-{key}")))
        .relative()
        .when(is_marked, |line| line.bg(look.raise_2))
        .children(into_view.flatten())
        .pl(px(row.indent as f32 * 16.))
        .rounded(px(6.))
        .child(head)
        .children(body)
        .children(buttons);
    match to {
        Some(to) => line
            .role(Role::Button)
            .named(name)
            .tab_index(0)
            .mx(px(-8.))
            .px(px(7.))
            .cursor_pointer()
            .hover(|style| style.bg(look.raise_2))
            .ring(look.focus)
            .on_click(follow(host, to))
            .into_any_element(),
        None => line.into_any_element(),
    }
}

impl Shell {
    pub fn render_view(
        &mut self,
        view: &View,
        key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entity = cx.entity();
        let mut host = ShellViewHost::new(self, entity);
        render_view(&mut host, view, key, window, cx)
    }

    pub fn render_view_in_rows(
        &mut self,
        view: &View,
        key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<Div>> {
        let entity = cx.entity();
        let mut host = ShellViewHost::new(self, entity);
        render_view_in_rows(&mut host, view, key, window, cx)
    }
}

fn render_view_in_rows<H: ViewHost>(
    host: &mut H,
    view: &View,
    key: String,
    window: &mut Window,
    cx: &mut App,
) -> Vec<Stateful<Div>> {
    if let View::Column { children } = view {
        let children = children.iter().enumerate();
        let rows = children.flat_map(|(at, child)| {
            render_view_in_rows(host, child, format!("{key}.{at}"), window, cx)
        });
        return rows.collect();
    }
    if let Some(row) = render_as_a_row(host, view, &key, window, cx) {
        return vec![row];
    }
    let its = render_view(host, view, key.clone(), window, cx);
    let ground = if host.on_panel_ground() {
        look(cx).ink
    } else {
        look(cx).panel
    };
    vec![row_of(its, &key, ground, cx)]
}

fn icon_of(icon: Icon, look: &Look) -> AnyElement {
    let (name, colour) = match icon {
        Icon::Folder => ("folder", look.quiet),
        Icon::File => ("file", look.faint),
        Icon::Passed => ("check", look.quiet),
        Icon::Failed => ("x", look.failed),
        Icon::Running => ("loader-circle", look.quiet),
        Icon::Skipped => ("minus", look.faint),
        Icon::Person => ("user", look.quiet),
        Icon::Unknown => ("puzzle", look.faint),
    };
    let icon = ui::icon(name).size(px(14.)).text_color(colour);
    icon.into_any_element()
}

fn has_words(row: &Row, words: &str) -> bool {
    let text = format!("{} {}", row.title, row.detail);
    find::score(words, &text, "").is_some()
}

fn row_of(its: AnyElement, key: &str, ground: Rgba, cx: &App) -> Stateful<Div> {
    let id = SharedString::from(format!("row-{key}"));
    let its = div().flex_1().min_w_0().child(its);
    panel(cx).bg(ground).min_h(px(52.)).id(id).child(its)
}

pub(crate) fn nothing(title: &str, text: &str, cx: &App) -> Div {
    div()
        .pt(px(48.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_center()
                .child(title.to_owned()),
        )
        .children((!text.is_empty()).then(|| ui::quiet(text.to_owned(), cx).text_center()))
}

pub(crate) fn markdown_with(
    text: &str,
    key: &str,
    follow: impl Fn(&str, &mut Window, &mut App) + Send + Sync + 'static,
    cx: &App,
) -> AnyElement {
    let id = SharedString::from(format!("text-{key}"));
    let under_code = Some(look(cx).raise_2);
    ui::markdown(id, text.to_owned(), |_| ui::CONTROL, under_code, cx, follow)
}
