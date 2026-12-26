use rusqlite::InterruptHandle;
use std::sync::{
    Arc, Condvar, Mutex,
    atomic::{AtomicU64, Ordering},
};

pub struct SlotInterrupt {
    next: AtomicU64,
    state: Mutex<SlotState>,
    armed: Condvar,
}

struct SlotState {
    active_token: Option<u64>,
    handle: Option<InterruptHandle>,
}

impl SlotInterrupt {
    pub fn new(handle: InterruptHandle) -> Self {
        Self {
            next: AtomicU64::new(1),
            state: Mutex::new(SlotState {
                active_token: None,
                handle: Some(handle),
            }),
            armed: Condvar::new(),
        }
    }

    pub fn replace_handle(&self, handle: InterruptHandle) {
        let mut state = self.state.lock().unwrap();
        state.active_token = None;
        state.handle = Some(handle);
    }

    pub fn clear_handle(&self) {
        let mut state = self.state.lock().unwrap();
        state.active_token = None;
        state.handle = None;
    }

    #[cfg(test)]
    pub fn wait_armed(&self) {
        let mut state = self.state.lock().unwrap();
        while state.active_token.is_none() {
            state = self.armed.wait(state).unwrap();
        }
    }

    fn arm(&self) -> u64 {
        let token = self.next.fetch_add(1, Ordering::Relaxed);
        self.state.lock().unwrap().active_token = Some(token);
        self.armed.notify_all();
        token
    }

    fn disarm(&self, token: u64) {
        let mut state = self.state.lock().unwrap();
        if state.active_token == Some(token) {
            state.active_token = None;
        }
    }

    fn interrupt_if(&self, token: u64) {
        let state = self.state.lock().unwrap();
        if state.active_token == Some(token)
            && let Some(handle) = &state.handle
        {
            handle.interrupt();
        }
    }
}

#[derive(Default)]
pub struct Cancellation {
    state: Mutex<CancelState>,
}

#[derive(Default)]
struct CancelState {
    cancelled: bool,
    armed: Option<(u64, Arc<SlotInterrupt>)>,
}

impl Cancellation {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_cancelled(&self) -> bool {
        self.state.lock().unwrap().cancelled
    }

    pub fn cancel(&self) {
        let armed = {
            let mut state = self.state.lock().unwrap();
            state.cancelled = true;
            state.armed.take()
        };
        if let Some((token, slot)) = armed {
            slot.interrupt_if(token);
        }
    }

    pub(crate) fn arm(self: &Arc<Self>, slot: &Arc<SlotInterrupt>) -> Result<ArmGuard, ()> {
        let token = slot.arm();
        let mut state = self.state.lock().unwrap();
        if state.cancelled {
            drop(state);
            slot.disarm(token);
            return Err(());
        }
        state.armed = Some((token, Arc::clone(slot)));
        Ok(ArmGuard {
            cancel: Some(Arc::clone(self)),
            slot: Arc::clone(slot),
            token,
        })
    }
}

pub(crate) struct ArmGuard {
    cancel: Option<Arc<Cancellation>>,
    slot: Arc<SlotInterrupt>,
    token: u64,
}

impl Drop for ArmGuard {
    fn drop(&mut self) {
        self.slot.disarm(self.token);
        if let Some(cancel) = self.cancel.take() {
            let mut state = cancel.state.lock().unwrap();
            if state.armed.as_ref().is_some_and(|(t, _)| *t == self.token) {
                state.armed = None;
            }
        }
    }
}
