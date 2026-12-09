// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/ViewRootImpl.java
// Copyright (C) 2006 The Android Open Source Project

//! ViewRootImpl.ActivityConfigCallback's owner-local identity and whole-record lease.
//! Callback dispatch is implemented by the original ActivityThread receiver, not a new authority.
use std::{rc::Rc, sync::{Arc, Mutex, PoisonError}};
use crate::native_configuration::ConfigurationReference;
use native_handler_runtime::CallbackFailure;
use crate::native_handler_runtime_owner::{MainQueueLocalBinding, MainQueueLocalLease};

/// The original callback's record capture. This is not a generic payload or state registry.
pub trait ActivityConfigCallbackRecordLink {
    /// Retains the same original ActivityClientRecord while an outward reference exists.
    fn retain_record(&self) -> Option<Rc<dyn ActivityConfigCallbackRecord>>;

    /// Original ActivityClientRecord.init receiver, called synchronously on this
    /// callback's actual thread. An outward reference roots the record throughout.
    fn on_configuration_changed(&self, override_config: &ConfigurationReference,
        new_display_id: i32) -> Result<(), CallbackFailure>;
}

/// Only the original record supplies its one init-created callback identity.
pub trait ActivityConfigCallbackRecord {
    /// Returns that same identity, not a token lookup or another callback/Activity.
    fn activity_config_callback_binding(&self) -> ActivityConfigCallbackBinding;
}

/// Owner-owned callback identity. Its only record back-edge is the original internal GC cycle.
#[derive(Clone)]
pub struct ActivityConfigCallbackBinding(Arc<CallbackBinding>);

struct CallbackBinding {
    // This portable member carries the same original Rc without exposing it off-owner.
    // The link retains only its original Weak<Record>; it does not root the whole Record.
    link: MainQueueLocalLease<dyn ActivityConfigCallbackRecordLink>,
    // ActivityThread owns the published strong root. Outward references can
    // clone that root on any Looper without borrowing the underlying Rc.
    record: Mutex<Option<MainQueueLocalBinding<dyn ActivityConfigCallbackRecord>>>,
    // Actual allocation identity, independent of this transport's capability allocation.
    identity: usize,
}

impl ActivityConfigCallbackBinding {
    /// Called once by ActivityClientRecord.init with its same-record link.
    /// # Safety
    /// Runs on this actual Record's published main queue. Every link/Record operation
    /// remains there; other threads may only clone or drop the opaque binding.
    pub unsafe fn new(link: Rc<dyn ActivityConfigCallbackRecordLink>) -> Self {
        let identity = Rc::as_ptr(&link).cast::<()>() as usize;
        Self(Arc::new(CallbackBinding {
            link: MainQueueLocalLease::from_main_rc(link),
            record: Mutex::new(None),
            identity,
        }))
    }

    /// Compares the actual callback allocation, independent of how many outward leases exist.
    pub fn same_instance(&self, other: &Self) -> bool {
        self.0.identity == other.0.identity
    }

    /// Roots the whole record for a real outward Window/ViewRoot reference.
    /// An inward binding by itself must never be exposed as an outward callback lease.
    /// Main can also root a record held by the active launch or destroy call.
    /// A different Looper may only promote an already issued opaque root.
    pub fn retain(&self) -> Option<ActivityConfigCallbackReference> {
        let mut binding = self.0.record.lock().unwrap_or_else(PoisonError::into_inner);
        let record = match binding.as_ref().and_then(MainQueueLocalBinding::rooted) {
            Some(record) => record,
            None => {
                let record = self.0.link.try_borrow_on_owner().ok()?.retain_record()?;
                assert!(self.same_instance(&record.activity_config_callback_binding()));
                // The checked borrow establishes the same MAIN owner required by the Rc.
                let record = unsafe { MainQueueLocalLease::from_main_rc(record) };
                *binding = Some(record.inward_binding());
                record
            }
        };
        Some(ActivityConfigCallbackReference { binding: self.clone(), _record: record })
    }
}

/// Outward callback reference; this owns the whole same record, including its current APP/image.
#[derive(Clone)]
pub struct ActivityConfigCallbackReference {
    binding: ActivityConfigCallbackBinding,
    // Outward/queued roots remain strong through release; the original queue retires
    // the same Rc on its owner even if the last opaque SDK lease drops elsewhere.
    _record: MainQueueLocalLease<dyn ActivityConfigCallbackRecord>,
}

impl ActivityConfigCallbackReference {
    /// Same callback identity; cloning a reference never creates another record or callback.
    pub fn same_instance(&self, other: &Self) -> bool { self.binding.same_instance(&other.binding) }

    /// Only internal Record/Activity/PhoneWindow ownership uses this non-rooting back-edge.
    /// Every escaping Window/PhoneWindow/ViewRoot handle must separately retain self.
    pub fn inward_binding(&self) -> ActivityConfigCallbackBinding { self.binding.clone() }

    /// Calls the actual same-record ActivityThread receiver, not an identity probe.
    /// The original record and APP/image remain strong until both success and error
    /// have returned; no Handler hop, token lookup or configuration Parcel copy occurs.
    /// # Safety
    /// Invoke on the same original main queue as the captured Record. The opaque
    /// reference permits transport/retirement, not off-thread callback execution.
    pub unsafe fn on_configuration_changed(&self, override_config: &ConfigurationReference,
        new_display_id: i32) -> Result<(), CallbackFailure> {
        self.binding.0.link.try_borrow_on_owner().map_err(CallbackFailure::new)?
            .on_configuration_changed(override_config, new_display_id)
    }
}
