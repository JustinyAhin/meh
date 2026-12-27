use super::{At, GAP, Shell, logo_with_face};
use crate::{
    hub::Status,
    look::{button_ground, look},
    names::Named as _,
    titlebar,
    ui::{self, Ring as _, Weight, shortcut},
    zoom,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use meh_client::sidebar;
use meh_proto::thread::State;

const SIDEBAR_PAD: f32 = 14.;
const SIDEBAR_TRAILING: f32 = 10.;
const HIDDEN_GAP: f32 = 6.;
const ICON_BUTTON: f32 = 28.;
const TAB_HEIGHT: f32 = 30.;
const TAB_RADIUS: f32 = 8.;
const THREAD_TAB_MAX: f32 = 260.;
const PAGE_TAB_MAX: f32 = 180.;
const TAB_MORE: f32 = 22.;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Layout {
    left_pad: f32,
    left_width: Option<f32>,
    left_right_pad: f32,
    show_brand: bool,
    show_search: bool,
    right_pad: f32,
    compact_trouble: bool,
}

#[derive(Clone, Copy)]
struct LayoutInput {
    is_macos: bool,
    is_fullscreen: bool,
    has_window_buttons: bool,
    zoom: f32,
    window_width: f32,
    sidebar_width: f32,
    sidebar_hidden: bool,
    is_narrow: bool,
}

impl Layout {
    fn compute(input: LayoutInput) -> Self {
        let has_lights = input.is_macos && !input.is_fullscreen;
        let left_pad = zoom::room_for_lights_width(has_lights, SIDEBAR_PAD, input.zoom);
        let right_pad = titlebar::room_width(input.has_window_buttons, GAP);
        let left_width = (!input.sidebar_hidden).then(|| {
            let max_left =
                (input.window_width - right_pad - ICON_BUTTON - 4.).max(left_pad + ICON_BUTTON);
            input.sidebar_width.min(max_left)
        });
        Self {
            left_pad,
            left_width,
            left_right_pad: if input.sidebar_hidden {
                HIDDEN_GAP
            } else {
                SIDEBAR_TRAILING
            },
            show_brand: !input.is_macos && !input.sidebar_hidden,
            show_search: !input.sidebar_hidden,
            right_pad,
            compact_trouble: input.is_narrow,
        }
    }

    #[cfg(test)]
    fn sidebar_toggle_x(self) -> f32 {
        self.left_pad
    }

    #[cfg(test)]
    fn tab_x(self) -> f32 {
        self.left_width
            .unwrap_or(self.left_pad + ICON_BUTTON + self.left_right_pad)
    }

    #[cfg(test)]
    fn side_toggle_right_x(self, window_width: f32) -> f32 {
        window_width - self.right_pad
    }
}

fn open_tab(
    icon: Option<&'static str>,
    title: String,
    max_width: f32,
    action: Option<AnyElement>,
    holes: &ui::Holes,
    cx: &App,
) -> Stateful<Div> {
    let look = look(cx);
    let fill = if look.dark { look.raise } else { look.raise_2 };
    div()
        .id("open-tab")
        .flex()
        .flex_shrink(1.)
        .min_w_0()
        .max_w(px(max_width))
        .h(px(TAB_HEIGHT))
        .px(px(9.))
        .gap(px(7.))
        .items_center()
        .rounded(px(TAB_RADIUS))
        .bg(fill)
        .text_size(px(13.))
        .text_color(look.text)
        .tooltip(ui::tip(title.clone(), holes))
        .children(icon.map(|name| {
            ui::icon(name)
                .size(px(14.))
                .text_color(look.quiet)
                .flex_none()
        }))
        .child(div().min_w_0().truncate().child(title))
        .children(action.map(|action| div().flex_none().mr(px(-3.)).child(action)))
}

impl Shell {
    pub(super) fn render_top_row(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx);
        let widths = self.widths(window);
        let hidden = self.is_sidebar_hidden(window);
        let layout = Layout::compute(LayoutInput {
            is_macos: cfg!(target_os = "macos"),
            is_fullscreen: window.is_fullscreen(),
            has_window_buttons: titlebar::is_ours(window),
            zoom: zoom::zoom(cx),
            window_width: f32::from(window.viewport_size().width),
            sidebar_width: widths.sidebar(),
            sidebar_hidden: hidden,
            is_narrow: widths.is_narrow(),
        });
        let hub = self.hub.read(cx);
        let refused = matches!(
            hub.status,
            Status::Refused(_) | Status::Suspended | Status::TooOld
        );
        let is_asleep = hub.trouble_line().is_some();
        let show_content = !refused && !self.shows_trouble;
        let thread = match self.at {
            At::Thread(thread) if show_content => Some(thread),
            _ => None,
        };
        let page = show_content.then(|| self.page_tab(cx)).flatten();
        let index = &hub.index;
        let thread_title = thread
            .and_then(|id| index.threads.get(&id))
            .map(|listed| listed.summary.title.clone());
        let unread = || {
            let unread = sidebar::unread(index);
            let others = unread.iter().filter(|it| Some(**it) != thread).count();
            (others > 0).then(|| (State::Unread, format!("{others} unread")))
        };
        let waits = sidebar::need_you(index, thread)
            .map(|words| (State::NeedsYou, words))
            .or_else(unread)
            .filter(|_| hidden);
        let waits = waits.map(|(state, words)| {
            ui::button("waiting", words, Weight::Quiet, cx)
                .occlude()
                .flex_row_reverse()
                .text_color(look.quiet)
                .child(ui::mark(state, false, &look, cx))
                .on_click(cx.listener(|shell, _, window, cx| shell.next_waiting(window, cx)))
        });
        let tab = if let (Some(thread), Some(title)) = (thread, thread_title) {
            let more = ui::more("open-thread", &self.spots, &self.holes, cx)
                .size(px(TAB_MORE))
                .occlude()
                .on_click(cx.listener(move |shell, _, window, cx| {
                    let at = shell.spots.menu_from_the_left("open-thread");
                    shell.show_thread_menu(thread, at, window, cx);
                }))
                .into_any_element();
            Some(open_tab(
                None,
                title,
                THREAD_TAB_MAX,
                Some(more),
                &self.holes,
                cx,
            ))
        } else {
            page.as_ref().map(|(icon, name)| {
                open_tab(
                    Some(*icon),
                    name.clone(),
                    PAGE_TAB_MAX,
                    None,
                    &self.holes,
                    cx,
                )
            })
        };
        let why_old = page
            .as_ref()
            .and_then(|_| self.why_page_is_old())
            .map(|why| ui::why_old(why, &self.holes, cx).pl(px(4.)));
        let picks = match page {
            Some(_) => self.render_picks_on_top(self.at, cx),
            None => vec![],
        };
        let back_to_threads = self.at.page().filter(|_| hidden).map(|_| {
            ui::button("threads-again", "Back to threads", Weight::Quiet, cx)
                .occlude()
                .text_color(look.quiet)
                .on_click(cx.listener(|shell, _, window, cx| shell.leave_settings(window, cx)))
        });
        let trouble = hidden
            .then(|| self.render_top_trouble(layout.compact_trouble, cx))
            .flatten();
        let side_toggle = self.render_side_toggle(cx);
        let jump = format!("Jump to anything, {}", shortcut("K"));
        let left = div()
            .flex()
            .flex_none()
            .items_center()
            .h_full()
            .when_some(layout.left_width, |row, width| row.w(px(width)))
            .pl(px(layout.left_pad))
            .pr(px(layout.left_right_pad))
            .child(self.render_sidebar_toggle(window, cx))
            .when(layout.show_brand, |row| {
                row.child(div().pl(px(8.)).child(logo_with_face(is_asleep, cx)))
            })
            .when(layout.show_search, |row| {
                row.child(div().flex_1()).child(
                    ui::icon_button("jump", "search", jump, &self.holes, cx)
                        .occlude()
                        .on_click(cx.listener(|shell, _, window, cx| shell.show_jump(window, cx))),
                )
            });
        let right = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(4.))
            .pr(px(layout.right_pad))
            .children(back_to_threads)
            .children(tab)
            .children(why_old)
            .children(picks)
            .child(div().flex_1().min_w(px(8.)))
            .children(waits)
            .children(trouble)
            .children(side_toggle);
        div()
            .id("top-row")
            .flex()
            .flex_none()
            .items_center()
            .w_full()
            .h(px(titlebar::HEADER))
            .child(left)
            .child(right)
            .into_any_element()
    }

    fn render_top_trouble(&self, compact: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let status = self.connection_status(cx)?;
        let right = if compact {
            status.unsent
        } else {
            status.unsent.or(status.since)
        };
        let look = look(cx);
        let icon_color = if status.is_warning {
            look.needs_you
        } else {
            look.failed
        };
        let words = SharedString::from(status.words);
        let tip = words.clone();
        let line = div()
            .id("trouble")
            .role(Role::Button)
            .named(words.clone())
            .tab_index(0)
            .occlude()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(7.))
            .h(px(ICON_BUTTON))
            .px(px(8.))
            .rounded(px(6.))
            .cursor_pointer()
            .hover(move |style| style.bg(button_ground(&look)))
            .ring(look.focus)
            .when(compact, |button| button.tooltip(ui::tip(tip, &self.holes)))
            .child(
                ui::icon(status.icon)
                    .size(px(15.))
                    .text_color(icon_color)
                    .flex_none(),
            )
            .when(!compact, |button| {
                button.child(div().text_size(px(13.)).text_color(look.text).child(words))
            })
            .when_some(right, |button, right| {
                button.child(
                    div()
                        .text_size(px(12.))
                        .text_color(look.quiet)
                        .font_features(ui::even_digits())
                        .child(right),
                )
            })
            .on_click(cx.listener(|shell, _, window, cx| shell.show_trouble(window, cx)));
        Some(line.into_any_element())
    }
}

