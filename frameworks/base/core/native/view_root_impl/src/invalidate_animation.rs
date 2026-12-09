// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original InvalidateOnAnimationRunnable no-rectangle View list, as consumed
//! by ProgressBar.drawTrack. The rect overload/InvalidateInfo producer is not
//! published by this family and is not replaced by a successful empty path.
use super::ViewRootImpl;
use native_application_abi::Reference;
use native_handler_runtime::{CallbackFailure, ObjectToken};
use crate::native_view::ViewReference;
use std::sync::Arc;

mod targets;

struct Target { view: ViewReference, identity: ObjectToken }

#[derive(Default)]
pub(super) struct Invalidation {
    // The Runnable's original synchronized(this), separate from Root's monitor.
    // The Mutex protects storage only; callbacks and final drops run outside it.
    monitor: Arc<native_monitor_client::Monitor>,
    posted: bool,
    // These real fields own the SAME admitted physical View leases, including
    // duplicates and an unvisited temp suffix. They do not publish a field graph.
    targets: targets::Targets<Target>,
}

impl ViewRootImpl {
    pub(super) fn add_invalidate_on_animation(&self, reference: &Reference)
        -> Result<(), CallbackFailure> {
        let view = unsafe { ViewReference::from_borrowed_reference(reference) }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let identity = view.object_token()?;
        let monitor = self.invalidate_animation.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).monitor.clone();
        {
            let _monitor = monitor.enter();
            {
                let mut fields = self.invalidate_animation.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                fields.targets.pending.try_reserve(1)
                    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
                fields.targets.pending.push(Some(Target { view: view.clone(), identity }));
            }
            let posted = self.invalidate_animation.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).posted;
            if !posted {
                let source = self.rooted().source_reference()?;
                self.choreographer.get().expect("original Choreographer assigned")
                    .post_callback_with_source(1, &self.invalidate_animation_runnable, &source)?;
                // A failed post retains the admitted View, with posted=false.
                self.invalidate_animation.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).posted = true;
            }
        }
        // Original addView notifies the same renderer outside its Monitor.
        unsafe { self.notify_renderer_callback_pending() }
    }

    pub(super) fn remove_invalidate_on_animation(&self, identity: ObjectToken)
        -> Result<(), CallbackFailure> {
        let monitor = self.invalidate_animation.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).monitor.clone();
        let (result, retired, source) = {
            let _monitor = monitor.enter();
            let (retired, cancel) = {
                let mut fields = self.invalidate_animation.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let retired = fields.targets.remove_first(|target| target.identity == identity);
                (retired, fields.posted && fields.targets.pending.is_empty())
            };
            let (result, source) = if cancel {
                // Cancellation may retire the last queued Root source. Keep the
                // same Root across that acceptance and its release/RETURN.
                match self.rooted().source_reference() {
                    Err(error) => (Err(error), None),
                    Ok(source) => {
                        let result = self.choreographer.get().expect("original Choreographer assigned")
                            .remove_callbacks(1, &self.invalidate_animation_runnable);
                        if result.is_ok() {
                            self.invalidate_animation.lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner).posted = false;
                        }
                        (result, Some(source))
                    }
                }
            } else { (Ok(()), None) };
            (result, retired, source)
        };
        // Do not retire an actual View or its code under either lock; success and
        // failure share the same order.
        drop(retired); drop(source);
        result
    }

    pub(super) unsafe fn run_invalidate_on_animation(&self) -> Result<(), CallbackFailure> {
        let monitor = self.invalidate_animation.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).monitor.clone();
        let (count, mut retired, tail) = {
            let _monitor = monitor.enter();
            let mut fields = self.invalidate_animation.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.posted = false;
            fields.targets.begin().map_err(|_| native_throwable_sdk::out_of_memory_failure())?
        };
        retired.clear(); drop(tail);
        self.invalidate_animation.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .targets.reuse_storage(&mut retired);
        drop(retired);
        for index in 0..count {
            // Java re-reads mTempViews on every iteration, also after reentry.
            let view = self.invalidate_animation.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .targets.current(index).map(|target| target.view.clone())
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let allocation = view.allocation()?;
            allocation.invalidate()?;
            // Only success clears the CURRENT slot, even if a reentrant run
            // replaced it. Keep the selected receiver/code through the call.
            let retired = self.invalidate_animation.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .targets.clear_current(index);
            drop(retired);
            drop(allocation); drop(view);
        }
        // No finally clears unvisited entries on a thrown View callback. The
        // existing Choreographer source guard retains this same Root on CF.
        Ok(())
    }
}
