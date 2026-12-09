// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Narrow ObjectAnimator references; original targets are weak and listeners retain their owner.
use native_application_abi::{Reference, SharedReference};
use std::{ffi::c_void, marker::PhantomData};

pub(crate) type AcquireTarget = unsafe extern "C" fn(*const c_void, *mut bool, *mut Reference) -> *mut c_void;
pub(crate) type Get<T> = unsafe extern "C" fn(*const c_void, *const c_void, *mut T) -> *mut c_void;
pub(crate) type Set<T> = unsafe extern "C" fn(*const c_void, *const c_void, T) -> *mut c_void;

/// Original weak target and typed property operations. The name is borrowed
/// until the resident ObjectAnimator has copied it.
#[repr(C)]
pub struct Property<'name, T> {
    pub(super) callbacks: Reference,
    pub(super) acquire_target: AcquireTarget,
    pub(super) get: Get<T>,
    pub(super) set: Set<T>,
    pub(super) name: *const u16,
    pub(super) name_length: usize,
    pub(super) original_target: usize,
    borrowed_name: PhantomData<&'name [u16]>,
}

impl<'name, T> Property<'name, T> {
    /// Issues the original target, its identity and its property operations together.
    ///
    /// # Safety
    /// The acquiring operation must accept this weak target and return the exact
    /// rooted object accepted by both property operations. A cleared target reports
    /// absence. On failure it transfers one error and leaves the root unwritten.
    /// The code for all three operations must stay live through release.
    pub(crate) unsafe fn from_owner_parts(
        name: Option<&'name [u16]>,
        original_target: usize,
        callbacks: Reference,
        acquire_target: AcquireTarget,
        get: Get<T>,
        set: Set<T>,
    ) -> Self {
        Self {
            callbacks, acquire_target, get, set,
            name: name.map_or(std::ptr::null(), <[u16]>::as_ptr),
            name_length: name.map_or(0, <[u16]>::len),
            original_target,
            borrowed_name: PhantomData,
        }
    }
}

/// Original FloatProperty used at ObjectAnimator.ofFloat.
pub type FloatProperty<'name> = Property<'name, f32>;
/// Original IntProperty used at ObjectAnimator.ofInt and ofArgb.
pub type IntProperty<'name> = Property<'name, i32>;
#[repr(C)]
#[derive(Clone)]
pub struct Listener {
    pub(super) owner: SharedReference,
    pub(super) on_end: unsafe extern "C" fn(*const c_void) -> *mut c_void,
}

impl Listener {
    /// The callback must accept this same shared receiver through retirement.
    pub(crate) unsafe fn from_owner_parts(
        owner: SharedReference,
        on_end: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    ) -> Self {
        Self { owner, on_end }
    }
}
