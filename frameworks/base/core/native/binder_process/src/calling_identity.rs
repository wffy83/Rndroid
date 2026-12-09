// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Binder calling identity on the original libbinder IPCThreadState.
use std::{marker::PhantomData, rc::Rc};

extern "C" {
    fn native_binder_process_get_calling_uid() -> u32;
    fn native_binder_process_clear_calling_identity() -> i64;
    fn native_binder_process_restore_calling_identity(token: i64);
}

/// Original Binder.getCallingUid on this IPC thread, including local calls.
#[inline]
pub fn calling_uid() -> u32 {
    unsafe { native_binder_process_get_calling_uid() }
}

/// Clears the inbound transaction identity on the current Binder thread.
pub fn clear_calling_identity() -> i64 {
    unsafe { native_binder_process_clear_calling_identity() }
}

/// Restores the identity token on the thread where it was cleared.
pub fn restore_calling_identity(token: i64) {
    unsafe { native_binder_process_restore_calling_identity(token) }
}

/// Scoped clearance of the original thread's Binder calling identity.
pub struct BinderCallingIdentity {
    token: i64,
    _thread_affinity: PhantomData<Rc<()>>,
}

impl BinderCallingIdentity {
    /// Clears the inbound identity and retains its exact restoration token.
    pub fn clear() -> Self {
        Self { token: clear_calling_identity(), _thread_affinity: PhantomData }
    }
}

impl Drop for BinderCallingIdentity {
    fn drop(&mut self) {
        restore_calling_identity(self.token);
    }
}
