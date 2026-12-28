use super::{AnyAction, Approval, GuardedAction, Moot, Outcome, Prompt, prompted::sentence};
use crate::gateway::{
    Result, Step,
    base::db::{Stored, json, parse},
};
use meh_link::api::{
    News,
    permissions::{PermissionOutcome, PermissionRequest, PermissionState},
};
use meh_proto::{
    event::PermissionEnd,
    id::{DeviceId, PermissionId, ThreadId},
};
use rusqlite::{Connection, OptionalExtension as _, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

pub const TABLES: &str = "CREATE TABLE permissions (
         id TEXT PRIMARY KEY,
         thread TEXT NOT NULL,
         call TEXT NOT NULL,
         is_open INTEGER NOT NULL,
         request TEXT NOT NULL
     ) STRICT, WITHOUT ROWID;
     CREATE UNIQUE INDEX permissions_by_call ON permissions (thread, call);
     CREATE INDEX open_permissions ON permissions (id) WHERE is_open = 1;
     CREATE TABLE subthreads (thread TEXT PRIMARY KEY) STRICT, WITHOUT ROWID;
     INSERT INTO subthreads SELECT id FROM threads
         WHERE iif(json_valid(listed), listed ->> '$.summary.parent', NULL) IS NOT NULL;";

const DO_IT_THERE: &str = "Review it in the desktop app.";
const ALLOWED: &str = "You allowed this";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
enum Progress {
    Waiting,
    Approved {
        by: DeviceId,
        hash: String,
    },
    Ended {
        outcome: PermissionOutcome,
        delivery: Delivery,
        is_refused: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
enum Delivery {
    Pending,
    Told { at_ms: u64 },
    Over,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Row {
    id: PermissionId,
    thread: ThreadId,
    call: String,
    action: String,
    values: Value,
    subject: String,
    scopes: BTreeSet<String>,
    format: u32,
    title: String,
    doing: String,
    done: String,
    declined: String,
    asked_ms: u64,
    trouble: Option<String>,
    progress: Progress,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StoredRequest(Row);

pub struct ApprovedRequest(StoredRequest);

pub struct Asked {
    pub thread: ThreadId,
    pub call: String,
    pub asked_ms: u64,
}

fn over(why: &str) -> PermissionOutcome {
    let note = sentence(why);
    PermissionOutcome {
        end: PermissionEnd::Over,
        for_the_agent: format!("That request is over, and nothing was done. {note}"),
        note,
        renews_agent: false,
    }
}

impl StoredRequest {
    pub fn new(asked: Asked, action: AnyAction, prompt: &Prompt) -> Self {
        let Asked {
            thread,
            call,
            asked_ms,
        } = asked;
        let AnyAction {
            name,
            values,
            subject,
            scopes,
        } = action;
        let mut its = Self(Row {
            id: PermissionId::made_at(asked_ms),
            thread,
            call,
            action: name.to_owned(),
            values,
            subject,
            scopes: scopes.iter().map(|its| its.name().to_owned()).collect(),
            format: 0,
            title: String::new(),
            doing: String::new(),
            done: String::new(),
            declined: String::new(),
            asked_ms,
            trouble: None,
            progress: Progress::Waiting,
        });
        its.is_now(prompt);
        its
    }

    pub fn id(&self) -> PermissionId {
        self.0.id
    }

    pub fn thread(&self) -> ThreadId {
        self.0.thread
    }

    pub fn call(&self) -> &str {
        &self.0.call
    }

    pub fn action(&self) -> &str {
        &self.0.action
    }

    pub fn title(&self) -> &str {
        &self.0.title
    }

    pub fn values(&self) -> &Value {
        &self.0.values
    }

    pub fn state(&self) -> PermissionState {
        match &self.0.progress {
            Progress::Waiting => PermissionState::Waiting,
            Progress::Approved { .. } => PermissionState::Approved,
            Progress::Ended { outcome, .. } => match outcome.end {
                PermissionEnd::Done => PermissionState::Done,
                PermissionEnd::Declined => PermissionState::Declined,
                PermissionEnd::Over | PermissionEnd::Unknown => PermissionState::Over,
            },
        }
    }

    pub fn outcome(&self) -> Option<&PermissionOutcome> {
        match &self.0.progress {
            Progress::Ended { outcome, .. } => Some(outcome),
            Progress::Waiting | Progress::Approved { .. } => None,
        }
    }

    pub fn is_open(&self) -> bool {
        let over = Delivery::Over;
        !matches!(self.0.progress, Progress::Ended { delivery, .. } if delivery == over)
    }

    pub fn is_refusal_of(&self, action: &AnyAction) -> bool {
        let is_it = self.0.action == action.name && self.0.subject == action.subject;
        is_it && matches!(self.0.progress, Progress::Ended { is_refused, .. } if is_refused)
    }

    pub fn is_now(&mut self, prompt: &Prompt) {
        self.0.format = prompt.format();
        self.0.title.clone_from(&prompt.title);
        self.0.doing.clone_from(&prompt.doing);
        self.0.done.clone_from(&prompt.done);
        self.0.declined.clone_from(&prompt.declined);
    }

    fn ends(&mut self, outcome: PermissionOutcome) {
        self.0.trouble = None;
        self.0.progress = Progress::Ended {
            is_refused: outcome.end == PermissionEnd::Declined,
            delivery: Delivery::Pending,
            outcome,
        };
    }

    pub fn is_declined(&mut self) {
        if self.state() == PermissionState::Waiting {
            let title = &self.0.title;
            self.ends(PermissionOutcome {
                end: PermissionEnd::Declined,
                note: self.0.declined.clone(),
                for_the_agent: format!(
                    "They said no to this: {title}. Don't ask for it again until they write to you."
                ),
                renews_agent: false,
            });
        }
    }

    pub fn is_over(&mut self, why: &str) {
        if self.state() == PermissionState::Waiting {
            self.ends(over(why));
        }
    }

    pub fn is_moot(&mut self, moot: &Moot) {
        if self.outcome().is_some() {
            return;
        }
        self.ends(match moot {
            Moot::Done(why) => {
                let note = sentence(why);
                PermissionOutcome {
                    end: PermissionEnd::Done,
                    for_the_agent: format!("It's done already. {note}"),
                    note,
                    renews_agent: true,
                }
            }
            Moot::Gone(why) => over(why),
        });
    }

    pub fn waits_again(&mut self, why: &str) {
        if self.state() == PermissionState::Approved {
            self.0.trouble = Some(sentence(why));
            self.0.progress = Progress::Waiting;
        }
    }

    pub fn told_ms(&self) -> Option<u64> {
        match self.0.progress {
            Progress::Ended {
                delivery: Delivery::Told { at_ms },
                ..
            } => Some(at_ms),
            _ => None,
        }
    }

    pub fn is_told(&mut self, now_ms: u64) {
        if let Progress::Ended { delivery, .. } = &mut self.0.progress {
            *delivery = Delivery::Told { at_ms: now_ms };
        }
    }

    pub fn is_settled(&mut self) {
        if let Progress::Ended { delivery, .. } = &mut self.0.progress {
            *delivery = Delivery::Over;
        }
    }

    pub fn may_be_asked_again(&mut self) -> bool {
        match &mut self.0.progress {
            Progress::Ended { is_refused, .. } => std::mem::take(is_refused),
            Progress::Waiting | Progress::Approved { .. } => false,
        }
    }

    fn is_done(&mut self, outcome: &Outcome) {
        let says = sentence(&outcome.says);
        self.ends(PermissionOutcome {
            end: PermissionEnd::Done,
            for_the_agent: format!("They said yes, and it's done. {says}"),
            note: self.0.done.clone(),
            renews_agent: outcome.renews_agent,
        });
    }

    pub(super) fn approved_as<A: GuardedAction>(&self) -> Option<Approval<A>> {
        let Progress::Approved { by, .. } = &self.0.progress else {
            return None;
        };
        if self.0.action != A::NAME {
            return None;
        }
        let action = serde_json::from_value(self.0.values.clone()).ok()?;
        Some(Approval {
            action,
            by: *by,
            request: Some(self.0.id),
        })
    }

    pub(super) fn approved_hash(&self) -> Option<&str> {
        match &self.0.progress {
            Progress::Approved { hash, .. } => Some(hash),
            Progress::Waiting | Progress::Ended { .. } => None,
        }
    }

    pub(super) fn with_approval<A>(
        mut self,
        approval: &Approval<A>,
        hash: String,
    ) -> ApprovedRequest {
        let by = approval.by;
        self.0.trouble = None;
        self.0.progress = Progress::Approved { by, hash };
        ApprovedRequest(self)
    }

    pub fn shown(&self, agent: &str) -> PermissionRequest {
        let row = &self.0;
        let (title, says) = match &row.progress {
            Progress::Waiting => (
                format!("{}?", row.title),
                format!("{agent} needs your permission"),
            ),
            Progress::Approved { .. } => (row.doing.clone(), ALLOWED.to_owned()),
            Progress::Ended { outcome, .. } => (row.title.clone(), outcome.note.clone()),
        };
        PermissionRequest {
            thread: row.thread,
            state: self.state(),
            scopes: row.scopes.clone(),
            format: row.format,
            title,
            says,
            trouble: row.trouble.clone(),
            where_to_answer: DO_IT_THERE.to_owned(),
            asked_ms: row.asked_ms,
        }
    }

    pub fn save(&self, step: &mut Step) -> Result<()> {
        let row = &self.0;
        step.tx()
            .execute(
                "INSERT INTO permissions (id, thread, call, is_open, request)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (id) DO UPDATE SET
                     is_open = excluded.is_open, request = excluded.request",
                params![
                    row.id.to_string(),
                    row.thread.to_string(),
                    row.call,
                    self.is_open(),
                    json(row)
                ],
            )
            .map_err(crate::gateway::StoreError::from)?;
        let listed = step.index().threads.get(&row.thread);
        let agent = listed.map(|its| super::prompted::agent_name(step.index(), its));
        let request = agent.filter(|_| self.is_open());
        step.show(News::Permission {
            permission: row.id,
            request: request.map(|agent| Box::new(self.shown(&agent))),
        });
        Ok(())
    }
}

impl ApprovedRequest {
    #[cfg(test)]
    pub fn id(&self) -> PermissionId {
        self.0.id()
    }

    pub fn save(&self, step: &mut Step) -> Result<()> {
        self.0.save(step)
    }
}

pub(super) fn is_done(step: &mut Step, id: PermissionId, outcome: &Outcome) -> Result<()> {
    if let Some(mut request) = one(step.tx(), id)? {
        request.is_done(outcome);
        request.save(step)?;
    }
    Ok(())
}

fn read(text: String) -> Option<StoredRequest> {
    match parse(&text) {
        Ok(row) => Some(StoredRequest(row)),
        Err(error) => {
            tracing::warn!("exception.message" = %error, "left a permission request that can't be read");
            None
        }
    }
}

fn all(db: &Connection, which: &str, of: &[&str]) -> Stored<Vec<StoredRequest>> {
    let mut query = db.prepare(&format!("SELECT request FROM permissions WHERE {which}"))?;
    let rows = query.query_map(rusqlite::params_from_iter(of), |row| {
        Ok(row.get_ref(0)?.as_str().map(str::to_owned).ok())
    })?;
    let rows: Vec<Option<String>> = rows.collect::<rusqlite::Result<_>>()?;
    Ok(rows.into_iter().flatten().filter_map(read).collect())
}

pub fn one(db: &Connection, id: PermissionId) -> Stored<Option<StoredRequest>> {
    Ok(all(db, "id = ?1", &[&id.to_string()])?.pop())
}

pub fn by_call(db: &Connection, thread: ThreadId, call: &str) -> Stored<Option<StoredRequest>> {
    let which = "thread = ?1 AND call = ?2";
    Ok(all(db, which, &[&thread.to_string(), call])?.pop())
}

pub fn of_thread(db: &Connection, thread: ThreadId) -> Stored<Vec<StoredRequest>> {
    all(db, "thread = ?1 ORDER BY id", &[&thread.to_string()])
}

pub fn open(db: &Connection) -> Stored<Vec<StoredRequest>> {
    all(db, "is_open = 1 ORDER BY id", &[])
}

pub fn forget(db: &Connection, id: PermissionId) -> Stored<()> {
    db.execute("DELETE FROM permissions WHERE id = ?1", [id.to_string()])?;
    Ok(())
}

pub fn is_subthread(db: &Connection, thread: ThreadId) -> Stored<bool> {
    let its = "SELECT 1 FROM subthreads WHERE thread = ?1";
    let its = db.query_row(its, [thread.to_string()], |_| Ok(()));
    Ok(its.optional()?.is_some())
}

pub fn set_subthread(db: &Connection, thread: ThreadId, is_one: bool) -> Stored<()> {
    let change = match is_one {
        true => "INSERT INTO subthreads VALUES (?1) ON CONFLICT DO NOTHING",
        false => "DELETE FROM subthreads WHERE thread = ?1",
    };
    db.execute(change, [thread.to_string()])?;
    Ok(())
}
