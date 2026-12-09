// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Same-version transport for the original ActionMode and AbsListView listener.
use native_application_abi::Reference;
use std::ffi::c_void;

#[derive(Clone, Copy)]
#[repr(u32)]
pub(crate) enum Event {
    Create,
    Prepare,
    ItemClicked,
    Destroy,
    CheckedChanged,
}

#[repr(C)]
pub(crate) struct Listener {
    pub instance: Reference,
    pub invoke: Invoke,
}

pub(crate) type Invoke = unsafe extern "C" fn(
    *const c_void, Event, Option<&Reference>, Option<&Reference>, i32, i64, bool, &mut bool,
) -> *mut c_void;

/// Synchronous image argument for Activity's original Window callback.
#[repr(C)]
pub struct Starting<'a> {
    pub(crate) listener: &'a Listener,
    pub(crate) base: *const c_void,
    pub(crate) inherited: unsafe extern "C" fn(*const c_void, &mut bool, *mut Reference) -> *mut c_void,
}

#[derive(Clone, Copy)]
#[repr(u32)]
pub(crate) enum Operation { Finish, Invalidate, Title, Subtitle, CustomView }

#[derive(Clone, Copy)]
#[repr(u32)]
pub(crate) enum Property { TitleOptionalHint, TitleOptional, Type }
