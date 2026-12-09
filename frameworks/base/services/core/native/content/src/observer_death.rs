// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContentService's class-static observer death dispatcher consumer.
//!
//! This is a separate server-only crate. The original shared BinderDeathDispatcher owns target
//! counts and recipient dispatch; the wire adapter retains only the observer's Binder identity.

use binder::SpIBinder;
use native_framework::native_binder_death_dispatcher::{DeathDispatcher, LinkResult, Recipient};
use crate::native_content_service::binder_adapter::ServerObserverRegistry;
use native_framework::native_content_runtime::ContentError;
use crate::native_content_service::{
    ContentObserverCallback, ContentObserverDeathAuthority, ObserverDeathRegistration,
};
use std::sync::{Arc, Mutex};

// Original ContentService.sObserverDeathDispatcher: one dispatcher for every ContentService
// instance, not a Host field or an adapter-local Binder death table.
static OBSERVER_DEATH_DISPATCHER: Mutex<Option<Arc<DeathDispatcher>>> = Mutex::new(None);

fn observer_death_dispatcher() -> Arc<DeathDispatcher> {
    let mut dispatcher = OBSERVER_DEATH_DISPATCHER.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    dispatcher.get_or_insert_with(DeathDispatcher::new).clone()
}

/// The original ContentService observer death consumer, sharing the wire observer registry.
#[derive(Clone)]
pub struct ContentObserverBinderDeathAuthority {
    registry: Arc<ServerObserverRegistry>,
    dispatcher: Arc<DeathDispatcher>,
}

impl ContentObserverBinderDeathAuthority {
    /// Constructs the consumer without constructing a second wire registry or dispatcher.
    pub fn new(registry: Arc<ServerObserverRegistry>) -> Self {
        Self { registry, dispatcher: observer_death_dispatcher() }
    }
}

struct BinderObserverDeathRegistration {
    binder: SpIBinder,
    recipient: Arc<Recipient>,
    dispatcher: Arc<DeathDispatcher>,
}

impl ObserverDeathRegistration for BinderObserverDeathRegistration {
    fn unlink(&mut self) -> Result<(), ContentError> {
        self.dispatcher.unlink(&self.binder, &self.recipient)
            .map_err(ContentError::Original)
    }
}

impl ContentObserverDeathAuthority for ContentObserverBinderDeathAuthority {
    fn link_to_death(
        &self,
        observer: Arc<dyn ContentObserverCallback>,
        callback: Arc<dyn Fn() -> Result<(), ContentError> + Send + Sync>,
    ) -> Result<Option<Box<dyn ObserverDeathRegistration>>, ContentError> {
        let binder = self.registry.binder(observer.observer_id())?;
        let recipient = Recipient::new(Arc::new(move || {
            callback().map_err(ContentError::into_callback_failure)
        }));
        match self.dispatcher.link(&binder, &recipient).map_err(ContentError::Original)? {
            // ContentService's ObserverEntry constructor invokes binderDied at its original
            // point before adding the entry; the dispatcher does not synthesize that callback.
            LinkResult::AlreadyDead => Ok(None),
            // API-34 tests entries == TOO_MANY_OBSERVERS_THRESHOLD, not >=: this is the
            // target Binder's current recipient count, which may also exceed 1000 or reach
            // 1000 again after an unlink. The original class-static detected-UID set and
            // Package/WTF operations remain unimplemented. This explicit P1 is only a
            // diagnostic boundary; counts above 1000 do not prove leak reporting closed.
            // link has already committed. Do not invent that reporting or roll it back.
            LinkResult::Linked { count: 1000 } => Err(ContentError::Operation(
                "ContentService observer leak UID/Package/WTF diagnostics are not implemented"
                    .to_owned(),
            )),
            LinkResult::Linked { .. } => Ok(Some(Box::new(
                BinderObserverDeathRegistration {
                    binder, recipient, dispatcher: self.dispatcher.clone(),
                },
            ))),
        }
    }
}
