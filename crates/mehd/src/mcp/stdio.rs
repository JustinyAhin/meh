use super::{
    Cause, Elicitation, LARGEST_ANSWER, Refusal, STOPPED, TOO_LARGE, Trouble,
    last_words::{LastWords, Words},
    prompts::Prompts,
    values,
};
use crate::{
    group_access,
    process::{Process, Programs},
    processes::{self, Environment},
    rpc::{self, Incoming, Peer, RpcError},
};
use meh_harness::elicitation::decline_result;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{process::Command, sync::oneshot};

pub struct Start {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub folder: PathBuf,
    pub environment: Environment,
    pub opens: Option<PathBuf>,
    pub run: Run,
}

impl Start {
    pub async fn command(&self) -> Command {
        let launcher = match &self.opens {
            Some(path) => group_access::launcher_for(path, &self.environment).await,
            None => None,
        };
        let mut command = match launcher {
            Some(launcher) => launcher
                .command(&self.command, &self.args, &self.environment)
                .into(),
            None => {
                let mut command = Command::new(&self.command);
                command.args(&self.args);
                command
            }
        };
        command
            .current_dir(&self.folder)
            .envs(&self.environment)
            .process_group(0)
            .kill_on_drop(true);
        command
    }
}

#[derive(Clone, Default)]
pub struct Run {
    pub words: Words,
    pub programs: Programs,
    pub on_tools_changed: Option<Arc<dyn Fn() + Send + Sync>>,
    pub on_closed: Option<Arc<dyn Fn() + Send + Sync>>,
}

pub const LISTENING_AGAIN: Duration = Duration::from_secs(60);
const NOT_LISTENING: u64 = 0;

#[derive(Default)]
struct Requests {
    prompts: Option<Prompts>,
    needs_ping: bool,
    ping: Option<(u64, oneshot::Sender<()>)>,
}

pub struct Program {
    requests: Arc<Mutex<Requests>>,
    handshake: tokio::sync::Mutex<()>,
    peer: Peer,
    listening: Arc<AtomicU64>,
    last_words: LastWords,
    was_ended: AtomicBool,
    process: Process,
}

struct Waiting<'a> {
    requests: Option<&'a Mutex<Requests>>,
    notify: bool,
    peer: &'a Peer,
    id: u64,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        let is_unanswered = self.peer.stop_waiting_for(self.id);
        if let Some(requests) = self.requests {
            let mut requests = requests.lock().unwrap();
            requests.prompts = None;
            requests.needs_ping = is_unanswered && self.notify;
        }
        if is_unanswered && self.notify {
            let which = json!({"requestId": self.id});
            let _ = self.peer.notify("notifications/cancelled", which);
        }
    }
}

