use super::{Board, Happened, Notice, Problem, What};
use crate::queue;
use meh_link::{
    api::{Endpoint, ErrorCode},
    client::ClientError,
    keys::{one_at_a_time, replace_private},
};
use meh_proto::id::DeviceId;
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::Ordering,
};

pub(super) trait Dataset:
    Serialize + DeserializeOwned + PartialEq + Default + 'static
{
    type Request: Endpoint;
    const SYNC_ERROR: &'static str;
    const NAME: &'static str;
    fn replica(board: &mut Board) -> &mut Replica<Self>;
    fn ack(remote: &<Self::Request as Endpoint>::Answer, device: DeviceId) -> u64;
    fn receive(board: &mut Board, remote: &<Self::Request as Endpoint>::Answer);
}

#[derive(Default)]
pub(super) struct Replica<S> {
    pub(super) saved: S,
    file: Option<PathBuf>,
    pub(super) sending: Option<(DeviceId, u64)>,
    pub(super) blocked: bool,
    pub(super) retry: bool,
    failure_reported: bool,
}

impl<S: Dataset> Replica<S> {
    pub(super) fn blocked() -> Self {
        Self {
            blocked: true,
            ..Self::default()
        }
    }

    pub(super) fn open(
        dir: &Path,
        device: DeviceId,
        initial: impl FnOnce() -> io::Result<S>,
    ) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let file = dir.join(format!("{device}.json"));
        let saved: S = one_at_a_time(&file, || match fs::read(&file) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                let saved = initial()?;
                replace_private(&file, &serde_json::to_vec(&saved)?)?;
                Ok(saved)
            }
            Err(error) => Err(error),
        })?;
        Ok(Self {
            saved,
            file: Some(file),
            ..Self::default()
        })
    }

    pub(super) fn reconnect(&mut self) {
        self.sending = None;
        self.retry = false;
    }

    pub(super) fn keep(&mut self, next: S) -> io::Result<()> {
        if self.blocked {
            return Err(io::Error::other(format!(
                "Couldn't read the saved {}",
                S::NAME
            )));
        }
        if let Some(file) = &self.file {
            one_at_a_time(file, || {
                if serde_json::from_slice::<S>(&fs::read(file)?)? != self.saved {
                    return Err(io::Error::other(format!(
                        "Another app changed the {}. Restart the app.",
                        S::NAME
                    )));
                }
                replace_private(file, &serde_json::to_vec(&next)?)
            })?;
        }
        self.saved = next;
        Ok(())
    }

    pub(super) fn send(board: &mut Board, asked: S::Request, token: (DeviceId, u64)) {
        if !board.is_up_to_date() {
            return;
        }
        let replica = S::replica(board);
        if replica.blocked || replica.sending.is_some() || replica.retry {
            return;
        }
        let Some(link) = board.link.clone() else {
            return;
        };
        let generation = board.gateways.load(Ordering::Acquire);
        let answer = link.tell(asked);
        let happens = board.happens.clone();
        S::replica(board).sending = Some(token);
        link.spawn(async move {
            let result = answer.await;
            let _ = happens.send(Happened(What::Acted(Box::new(move |board| {
                if generation != board.gateways.load(Ordering::Acquire)
                    || S::replica(board).sending != Some(token)
                {
                    return vec![];
                }
                S::replica(board).sending = None;
                match result {
                    Ok(remote) if S::ack(&remote, token.0) >= token.1 => {
                        S::replica(board).failure_reported = false;
                        S::receive(board, &remote)
                    }
                    Err(ClientError::Refused {
                        code: ErrorCode::Failed,
                        ..
                    }) => {
                        if !S::replica(board).failure_reported {
                            board.notice(Notice::Problem(Problem::once(
                                S::SYNC_ERROR,
                                "Edits are saved on this device. The app will try again.",
                            )));
                            S::replica(board).failure_reported = true;
                        }
                        S::replica(board).retry = true;
                    }
                    Err(error) if queue::isnt_decided(&error) => S::replica(board).retry = true,
                    other => {
                        S::replica(board).sending = Some(token);
                        let why = other
                            .err()
                            .map(|error| board.why(&error))
                            .unwrap_or_else(|| "The gateway is missing earlier edits".into());
                        return vec![Notice::Problem(Problem::once(S::SYNC_ERROR, why))];
                    }
                }
                board.send_what_waits();
                vec![]
            }))));
        });
    }
}
