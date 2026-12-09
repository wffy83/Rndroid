// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless client of the one AndroidX LifecycleRegistry shared owner.
use native_handler_runtime::CallbackFailure;
use std::ffi::c_void;
use std::ptr::NonNull;
pub use native_androidx_lifecycle_abi::{Event, State};

extern "C" {
    fn native_androidx_lifecycle_registry_create() -> *const c_void;
    fn native_androidx_lifecycle_registry_retain(registry: *const c_void);
    fn native_androidx_lifecycle_registry_release(registry: *const c_void);
    fn native_androidx_lifecycle_registry_state(registry: *const c_void) -> u32;
    fn native_androidx_lifecycle_registry_event(registry: *const c_void, event: u32) -> *mut c_void;
}

/// Original per-Service registry, retained by Dispatcher and its pending Runnables.
pub struct Registry(NonNull<c_void>);
unsafe impl Send for Registry {}
unsafe impl Sync for Registry {}
impl Registry {
    pub fn new() -> Self {
        Self(NonNull::new(unsafe { native_androidx_lifecycle_registry_create() }.cast_mut())
            .expect("LifecycleRegistry allocation"))
    }
    pub fn handle_event(&self, event: Event) -> Result<(), CallbackFailure> {
        let error = unsafe { native_androidx_lifecycle_registry_event(self.0.as_ptr(), event as u32) };
        if error.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(error) }) }
    }
    pub fn state(&self) -> State {
        match unsafe { native_androidx_lifecycle_registry_state(self.0.as_ptr()) } {
            0 => State::Destroyed, 1 => State::Initialized, 2 => State::Created,
            3 => State::Started, 4 => State::Resumed, _ => unreachable!("invalid Lifecycle state"),
        }
    }
}
impl Default for Registry { fn default() -> Self { Self::new() } }
impl Clone for Registry {
    fn clone(&self) -> Self {
        unsafe { native_androidx_lifecycle_registry_retain(self.0.as_ptr()) };
        Self(self.0)
    }
}
impl Drop for Registry {
    fn drop(&mut self) { unsafe { native_androidx_lifecycle_registry_release(self.0.as_ptr()) }; }
}