impl Program {
    pub async fn start(start: &Start) -> Result<Self, Refusal> {
        let mut child = start
            .command()
            .await
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => Refusal::because(
                    Cause::NoProgram,
                    format!("{} isn't installed", start.command),
                ),
                _ => error.to_string().into(),
            })?;
        processes::started(child.id(), &start.environment);
        let pipes = child.stdout.take().zip(child.stdin.take());
        let (stdout, stdin) = pipes.ok_or("it has no pipes")?;
        let errors = child.stderr.take().ok_or("it has no pipes")?;
        let last_words = LastWords::of(&start.name, &start.run.words, errors);
        let check = |message: &[u8]| values::count(message).map(drop);
        let (peer, mut incoming) =
            rpc::connect_within(LARGEST_ANSWER as u64, check, stdout, stdin, None);
        let requests = Arc::new(Mutex::new(Requests::default()));
        let active = requests.clone();
        let answering = peer.clone();
        let changed = peer.news();
        let on_tools_changed = start.run.on_tools_changed.clone();
        let on_closed = start.run.on_closed.clone();
        let listening = Arc::new(AtomicU64::new(NOT_LISTENING));
        let listens = listening.clone();
        tokio::spawn(async move {
            while let Some(message) = incoming.recv().await {
                match message {
                    Incoming::Request { id, method, .. } if method == "ping" => {
                        let _ = answering.respond(id, json!({}));
                    }
                    Incoming::Request { id, method, params } if method == "elicitation/create" => {
                        let mut requests = active.lock().unwrap();
                        if let Some(prompts) = &mut requests.prompts {
                            let _ = prompts
                                .send(json!({"id":id,"params":params}), Some(answering.clone()));
                        } else {
                            let _ = answering.respond(id, decline_result());
                        }
                    }
                    Incoming::Request { id, method, .. } => {
                        let _ = answering.refuse(id, &method);
                    }
                    Incoming::Notification { method, params } => match method.as_str() {
                        "notifications/tools/list_changed" => {
                            changed.store(true, Ordering::Relaxed);
                            if let Some(callback) = &on_tools_changed {
                                callback();
                            }
                        }
                        "notifications/cancelled" => {
                            if let Some(prompts) = &mut active.lock().unwrap().prompts {
                                prompts.cancel(&params["requestId"]);
                            }
                            let which = params["requestId"].as_u64();
                            if which == Some(listens.load(Ordering::Relaxed)) {
                                answering.stop_waiting_for(listens.load(Ordering::Relaxed));
                            }
                        }
                        _ => {}
                    },
                    Incoming::Reply { id, .. } => {
                        if let Some((_, pong)) =
                            active.lock().unwrap().ping.take_if(|(ping, _)| *ping == id)
                        {
                            let _ = pong.send(());
                        }
                    }
                }
            }
            active.lock().unwrap().ping = None;
            if let Some(callback) = &on_closed {
                callback();
            }
        });
        Ok(Self {
            requests,
            handshake: tokio::sync::Mutex::new(()),
            peer,
            listening,
            last_words,
            was_ended: AtomicBool::new(false),
            process: Process::one_of(&start.run.programs, child),
        })
    }

    pub(super) async fn request(
        &self,
        method: &str,
        params: Value,
        elicitation: Option<&Elicitation>,
    ) -> Result<Value, Trouble> {
        let asked = self.ask(method, params, elicitation).await;
        if let Err(why @ (RpcError::Closed | RpcError::Unanswered)) = &asked {
            let may_have_happened = *why == RpcError::Unanswered;
            return Err(Trouble {
                may_have_happened,
                ..self.stopped().await.into()
            });
        }
        asked.map_err(|error| match error {
            RpcError::TooLarge => Trouble::no_answer(TOO_LARGE),
            RpcError::NotTaken(why) => Trouble::no_answer(why),
            RpcError::Refused(code, message, data) => Trouble {
                refusal: Refusal {
                    code,
                    ..message.into()
                },
                data: Box::new(data),
                status: None,
                is_from_the_server: true,
                may_have_happened: false,
            },
            error => error.to_string().into(),
        })
    }

    async fn ask(
        &self,
        method: &str,
        params: Value,
        elicitation: Option<&Elicitation>,
    ) -> Result<Value, RpcError> {
        let Some(elicitation) = elicitation else {
            let asked = self.peer.ask(method, params)?;
            let _waiting = Waiting {
                requests: None,
                notify: true,
                peer: &self.peer,
                id: asked.id,
            };
            return asked.answer.await;
        };
        let _guard = self.handshake.lock().await;
        if self.requests.lock().unwrap().needs_ping {
            let (pong, heard) = oneshot::channel();
            {
                let mut requests = self.requests.lock().unwrap();
                let ping = self.peer.request_in_order("ping", json!({}))?;
                requests.ping = Some((ping, pong));
            }
            tokio::time::timeout(Duration::from_secs(10), heard)
                .await
                .map_err(|_| RpcError::NotTaken(super::TOO_LONG))?
                .map_err(|_| RpcError::Closed)?;
        }
        let (send, mut prompts) = Prompts::channel();
        let asked = {
            let mut requests = self.requests.lock().unwrap();
            let asked = self.peer.ask(method, params)?;
            requests.prompts = Some(send);
            asked
        };
        let _waiting = Waiting {
            peer: &self.peer,
            requests: Some(&self.requests),
            notify: method != "initialize",
            id: asked.id,
        };
        let respond = async {
            while let Some(mut prompt) = prompts.recv().await {
                let result = tokio::select! {
                    biased;
                    _ = prompt.cancelled.changed() => continue,
                    result = elicitation.request(prompt.message["params"].take()) => result,
                };
                prompt.peer = None;
                self.peer.respond(prompt.message["id"].take(), result)?;
            }
            Err(RpcError::Closed)
        };
        tokio::select! {
            answer = asked.answer => answer,
            ended = respond => ended,
        }
    }

    pub fn notify(&self, method: &str, params: Value) -> Result<(), String> {
        self.peer
            .notify(method, params)
            .map_err(|error| error.to_string())
    }

    pub fn listen(&self, params: Value) {
        let (peer, listening) = (self.peer.clone(), self.listening.clone());
        let ask = move || {
            let asked = peer.ask("subscriptions/listen", params.clone()).ok()?;
            listening.store(asked.id, Ordering::Relaxed);
            Some(asked.answer)
        };
        let before_anything_else_is_asked = ask();
        let peer = self.peer.clone();
        tokio::spawn(async move {
            let mut asked = before_anything_else_is_asked;
            while let Some(until_it_ends) = asked {
                let ended = until_it_ends.await;
                if peer.is_closed() || matches!(ended, Err(RpcError::Refused(..))) {
                    return;
                }
                tokio::time::sleep(LISTENING_AGAIN).await;
                asked = ask();
                let may_have_missed_some = true;
                peer.news().store(may_have_missed_some, Ordering::Relaxed);
            }
        });
    }

    async fn stopped(&self) -> Refusal {
        if self.was_ended.load(Ordering::Relaxed) {
            return Refusal::because(Cause::Ended, "it was stopped".to_owned());
        }
        Refusal {
            printed: self.last_words.once_it_stopped().await,
            ..Refusal::because(Cause::Down, STOPPED.to_owned())
        }
    }

    pub async fn end(&self) {
        self.was_ended.store(true, Ordering::Relaxed);
        self.process.end().await;
    }

    pub(super) async fn end_after(&self, why: Trouble) -> Trouble {
        self.end().await;
        let mut why = why;
        why.refusal.printed = self.last_words.once_it_stopped().await;
        why
    }

    pub async fn exits(&self) {
        self.process.exits().await;
    }

    pub fn is_closed(&self) -> bool {
        self.peer.is_closed()
    }

    pub fn tools_changed(&self) -> bool {
        self.peer.news().load(Ordering::Relaxed)
    }

    pub fn set_tools_changed(&self, changed: bool) {
        self.peer.news().store(changed, Ordering::Relaxed);
    }
}
