// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! The original per-Task animation finish registry, operated under ATMS mGlobalLock.

use crate::window_manager::activity_record::ActivityRecord;
use native_framework::native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex};

pub(in crate::window_manager) trait DeferredAnimationFinish: Send + Sync {
    fn run(&self) -> Result<(), CallbackFailure>;
}
struct Fields {
    animating: Vec<Arc<ActivityRecord>>,
    finished: Vec<(Arc<ActivityRecord>, Arc<dyn DeferredAnimationFinish>)>,
    temporary: Vec<Arc<dyn DeferredAnimationFinish>>,
    ending: bool,
}
pub(in crate::window_manager) struct AnimatingActivityRegistry(Mutex<Fields>);
impl AnimatingActivityRegistry {
    pub(in crate::window_manager) fn new() -> Arc<Self> {
        Arc::new(Self(Mutex::new(Fields {
            animating: Vec::new(), finished: Vec::new(), temporary: Vec::new(), ending: false,
        })))
    }
    pub(in crate::window_manager) fn notify_finished(&self, activity: &ActivityRecord) -> Result<(), CallbackFailure> {
        let (animating, finished, empty) = {
            let mut fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let animating = fields.animating.iter().position(|record| std::ptr::eq(record.as_ref(), activity))
                .map(|index| fields.animating.remove(index));
            let finished = fields.finished.iter().position(|(record, _)| std::ptr::eq(record.as_ref(), activity))
                .map(|index| fields.finished.remove(index));
            (animating, finished, fields.animating.is_empty())
        };
        drop(animating);
        drop(finished);
        if empty { self.end_deferring_finished()?; }
        Ok(())
    }
    fn end_deferring_finished(&self) -> Result<(), CallbackFailure> {
        let removed = {
            let mut fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if fields.ending { return Ok(()); }
            fields.ending = true;
            let callbacks: Vec<_> = fields.finished.iter().rev().map(|(_, callback)| callback.clone()).collect();
            fields.temporary.extend(callbacks);
            std::mem::take(&mut fields.finished)
        };
        struct Ending<'a>(&'a AnimatingActivityRegistry);
        impl Drop for Ending<'_> {
            fn drop(&mut self) {
                self.0.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).ending = false;
            }
        }
        let _ending = Ending(self);
        drop(removed);
        let count = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).temporary.len();
        for index in (0..count).rev() {
            let callback = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .temporary[index].clone();
            callback.run()?;
        }
        let removed = {
            let mut fields = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            std::mem::take(&mut fields.temporary)
        };
        drop(removed);
        Ok(())
    }
}

impl AnimatingActivityRegistry {
    /// Original report reads the real collections; no animation producer is synthesized.
    pub(in crate::window_manager) fn dump_anr(&self,writer:&native_framework::native_fast_print_writer::FastPrintWriter<'_>,header:&str,prefix:&[u16])
        ->Result<(),CallbackFailure>{
        use crate::window_manager::wms_instance::anr_diagnostics::{print,print_str,line_str};
        let empty={let fields=self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.animating.is_empty()&&fields.finished.is_empty()};
        if empty{return Ok(());}
        print(writer,prefix)?;line_str(writer,header)?;
        let mut inner=prefix.to_vec();inner.extend([32,32]);
        print(writer,&inner)?;print_str(writer,"mAnimatingActivities=")?;
        let empty=self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).animating.is_empty();
        if !empty{return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,"AnimatingActivityRegistry original nonempty ArraySet diagnostic is not paired")));}
        line_str(writer,"{}")?;
        print(writer,&inner)?;print_str(writer,"mFinishedTokens=")?;
        let empty=self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).finished.is_empty();
        if !empty{return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,"AnimatingActivityRegistry original nonempty Runnable/ArrayMap diagnostic is not paired")));}
        line_str(writer,"{}")
    }
}
