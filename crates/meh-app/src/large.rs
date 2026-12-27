use crate::{
    hub::Hub,
    page::{Page, PageEvent},
    panel::Region,
    ui,
    web::Web,
};
use gpui_kit::*;
use meh_client::{
    conversation::{Waiting, Wants},
    link::Link,
    query::SAYS_LOADING_AFTER,
    said::{BlockRef, GalleryItem},
};
use meh_link::words::sentence;
use meh_proto::id::ThreadId;
use std::rc::Rc;

pub enum LargeEvent {
    Wants {
        page: Entity<Page>,
        thread: ThreadId,
        wants: Wants,
    },
    Failed(String),
}

impl EventEmitter<LargeEvent> for Large {}

pub struct Large {
    pub page: Entity<Page>,
    pub bounds: Region,
    has_waited: bool,
    _watching: [Subscription; 2],
}

impl Large {
    pub fn new(
        at: BlockRef,
        (link, thread): (&Link, ThreadId),
        hub: &Entity<Hub>,
        main_page: &Entity<Page>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let copies = hub.read(cx).copies.clone();
        let page = Page::new(hub.clone(), copies, window, cx);
        let known = main_page.read(cx);
        let known = known
            .event_at(at.seq)
            .filter(|_| known.thread() == Some(thread));
        page.update(cx, |page, _| page.open_only(link, thread, at, known));
        Self::setup(page, window, cx)
    }

    pub fn new_file(
        path: String,
        mime: String,
        size: u64,
        (link, thread): (&Link, ThreadId),
        hub: &Entity<Hub>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let copies = hub.read(cx).copies.clone();
        let page = Page::new(hub.clone(), copies, window, cx);
        page.update(cx, |page, _| page.open_file(link, thread, path, mime, size));
        Self::setup(page, window, cx)
    }

    pub fn new_gallery(
        items: Vec<GalleryItem>,
        at: usize,
        (link, thread): (&Link, ThreadId),
        hub: &Entity<Hub>,
        main_page: &Entity<Page>,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let copies = hub.read(cx).copies.clone();
        let page = Page::new(hub.clone(), copies, window, cx);
        let known = main_page.read(cx);
        let events = if known.thread() == Some(thread) {
            known.events_for_gallery(&items)
        } else {
            vec![]
        };
        page.update(cx, |page, _| {
            page.open_gallery(link, thread, items, at, events)
        });
        Self::setup(page, window, cx)
    }

    fn setup(page: Entity<Page>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|cx: &mut Context<Self>| {
            cx.spawn(async move |large, cx| {
                cx.background_executor().timer(SAYS_LOADING_AFTER).await;
                let _ = large.update(cx, |large, cx| {
                    large.has_waited = true;
                    cx.notify();
                });
            })
            .detach();
            let said = cx.subscribe_in(&page, window, |_, page, event, _, cx| match event {
                PageEvent::Wants(thread, wants) => cx.emit(LargeEvent::Wants {
                    page: page.clone(),
                    thread: *thread,
                    wants: wants.clone(),
                }),
                PageEvent::Failed(why) => cx.emit(LargeEvent::Failed(why.clone())),
            });
            let changed = cx.observe(&page, |_, _, cx| cx.notify());
            Self {
                page,
                bounds: Rc::default(),
                has_waited: false,
                _watching: [said, changed],
            }
        })
    }

    pub fn show_at(&self, at: usize, cx: &mut Context<Self>) {
        self.page.update(cx, |page, _| page.show_at(at));
    }

    pub fn set_bottom_corners(&self, bottom: bool, cx: &mut Context<Self>) {
        self.page
            .update(cx, |page, _| page.set_bottom_corners(bottom));
    }

    pub fn web(&self, cx: &App) -> Rc<Web> {
        self.page.read(cx).web().clone()
    }

    pub fn is_retryable(&self, cx: &App) -> bool {
        let page = self.page.read(cx);
        page.cant_show().is_some() && page.waiting() != Waiting::Crashed
    }

    pub fn render(&self, cx: &App) -> AnyElement {
        let page = self.page.read(cx);
        let is_late = self.has_waited && !page.shows_only_one();
        let says = page.cant_show().map(sentence);
        if let Some(says) = says.or_else(|| is_late.then(|| "Loading.".to_owned())) {
            return ui::quiet(says, cx).px(px(16.)).into_any_element();
        }
        let bounds = self.bounds.clone();
        canvas(move |at, _, _| bounds.set(Some(at)), |_, (), _, _| {})
            .size_full()
            .into_any_element()
    }
}
