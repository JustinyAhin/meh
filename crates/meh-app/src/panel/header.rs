use crate::{look::look, shell::Shell, ui};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use meh_client::tabs::{Key, is_same_key};
use meh_proto::pr::{PULL_REQUEST_PANEL, drawn::Tone};

impl Shell {
    pub(super) fn render_panel_header(&self, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx);
        let at_home = self.side.tabs.at.is_none() && !self.side.subthreads.open;
        let (icon, name) = if self.side.wide {
            ("minimize-2", "Back to the side")
        } else {
            ("maximize-2", "Fill the window")
        };
        let wide = ui::icon_button("side-wide", icon, name, &self.holes, cx)
            .occlude()
            .on_click(cx.listener(|shell, _, _, cx| {
                shell.side.wide = !shell.side.wide;
                cx.notify();
            }));
        let hide = ui::icon_button(
            "side",
            "panel-right",
            "Hide the side panel",
            &self.holes,
            cx,
        )
        .occlude()
        .on_click(cx.listener(|shell, _, window, cx| shell.close_side(window, cx)));
        let why_old = self
            .side
            .why_old()
            .map(|why| ui::why_old(why, &self.holes, cx).pl(px(6.)));
        if at_home {
            return div()
                .flex()
                .flex_1()
                .min_w_0()
                .items_center()
                .gap(px(4.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(ui::CONTROL)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(look.text)
                        .child("Overview"),
                )
                .children(why_old)
                .child(wide)
                .child(hide)
                .into_any_element();
        }
        let open = self.side.tabs.at.as_ref();
        let has_news = self
            .side_news(cx)
            .iter()
            .any(|tab| !open.is_some_and(|at| is_same_key(at, &tab.key)));
        let back = ui::icon_button("overview", "chevron-left", "Overview", &self.holes, cx)
            .occlude()
            .relative()
            .when(has_news, |back| {
                back.child(
                    ui::dot(look.news)
                        .size(px(7.))
                        .absolute()
                        .top(px(3.))
                        .right(px(2.)),
                )
            })
            .on_click(cx.listener(|shell, _, window, cx| shell.open_overview(window, cx)));
        let (icon, title) = if self.side.subthreads.open {
            let icon = ui::icon("network").size(px(14.)).text_color(look.quiet);
            (Some(icon), "Subthreads".to_owned())
        } else if let Some(tab) = self.side.tabs.current() {
            let pr = self.pull_request_in(&tab.key, cx);
            let called = match &tab.key {
                Key::Tool(id) => self
                    .side
                    .plugin(id)
                    .map_or(tab.name.clone(), |plugin| plugin.name.clone()),
                _ => tab.name.clone(),
            };
            let icon = match pr {
                Some((icon, tone)) => ui::pr(icon, tone, &look).size(px(14.)),
                None => ui::icon(&tab.icon).size(px(14.)).text_color(look.quiet),
            };
            (Some(icon), called)
        } else {
            (None, String::new())
        };
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(4.))
            .child(back)
            .children(icon.map(|icon| {
                div()
                    .w(px(16.))
                    .flex()
                    .flex_none()
                    .justify_center()
                    .mr(px(4.))
                    .child(icon)
            }))
            .child(
                div()
                    .id("panel-title")
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(ui::CONTROL)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(look.text)
                    .tooltip(ui::tip(title.clone(), &self.holes))
                    .child(title),
            )
            .children(why_old)
            .child(wide)
            .child(hide)
            .into_any_element()
    }

    fn pull_request_in(&self, key: &Key, cx: &App) -> Option<(&'static str, Tone)> {
        let all = self.pull_requests(self.side.thread?, cx)?;
        match key {
            Key::Tool(id) if id == PULL_REQUEST_PANEL => Some((all.icon, all.tone)),
            _ => None,
        }
    }
}