pub(crate) struct ConnectionStatus {
    pub icon: &'static str,
    pub is_warning: bool,
    pub words: String,
    pub unsent: Option<String>,
    pub since: Option<String>,
}

impl Shell {
    pub(crate) fn connection_status(&self, cx: &App) -> Option<ConnectionStatus> {
        let hub = self.hub.read(cx);
        let trouble = hub.trouble_line()?;
        if self.at == At::Nothing && !matches!(hub.status, Status::TooOld) {
            return None;
        }
        let waiting = hub.board.waiting();
        let unsent = (waiting > 0).then(|| format!("{waiting} unsent"));
        let since = self.trouble_since(cx);
        Some(ConnectionStatus {
            icon: trouble.icon,
            is_warning: trouble.is_warning,
            words: trouble.words,
            unsent,
            since,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn sidebar_toggle_never_moves_when_toggled_on_any_platform() {
        for (is_macos, is_fullscreen, has_buttons, zoom) in [
            (true, false, false, 1.0),
            (true, false, false, 2.0),
            (true, true, false, 1.0),
            (false, false, true, 1.0),
            (false, false, false, 1.0),
        ] {
            let shown = Layout::compute(LayoutInput {
                is_macos,
                is_fullscreen,
                has_window_buttons: has_buttons,
                zoom,
                window_width: 1200.,
                sidebar_width: 280.,
                sidebar_hidden: false,
                is_narrow: false,
            });
            let hidden = Layout::compute(LayoutInput {
                is_macos,
                is_fullscreen,
                has_window_buttons: has_buttons,
                zoom,
                window_width: 1200.,
                sidebar_width: 280.,
                sidebar_hidden: true,
                is_narrow: false,
            });
            assert_eq!(shown.sidebar_toggle_x(), hidden.sidebar_toggle_x());
            assert_eq!(shown.tab_x(), 280.);
            assert!(hidden.tab_x() > hidden.sidebar_toggle_x() + ICON_BUTTON);
            assert!(shown.show_search);
            assert!(!hidden.show_search);
            assert_eq!(shown.show_brand, !is_macos);
            assert!(!hidden.show_brand);
        }
    }

    #[test]
    fn windows_reserves_room_for_window_buttons_and_keeps_side_toggle_steady() {
        let windows = Layout::compute(LayoutInput {
            is_macos: false,
            is_fullscreen: false,
            has_window_buttons: true,
            zoom: 1.0,
            window_width: 1200.,
            sidebar_width: 280.,
            sidebar_hidden: false,
            is_narrow: false,
        });
        let mac = Layout::compute(LayoutInput {
            is_macos: true,
            is_fullscreen: false,
            has_window_buttons: false,
            zoom: 1.0,
            window_width: 1200.,
            sidebar_width: 280.,
            sidebar_hidden: false,
            is_narrow: false,
        });
        assert!(windows.right_pad > mac.right_pad);
        assert_eq!(
            windows.side_toggle_right_x(1200.),
            1200. - windows.right_pad
        );
        assert_eq!(windows.right_pad, 115.);
        assert_eq!(mac.right_pad, GAP);
    }

    #[test]
    fn side_toggle_still_fits_at_max_zoom_with_sidebar_open_on_windows() {
        let cramped = Layout::compute(LayoutInput {
            is_macos: false,
            is_fullscreen: false,
            has_window_buttons: true,
            zoom: 2.0,
            window_width: 280.,
            sidebar_width: 240.,
            sidebar_hidden: false,
            is_narrow: true,
        });
        let left_width = cramped.left_width.unwrap();
        assert!(left_width + ICON_BUTTON + cramped.right_pad <= 280.);
    }

    #[test]
    fn narrow_window_compacts_connection_status() {
        let wide = Layout::compute(LayoutInput {
            is_macos: false,
            is_fullscreen: false,
            has_window_buttons: true,
            zoom: 1.0,
            window_width: 1200.,
            sidebar_width: 280.,
            sidebar_hidden: true,
            is_narrow: false,
        });
        let narrow = Layout::compute(LayoutInput {
            is_macos: false,
            is_fullscreen: false,
            has_window_buttons: true,
            zoom: 1.0,
            window_width: 600.,
            sidebar_width: 280.,
            sidebar_hidden: true,
            is_narrow: true,
        });
        assert!(!wide.compact_trouble);
        assert!(narrow.compact_trouble);
    }
}
