use super::{At, GAP, Shell, logo_with_face};
use crate::{
    hub::Status,
    look::{button_ground, look},
    names::Named as _,
    over::{Line as MenuLine, Sits},
    tab_drag::{DragFrom, DropTarget},
    titlebar,
    ui::{self, Ring as _, Weight, shortcut},
    zoom,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use meh_client::{
    sidebar,
    tabs::{Key, Tab, is_same_key, layout_tabs},
};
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
const TAB_CLOSE: f32 = 20.;
const TAB_GAP: f32 = 4.;
const MORE_BUTTON_WIDTH: f32 = 76.;
const DRAG_RESERVE: f32 = 48.;
const CHAR_WIDTH: f32 = 7.4;
const SLOT_WIDTH: f32 = 112.;
const DIMMED_OPACITY: f32 = 0.45;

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

    fn left_used(self) -> f32 {
        self.left_width
            .unwrap_or(self.left_pad + ICON_BUTTON + self.left_right_pad)
    }

    #[cfg(test)]
    fn sidebar_toggle_x(self) -> f32 {
        self.left_pad
    }

    #[cfg(test)]
    fn tab_x(self) -> f32 {
        self.left_used()
    }

    #[cfg(test)]
    fn side_toggle_right_x(self, window_width: f32) -> f32 {
        window_width - self.right_pad
    }
}

fn estimate_thread_tab_width(title: &str) -> f32 {
    (18. + title.chars().count() as f32 * CHAR_WIDTH + 28.).clamp(80., THREAD_TAB_MAX)
}

fn estimate_item_tab_width(title: &str) -> f32 {
    (18. + 14. + 6. + title.chars().count() as f32 * CHAR_WIDTH + 24.).clamp(72., PAGE_TAB_MAX)
}

struct TabShell {
    active: bool,
    max_width: f32,
    leading: Option<AnyElement>,
    title: String,
    trailing: Option<AnyElement>,
}

struct ItemTab<'a> {
    idx: usize,
    tab: &'a Tab,
    title: String,
    active: bool,
    dimmed: bool,
}

fn render_tab_slot(cx: &App) -> AnyElement {
    let look = look(cx);
    div()
        .id("tab-drop-slot")
        .flex_none()
        .w(px(SLOT_WIDTH))
        .h(px(TAB_HEIGHT))
        .rounded(px(TAB_RADIUS))
        .bg(look.raise_2)
        .into_any_element()
}

fn tab_shell(
    id: impl Into<ElementId>,
    spec: TabShell,
    holes: &ui::Holes,
    cx: &App,
) -> Stateful<Div> {
    let TabShell {
        active,
        max_width,
        leading,
        title,
        trailing,
    } = spec;
    let look = look(cx);
    let hover_bg = button_ground(&look);
    div()
        .id(id.into())
        .flex()
        .flex_shrink(1.)
        .min_w_0()
        .max_w(px(max_width))
        .h(px(TAB_HEIGHT))
        .px(px(9.))
        .gap(px(7.))
        .items_center()
        .rounded(px(TAB_RADIUS))
        .when(active, |tab| tab.bg(look.ink).text_color(look.text))
        .when(!active, |tab| {
            tab.text_color(look.quiet)
                .cursor_pointer()
                .hover(move |style| style.bg(hover_bg))
        })
        .text_size(px(13.))
        .tooltip(ui::tip(title.clone(), holes))
        .children(leading.map(|leading| div().flex().flex_none().items_center().child(leading)))
        .child(div().min_w_0().truncate().child(title))
        .children(trailing.map(|trailing| div().flex_none().mr(px(-3.)).child(trailing)))
}

