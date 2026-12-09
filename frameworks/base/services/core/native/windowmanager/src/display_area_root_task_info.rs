// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TaskDisplayArea.getRootTask lookup of its SAME retained cache.
use super::*;
impl TaskDisplayArea{
    pub(in crate::window_manager) fn root_task_for_info(&self,mode:i32,kind:i32)->Result<Option<Arc<Task>>,CallbackFailure>{
        let cached=if kind==2{self.root_home_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()}
            else if mode==2{self.root_pinned_task.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()}
            else{return Err(ordering_failure("TaskDisplayArea getRootTask non-HOME/non-PINNED predicate is outside selected caller"));};
        cached.map(|same|same.as_task().ok_or_else(||ordering_failure("cached root Task declaring class mismatch"))).transpose()
    }
}
