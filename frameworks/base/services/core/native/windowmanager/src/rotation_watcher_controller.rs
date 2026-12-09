// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The WMS owner of applied and proposed rotation watcher registrations.

use crate::window_manager::wms_instance::WindowManagerService;
use binder::SpIBinder;
use native_framework::{
    native_binder_death::BinderDeathRecipient, native_handler_runtime::CallbackFailure,
};
use native_utf16::EncodeUtf16 as _;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, Weak};

struct DisplayRotationWatcher {
    binder: SpIBinder,
    owner_uid: u32,
    display_id: i32,
    death: Option<BinderDeathRecipient>,
}
#[allow(dead_code)]
struct ProposedRotationListener;

/// The one WMS-owned controller for applied and proposed rotation watcher registrations.
pub(in crate::window_manager) struct RotationWatcherController {
    service: Weak<WindowManagerService>,
    display_rotation_watchers: Mutex<Vec<DisplayRotationWatcher>>,
    proposed_rotation_listeners: Mutex<Vec<ProposedRotationListener>>,
    has_proposed_rotation_listeners: AtomicBool,
}

impl RotationWatcherController {
    /// Runs under the WMS global monitor, shared with initial rotation read, removal and death.
    pub(in crate::window_manager) fn register_display_rotation_watcher(&self, watcher: Option<SpIBinder>, display_id: i32)
        -> Result<(), CallbackFailure> {
        let binder = watcher.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut watchers = self.display_rotation_watchers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if watchers.iter().rev().any(|watcher| watcher.binder == binder) {
            return Err(native_throwable_sdk::illegal_argument_message(Some(
                &"Registering existed rotation watcher".to_utf16_vec())));
        }
        let death = if binder.is_remote() {
            let service = self.service.clone();
            let watched = binder.clone();
            let recipient = BinderDeathRecipient::new_fallible(move |_| {
                if let Some(service) = service.upgrade() {
                    service.remove_rotation_watcher(Some(&watched))?;
                }
                Ok(())
            });
            if let Err(error) = recipient.link(&binder) {
                return if error.is_remote_failure() {
                    Ok(())
                } else {
                    Err(native_framework::native_binder_failure_sdk::status_to_callback_failure(
                        error.original_link_exception_status()))
                };
            }
            Some(recipient)
        } else {
            None
        };
        watchers.push(DisplayRotationWatcher {
            binder, owner_uid: binder::ThreadState::get_calling_uid(), display_id, death,
        });
        Ok(())
    }

    pub(in crate::window_manager) fn remove_rotation_watcher(&self, watcher: Option<&SpIBinder>)
        -> Result<(), CallbackFailure> {
        let binder = watcher.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let removed = {
            let mut watchers = self.display_rotation_watchers.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            watchers.iter().rposition(|watcher| &watcher.binder == binder)
                .map(|index| watchers.remove(index))
        };
        if let Some(removed) = removed {
            if let Some(death) = removed.death {
                death.unlink(&removed.binder).map_err(|error|
                    native_framework::native_binder_failure_sdk::status_to_callback_failure(
                        error.unlink_exception_status()))?;
            }
        }
        Ok(())
    }

    pub(in crate::window_manager) fn has_proposed_rotation_listeners(&self) -> bool {
        self.has_proposed_rotation_listeners.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub(in crate::window_manager) fn dispatch_display_rotation_change(&self, display_id: i32, rotation: i32)
        -> Result<(), CallbackFailure> {
        use native_framework::native_binder_failure_sdk as wire;
        let watchers: Vec<_> = self.display_rotation_watchers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).iter().rev()
            .filter(|watcher| watcher.display_id == display_id)
            .map(|watcher| watcher.binder.clone()).collect();
        for watcher in watchers {
            let result = wire::transact_with_descriptor(&watcher,
                &"android.view.IRotationWatcher".to_utf16_vec(),
                binder::binder_impl::FIRST_CALL_TRANSACTION, binder::binder_impl::FLAG_ONEWAY,
                false, |mut parcel| wire::write_int(&mut parcel, rotation));
            if let Err(failure) = result {
                if !failure.remote_exception { return Err(failure.failure); }
            }
        }
        Ok(())
    }
    pub(in crate::window_manager) fn dispatch_proposed_rotation(&self,
        _display: &Arc<crate::window_manager::display_content::DisplayContent>, _rotation: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        // No proposed watcher can yet be published by the existing WMS Binder owner.
        // Keep a future positive registration explicit instead of inventing callbacks.
        Err(native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Unsupported, "registered proposed-rotation watcher dispatch is not paired")))
    }
    /// Allocates the two original ArrayLists and volatile false flag before storing WMS.
    pub(in crate::window_manager) fn new(service: &Arc<WindowManagerService>) -> Arc<Self> {
        Arc::new(Self {
            service: Arc::downgrade(service),
            display_rotation_watchers: Mutex::new(Vec::new()),
            proposed_rotation_listeners: Mutex::new(Vec::new()),
            has_proposed_rotation_listeners: AtomicBool::new(false),
        })
    }
}

impl RotationWatcherController {
    pub(in crate::window_manager) fn dump_anr(&self, writer: &native_framework::native_fast_print_writer::FastPrintWriter<'_>)
        -> Result<(), CallbackFailure> {
        let watchers = self.display_rotation_watchers.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !watchers.is_empty() {
            let mut line = String::from("  mDisplayRotationWatchers: [");
            for watcher in watchers.iter().rev() {
                use std::fmt::Write as _;
                write!(&mut line, " {}->{}", watcher.owner_uid, watcher.display_id)
                    .expect("writing to String cannot fail");
            }
            line.push(']');
            writer.println(Some(&line.to_utf16_vec()))?;
        }
        if self.has_proposed_rotation_listeners() {
            return Err(crate::window_manager::display_area::ordering_failure(
                "RotationWatcherController proposed watcher dump is not paired"));
        }
        Ok(())
    }
}