impl Shell {
    pub(super) fn render_top_row(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let look = look(cx);
        let widths = self.widths(window);
        let hidden = self.is_sidebar_hidden(window);
        let window_width = f32::from(window.viewport_size().width);
        let layout = Layout::compute(LayoutInput {
            is_macos: cfg!(target_os = "macos"),
            is_fullscreen: window.is_fullscreen(),
            has_window_buttons: titlebar::is_ours(window),
            zoom: zoom::zoom(cx),
            window_width,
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
        let listed = thread.and_then(|id| index.threads.get(&id));
        let thread_title = listed.map(|listed| listed.summary.title.clone());
        let thread_mark = thread.zip(listed).and_then(|(id, listed)| {
            let state = self.showing.state(id, listed);
            (state != State::Quiet).then_some((state, listed.status.moves()))
        });
        let unread = || {
            let unread = sidebar::unread(index);
            let others = unread.iter().filter(|it| Some(**it) != thread).count();
            (others > 0).then(|| (State::Unread, format!("{others} unread")))
        };
        let waits_info = sidebar::need_you(index, thread)
            .map(|words| (State::NeedsYou, words))
            .or_else(unread)
            .filter(|_| hidden);
        let waits_width = waits_info
            .as_ref()
            .map_or(0., |(_, words)| 28. + words.len() as f32 * 7. + TAB_GAP);
        let waits = waits_info.map(|(state, words)| {
            ui::button("waiting", words, Weight::Quiet, cx)
                .occlude()
                .flex_row_reverse()
                .text_color(look.quiet)
                .child(ui::mark(state, false, &look, cx))
                .on_click(cx.listener(|shell, _, window, cx| shell.next_waiting(window, cx)))
        });
        let trouble_status = hidden.then(|| self.connection_status(cx)).flatten();
        let trouble_width = trouble_status.as_ref().map_or(0., |status| {
            let text_w = if layout.compact_trouble {
                status.unsent.as_ref().map_or(0., |u| u.len() as f32 * 7.)
            } else {
                status.words.len() as f32 * 7.5
                    + status
                        .unsent
                        .as_ref()
                        .or(status.since.as_ref())
                        .map_or(0., |r| 10. + r.len() as f32 * 7.)
            };
            34. + text_w + TAB_GAP
        });
        let trouble = hidden
            .then(|| self.render_top_trouble(layout.compact_trouble, cx))
            .flatten();
        let side_toggle = self.render_side_toggle(cx);
        let side_toggle_width = if side_toggle.is_some() {
            ICON_BUTTON + TAB_GAP
        } else {
            0.
        };
        let right_reserved = layout.right_pad + waits_width + trouble_width + side_toggle_width;
        let tabs_available = (window_width - layout.left_used() - right_reserved).max(0.);
        let tabs: Vec<AnyElement> = if let (Some(thread), Some(title)) = (thread, thread_title) {
            self.render_thread_tabs(thread, title, thread_mark, tabs_available, window, cx)
        } else if let Some((icon, name)) = page.as_ref() {
            let leading = ui::icon(icon)
                .size(px(14.))
                .text_color(look.quiet)
                .into_any_element();
            vec![
                tab_shell(
                    "open-tab",
                    TabShell {
                        active: true,
                        max_width: PAGE_TAB_MAX,
                        leading: Some(leading),
                        title: name.clone(),
                        trailing: None,
                    },
                    &self.holes,
                    cx,
                )
                .into_any_element(),
            ]
        } else {
            vec![]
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
        let min_drag = if self.side.tabs.main.is_empty() {
            px(8.)
        } else {
            px(24.)
        };
        let row_bounds = self.tab_drag_row.clone();
        let right = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .items_center()
            .gap(px(TAB_GAP))
            .pr(px(layout.right_pad))
            .child(
                canvas(
                    move |bounds, _, _| row_bounds.set(Some(bounds)),
                    |_, (), _, _| {},
                )
                .absolute()
                .inset_0(),
            )
            .children(back_to_threads)
            .children(tabs)
            .children(why_old)
            .children(picks)
            .child(div().flex_1().min_w(min_drag))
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

    fn render_thread_tabs(
        &self,
        thread: meh_proto::id::ThreadId,
        title: String,
        thread_mark: Option<(State, bool)>,
        available: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let look = look(cx);
        let thread_active = self.side.tabs.main_at.is_none();
        let leading = (!thread_active)
            .then_some(thread_mark)
            .flatten()
            .map(|(state, is_working)| ui::mark(state, is_working, &look, cx).into_any_element());
        let more = thread_active.then(|| {
            ui::more("open-thread", &self.spots, &self.holes, cx)
                .size(px(TAB_MORE))
                .occlude()
                .on_click(cx.listener(move |shell, _, window, cx| {
                    let at = shell.spots.menu_from_the_left("open-thread");
                    shell.show_thread_menu(thread, at, window, cx);
                }))
                .into_any_element()
        });
        let mut thread_tab = tab_shell(
            "open-tab",
            TabShell {
                active: thread_active,
                max_width: THREAD_TAB_MAX,
                leading,
                title: title.clone(),
                trailing: more,
            },
            &self.holes,
            cx,
        )
        .occlude();
        if !thread_active {
            thread_tab = thread_tab
                .role(Role::Button)
                .named(title.clone())
                .on_click(cx.listener(|shell, _, window, cx| shell.select_tab(None, window, cx)));
        }
        let main_tabs = &self.side.tabs.main;
        let active_drag = self.active_tab_drag(cx);
        let row_slot = active_drag.and_then(|active| match active.target {
            Some(DropTarget::Row(slot)) => Some(slot),
            _ => None,
        });
        if main_tabs.is_empty() {
            let mut elements = vec![thread_tab.into_any_element()];
            if row_slot.is_some() {
                elements.push(render_tab_slot(cx));
            }
            return elements;
        }
        let dragged_idx = active_drag.and_then(|active| {
            main_tabs
                .iter()
                .position(|tab| is_same_key(&tab.key, &active.drag.tab.key))
        });
        let hide_dragged = row_slot.is_some() && dragged_idx.is_some();
        let dimmed_idx = active_drag
            .filter(|active| row_slot.is_none() && active.drag.from == DragFrom::Tab)
            .and(dragged_idx);
        let titles: Vec<String> = main_tabs.iter().map(|tab| self.tab_title(tab)).collect();
        let remaining: Vec<usize> = (0..main_tabs.len())
            .filter(|idx| !(hide_dragged && dragged_idx == Some(*idx)))
            .collect();
        let tab_widths: Vec<f32> = remaining
            .iter()
            .map(|&idx| estimate_item_tab_width(&titles[idx]))
            .collect();
        let active_idx = self
            .side
            .tabs
            .main_at
            .as_ref()
            .and_then(|at| main_tabs.iter().position(|tab| is_same_key(&tab.key, at)));
        let active_in_remaining =
            active_idx.and_then(|idx| remaining.iter().position(|&item| item == idx));
        let layout_available = if row_slot.is_some() {
            (available - SLOT_WIDTH - TAB_GAP).max(0.)
        } else {
            available
        };
        let placed = layout_tabs(
            layout_available,
            estimate_thread_tab_width(&title),
            &tab_widths,
            active_in_remaining,
            TAB_GAP,
            MORE_BUTTON_WIDTH,
            DRAG_RESERVE,
        );
        let mut elements = Vec::with_capacity(
            1 + placed.visible.len()
                + usize::from(row_slot.is_some())
                + usize::from(!placed.overflow.is_empty()),
        );
        elements.push(thread_tab.into_any_element());
        for (pos, &rem_idx) in placed.visible.iter().enumerate() {
            if row_slot == Some(pos) {
                elements.push(render_tab_slot(cx));
            }
            let idx = remaining[rem_idx];
            elements.push(self.render_item_tab(
                ItemTab {
                    idx,
                    tab: &main_tabs[idx],
                    title: titles[idx].clone(),
                    active: active_idx == Some(idx),
                    dimmed: dimmed_idx == Some(idx),
                },
                window,
                cx,
            ));
        }
        if row_slot.is_some_and(|slot| slot >= placed.visible.len()) {
            elements.push(render_tab_slot(cx));
        }
        if !placed.overflow.is_empty() {
            let overflow: Vec<usize> = placed
                .overflow
                .into_iter()
                .map(|rem_idx| remaining[rem_idx])
                .collect();
            elements.push(self.render_more_tabs(&overflow, &titles, cx));
        }
        elements
    }

    fn render_item_tab(
        &self,
        item: ItemTab<'_>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ItemTab {
            idx,
            tab,
            title,
            active,
            dimmed,
        } = item;
        let look = look(cx);
        let icon = match self.pull_request_in(&tab.key, cx) {
            Some((icon, tone)) => ui::pr(icon, tone, &look).size(px(14.)).into_any_element(),
            None => ui::icon(&tab.icon)
                .size(px(14.))
                .text_color(look.quiet)
                .into_any_element(),
        };
        let close_key = tab.key.clone();
        let close = div()
            .id(("close-tab", idx))
            .role(Role::Button)
            .named(format!("Close {title}"))
            .occlude()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(TAB_CLOSE))
            .rounded(px(5.))
            .text_color(look.quiet)
            .cursor_pointer()
            .hover(move |style| style.bg(button_ground(&look)).text_color(look.text))
            .tooltip(ui::tip("Close tab", &self.holes))
            .child(ui::icon("x").size(px(12.)).text_color(look.quiet))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |shell, _, window, cx| {
                cx.stop_propagation();
                shell.close_tab(&close_key, window, cx);
            }))
            .into_any_element();
        let select_key = tab.key.clone();
        let mid_key = tab.key.clone();
        let rects = self.tab_drag_rects.clone();
        let drag = self.make_dragged_tab(
            tab.clone(),
            DragFrom::Tab,
            None,
            Some(title.clone()),
            window,
            cx,
        );
        tab_shell(
            ("thread-tab", idx),
            TabShell {
                active,
                max_width: PAGE_TAB_MAX,
                leading: Some(icon),
                title: title.clone(),
                trailing: Some(close),
            },
            &self.holes,
            cx,
        )
        .relative()
        .role(Role::Button)
        .named(title)
        .occlude()
        .when(dimmed, |el| el.opacity(DIMMED_OPACITY))
        .child(
            canvas(
                move |bounds, _, _| rects.borrow_mut().push((idx, bounds)),
                |_, (), _, _| {},
            )
            .absolute()
            .inset_0(),
        )
        .on_click(cx.listener(move |shell, _, window, cx| {
            shell.select_tab(Some(select_key.clone()), window, cx);
        }))
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(move |shell, _, window, cx| {
                cx.stop_propagation();
                shell.close_tab(&mid_key, window, cx);
            }),
        )
        .when_some(drag, |el, drag| {
            el.on_drag(drag, self.tab_drag_constructor(cx))
        })
        .into_any_element()
    }

    fn render_more_tabs(
        &self,
        overflow: &[usize],
        titles: &[String],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let look = look(cx);
        let hover_bg = button_ground(&look);
        let count = overflow.len();
        let label = format!("{count} more");
        let entries: Vec<(Key, String, String)> = overflow
            .iter()
            .filter_map(|&idx| {
                let tab = self.side.tabs.main.get(idx)?;
                Some((tab.key.clone(), titles[idx].clone(), tab.icon.clone()))
            })
            .collect();
        div()
            .id("more-tabs")
            .role(Role::Button)
            .named(label.clone())
            .tab_index(0)
            .occlude()
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .h(px(TAB_HEIGHT))
            .px(px(9.))
            .rounded(px(TAB_RADIUS))
            .text_size(px(13.))
            .text_color(look.quiet)
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg).text_color(look.text))
            .ring(look.focus)
            .child(self.spots.record("more-tabs".into()))
            .child(label)
            .child(
                ui::icon("chevron-down")
                    .size(px(13.))
                    .text_color(look.quiet),
            )
            .on_click(cx.listener(move |shell, _, window, cx| {
                let at = shell.spots.menu_from_the_left("more-tabs");
                let lines = entries
                    .iter()
                    .map(|(key, title, icon)| {
                        let key_select = key.clone();
                        let pr = shell.pull_request_in(key, cx);
                        MenuLine {
                            icon: pr.is_none().then(|| ui::known_icon(icon)),
                            pr,
                            sits: Sits::First,
                            ..MenuLine::new(title.clone(), move |shell, window, cx| {
                                shell.select_tab(Some(key_select.clone()), window, cx);
                            })
                        }
                    })
                    .collect();
                shell.show_menu_of("more-tabs", at, lines, window, cx);
            }))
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

    #[test]
    fn tab_width_estimates_respect_max_caps() {
        assert_eq!(estimate_thread_tab_width(&"a".repeat(200)), THREAD_TAB_MAX);
        assert_eq!(estimate_item_tab_width(&"b".repeat(200)), PAGE_TAB_MAX);
        assert!(estimate_thread_tab_width("Hi") >= 80.);
        assert!(estimate_item_tab_width("Hi") >= 72.);
    }
}
