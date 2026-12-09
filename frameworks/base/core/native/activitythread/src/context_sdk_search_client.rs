// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Context.getSystemService(SearchManager.class), same cached object.
use super::Context;
use native_handler_runtime::CallbackFailure;
use native_search_manager_client::SearchManager;
use std::ffi::c_void;
extern "C" {
    fn native_context_sdk_search_manager(context: *const c_void, output: *mut SearchManager,
        present: *mut bool) -> *mut c_void;
}
impl Context {
    /// Original nullable service fetch, distinct from a real SearchManager whose
    /// getGlobalSearchActivity legitimately returns null.
    pub fn search_manager(&self) -> Result<Option<SearchManager>, CallbackFailure> {
        let mut value = std::mem::MaybeUninit::uninit();
        let mut present = false;
        let failure = unsafe { native_context_sdk_search_manager(self.base.object.as_ptr(),
            value.as_mut_ptr(), &mut present) };
        if !failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(failure) }); }
        Ok(present.then(|| unsafe { value.assume_init() }))
    }
}
