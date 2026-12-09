// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/database/DataSetObservable.java
//   Copyright (C) 2007 The Android Open Source Project
// frameworks/base/core/java/android/database/DataSetObserver.java
//   Copyright (C) 2007 The Android Open Source Project

//! android.database.DataSetObserver and DataSetObservable.
//!
//! DataSetObservable owns the same Observable list. A slot retains its
//! observer until unregister, unregisterAll or destruction of the list.
//! Notification takes a fresh slot loan under the recursive list monitor.
//! A View observer owns only a back-reference to its observing View.

use super::{null_observer, Observable, Observer};
use native_handler_runtime::CallbackFailure;
use std::sync::Arc;

pub(crate) trait DataSetObserver: Send + Sync {
    fn on_changed(&self) -> Result<(), CallbackFailure> {
        Ok(())
    }

    fn on_invalidated(&self) -> Result<(), CallbackFailure> {
        Ok(())
    }

    fn equals(&self, other: &dyn DataSetObserver) -> Result<bool, CallbackFailure> {
        Ok(std::ptr::eq(
            std::ptr::from_ref(self).cast::<()>(),
            std::ptr::from_ref(other).cast::<()>(),
        ))
    }

    /// The declaring observer's Object.toString, including a nullable override.
    fn object_to_string(&self) -> Result<Option<Vec<u16>>, CallbackFailure>;
}

pub(crate) struct DataSetObservable {
    /// Observable superclass / owned / retains registrations / final drop.
    observable: Observable,
}

impl DataSetObservable {
    pub(crate) fn new() -> Self {
        Self { observable: Observable::new() }
    }

    pub(crate) fn register_observer(
        &self,
        observer: Option<&Arc<dyn DataSetObserver>>,
    ) -> Result<(), CallbackFailure> {
        let observer = observer.ok_or_else(null_observer)?;
        self.observable.register_entry(
            |entry| same_observer(observer.as_ref(), entry),
            || Ok(Arc::new(Observer::DataSet(observer.clone()))),
            || registration_error(observer.as_ref(), " is already registered."),
        )
    }

    pub(crate) fn unregister_observer(
        &self,
        observer: Option<&Arc<dyn DataSetObserver>>,
    ) -> Result<(), CallbackFailure> {
        let observer = observer.ok_or_else(null_observer)?;
        self.observable.unregister_entry(
            |entry| same_observer(observer.as_ref(), entry),
            || registration_error(observer.as_ref(), " was not registered."),
        )
    }

    pub(crate) fn unregister_all(&self) -> Result<(), CallbackFailure> {
        self.observable.unregister_all()
    }

    pub(crate) fn notify_changed(&self) -> Result<(), CallbackFailure> {
        self.notify(|observer| observer.on_changed())
    }

    pub(crate) fn notify_invalidated(&self) -> Result<(), CallbackFailure> {
        self.notify(|observer| observer.on_invalidated())
    }

    fn notify(
        &self,
        deliver: impl Fn(&dyn DataSetObserver) -> Result<(), CallbackFailure>,
    ) -> Result<(), CallbackFailure> {
        let _monitor = self.observable.observers.monitor().enter();
        for index in (0..self.observable.observers.size()).rev() {
            self.observable.visit_entry(index, |entry| {
                let Observer::DataSet(observer) = entry else {
                    unreachable!("DataSetObservable owns its registrations");
                };
                deliver(observer.as_ref())
            })?;
        }
        Ok(())
    }
}

fn same_observer(
    incoming: &dyn DataSetObserver,
    entry: &Observer,
) -> Result<bool, CallbackFailure> {
    let Observer::DataSet(registered) = entry else {
        unreachable!("DataSetObservable owns its registrations");
    };
    incoming.equals(registered.as_ref())
}

fn registration_error(
    observer: &dyn DataSetObserver,
    suffix: &str,
) -> Result<CallbackFailure, CallbackFailure> {
    let text = observer.object_to_string()?;
    let null: [u16; 4] = [b'n'.into(), b'u'.into(), b'l'.into(), b'l'.into()];
    let text = text.as_deref().unwrap_or(&null);
    let mut message = Vec::new();
    message.try_reserve_exact("Observer ".len() + text.len() + suffix.len())
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    message.extend("Observer ".encode_utf16());
    message.extend_from_slice(text);
    message.extend(suffix.encode_utf16());
    Ok(native_throwable_sdk::illegal_state_message(Some(&message)))
}
