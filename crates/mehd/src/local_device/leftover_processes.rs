use super::LocalDevice;
use crate::{log_error, processes, worker::Update};
use meh_proto::event::EventKind;
use std::time::Duration;
use tokio::{sync::broadcast::error::RecvError, time::sleep};

const POLL_INTERVAL: Duration = Duration::from_secs(60);
const COALESCE_DELAY: Duration = Duration::from_secs(2);

fn may_change_leftover_processes(kind: &EventKind) -> bool {
    matches!(
        kind,
        EventKind::TurnFinished { .. }
            | EventKind::Background { .. }
            | EventKind::Note { .. }
            | EventKind::Archived { .. }
    )
}

impl LocalDevice {
    pub async fn monitor_leftover_processes(self) {
        let mut updates = self.worker().updates();
        loop {
            self.scan_leftover_processes().await;
            let something_changes = async {
                loop {
                    match updates.recv().await {
                        Ok(Update::Event { event, .. })
                            if may_change_leftover_processes(&event.kind) =>
                        {
                            return;
                        }
                        Ok(_) | Err(RecvError::Lagged(_)) => {}
                        Err(RecvError::Closed) => std::future::pending().await,
                    }
                }
            };
            tokio::select! {
                () = something_changes => sleep(COALESCE_DELAY).await,
                () = sleep(POLL_INTERVAL) => {}
            }
        }
    }

    pub async fn scan_leftover_processes(&self) {
        let runners = self.runtime().runners();
        let looks = meh_telemetry::blocking(move || processes::left_running(&runners));
        let Some(mut left) = log_error("couldn't look for what threads left running", looks.await)
        else {
            return;
        };
        left.retain(|thread, _| {
            let its = self.worker().summary(*thread);
            its.is_ok_and(|its| its.archived.is_none())
        });
        self.knows_all_there(left, |there| &mut there.left);
    }
}
