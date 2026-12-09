// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Context.getSystemService(SearchManager.class), using its actual cache.
use super::super::NativeApplicationContext;
use native_search_manager_client::SearchManager;
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;

/// Returns this Context's cached SearchManager and its original outward ManagerLease.
/// A true missing service is distinct from a nonnull manager with a null query result.
/// # Safety
/// context is the live Frame-issued ContextImpl API payload; present is writable,
/// and output is exclusive uninitialized SearchManager storage. A nonnull result
/// transfers exactly one original lease; null/failure never initializes output.
// API: M:android.content.Context#getSystemService(Class<T>)
#[no_mangle]
pub unsafe extern "C" fn native_context_sdk_search_manager(context:*const c_void,
    output:*mut SearchManager,present:*mut bool)->*mut c_void{
    present.write(false);
    let result=(||{
        let context=context.cast::<NativeApplicationContext>().as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if let Some(manager)=context.search_manager()?{
            output.write(manager.into_sdk());
            present.write(true);
        }
        Ok::<_,CallbackFailure>(())
    })();
    result.err().map_or(std::ptr::null_mut(),CallbackFailure::into_owned_handle)
}
