// SPDX-FileCopyrightText: 2026 wffy@hotmail.com
// SPDX-License-Identifier: Apache-2.0

//! Store access is serialized on the app's disk executor. UI callbacks run on its main Looper.

use crate::storage::{Store, Task, TaskSummary};
use native_application_client::ApplicationContext;
use native_handler_runtime::{CallbackFailure, Handler};
use native_sqlite_runtime_client::DatabaseError;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

pub(crate) enum Command {
    Load { refresh: bool },
    Save(Arc<Task>),
    Complete { id: Arc<[u16]>, completed: bool },
    Delete(Arc<[u16]>),
    ClearCompleted,
}

impl Command {
    fn update(&self, tasks: &mut Vec<Arc<TaskSummary>>) {
        match self {
            Self::Load { .. } => unreachable!(),
            Self::Save(task) => {
                let summary = Arc::new(task.summary());
                if let Some(existing) = tasks.iter_mut().find(|existing| existing.id == task.id) {
                    *existing = summary;
                } else {
                    tasks.push(summary);
                }
            }
            Self::Complete { id, completed } => {
                if let Some(task) = tasks.iter_mut().find(|task| task.id == *id) {
                    Arc::make_mut(task).completed = *completed;
                }
            }
            Self::Delete(id) => tasks.retain(|task| task.id != *id),
            Self::ClearCompleted => tasks.retain(|task| !task.completed),
        }
    }
}

pub(crate) enum Change {
    Load,
    Save,
    Complete(bool),
    Delete,
    ClearCompleted,
}

pub(crate) type TaskSnapshot = Arc<Vec<Arc<TaskSummary>>>;

pub(crate) enum Query {
    Summaries,
    Task(Option<Arc<[u16]>>),
}

pub(crate) enum Data {
    Summaries(TaskSnapshot),
    Task(Option<Task>),
    Finished,
}

impl Query {
    fn read(&self, store: &Store, cache: &mut Option<TaskSnapshot>) -> Result<Data, DatabaseError> {
        match self {
            Self::Summaries => {
                if cache.is_none() {
                    *cache = Some(Arc::new(store.summaries()?));
                }
                Ok(Data::Summaries(cache.as_ref().expect("loaded summaries").clone()))
            }
            Self::Task(Some(id)) => store.task(id).map(Data::Task),
            Self::Task(None) => Ok(Data::Task(None)),
        }
    }

}

pub(crate) struct Response {
    pub change: Change,
    pub data: Result<Data, DatabaseError>,
}

type Reply = Box<dyn FnOnce(Response) -> Result<(), CallbackFailure> + Send>;

struct Job {
    command: Command,
    query: Query,
    reply: Reply,
}

pub(crate) struct Repository(Sender<Job>);

impl Repository {
    pub(crate) fn new(context: ApplicationContext) -> Result<Self, CallbackFailure> {
        let store = Store::new(context).map_err(DatabaseError::into_callback_failure)?;
        let (sender, receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("todo-disk".into())
            .spawn(move || run(store, receiver))
            .map_err(CallbackFailure::new)?;
        Ok(Self(sender))
    }

    pub(crate) fn send(
        &self,
        command: Command,
        query: Query,
        handler: Handler,
        context: ApplicationContext,
        receive: impl FnOnce(Response) -> Result<(), CallbackFailure> + Send + 'static,
    ) -> Result<(), CallbackFailure> {
        let reply = Box::new(move |response| {
            let source = context.shared_application_reference();
            handler.post_task(&source, move || receive(response))?;
            Ok(())
        });
        self.0
            .send(Job { command, query, reply })
            .map_err(|_| CallbackFailure::new(std::io::Error::other("ToDo disk executor stopped")))
    }
}

fn run(store: Store, receiver: Receiver<Job>) {
    let mut cache: Option<TaskSnapshot> = None;
    for Job { command, query, reply } in receiver {
        if let Command::Load { refresh } = command {
            if refresh {
                cache = None;
            }
            let _ = reply(Response {
                change: Change::Load,
                data: query.read(&store, &mut cache),
            });
            continue;
        }

        let (change, result) = match &command {
            Command::Load { .. } => unreachable!(),
            Command::Save(task) => (Change::Save, store.save(task)),
            Command::Complete { id, completed } => {
                (Change::Complete(*completed), store.complete(id, *completed))
            }
            Command::Delete(id) => (Change::Delete, store.delete(id)),
            Command::ClearCompleted => (Change::ClearCompleted, store.clear_completed()),
        };
        let data = result.and_then(|()| {
            if let Some(tasks) = &mut cache {
                command.update(Arc::make_mut(tasks));
            }
            if matches!(change, Change::Save | Change::Delete) {
                Query::Summaries.read(&store, &mut cache)?;
                return Ok(Data::Finished);
            }
            query.read(&store, &mut cache)
        });
        let _ = reply(Response { change, data });
    }
}
