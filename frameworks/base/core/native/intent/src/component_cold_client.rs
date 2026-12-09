// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same ComponentName public constructor, not an APP component implementation.
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::MaybeUninit};
impl super::ComponentName {
    /// Original Context/Class constructor. The same synchronous Context getter
    /// supplies its package at the original constructor point; no APP component
    /// identity is inferred from a requested XML name or temporary reference.
    pub fn new_context_class<F: FnOnce() -> Result<Option<Vec<u16>>, CallbackFailure>>(
        class: Option<&[u16]>,
        get_package: F,
    ) -> Result<Self, CallbackFailure> {
        type Receive = unsafe extern "C" fn(*mut c_void, *const u16, usize, bool) -> *mut c_void;
        // API: C:android.content.ComponentName#<init>(android.content.Context,Class<?>)
        unsafe extern "C" fn package<F: FnOnce() -> Result<Option<Vec<u16>>, CallbackFailure>>(
            data: *mut c_void,
            out: *mut c_void,
            receive: Receive,
        ) -> *mut c_void {
            let get = (*data.cast::<Option<F>>())
                .take()
                .expect("same synchronous original getter once");
            match get() {
                Ok(value) => receive(
                    out,
                    value
                        .as_ref()
                        .map_or(std::ptr::null(), |value| value.as_ptr()),
                    value.as_ref().map_or(0, Vec::len),
                    value.is_some(),
                ),
                Err(error) => error.into_owned_handle(),
            }
        }
        extern "C" {
            fn native_component_name_sdk_context_class(
                data: *mut c_void,
                package: unsafe extern "C" fn(*mut c_void, *mut c_void, Receive) -> *mut c_void,
                class: *const u16,
                length: usize,
                present: bool,
                out: *mut native_application_abi::Reference,
            ) -> *mut c_void;
        }
        let mut get = Some(get_package);
        let mut out = MaybeUninit::uninit();
        let failure = unsafe {
            native_component_name_sdk_context_class(
                (&mut get as *mut Option<F>).cast(),
                package::<F>,
                class.map_or(std::ptr::null(), <[u16]>::as_ptr),
                class.map_or(0, <[u16]>::len),
                class.is_some(),
                out.as_mut_ptr(),
            )
        };
        if failure.is_null() {
            Ok(unsafe { Self::from_owned_reference(out.assume_init()) })
        } else {
            Err(unsafe { CallbackFailure::from_owned_handle(failure) })
        }
    }
}
