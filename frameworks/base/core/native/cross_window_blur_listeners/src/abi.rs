// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Consumer identity and its independently owned MAIN registration.
use native_application_abi::{Reference,LocalFieldValue};
use std::ffi::c_void;
/// Canonical original Consumer identity/hash, independent of a registration carrier.
#[repr(C)]
#[derive(Clone,Copy)]
pub struct ListenerIdentity{
    pub(crate) identity:u64,
    pub(crate) hash:i32,
}
/// Self-owned callback data supplied at the actual registration boundary.
/// The SDK pairs the payload and its invocation before publishing the listener.
#[repr(C)]
#[derive(Clone)]
pub struct Listener{
    pub(crate) value:LocalFieldValue,
    pub(crate) key:ListenerIdentity,
    pub(crate) invoke:unsafe extern "C" fn(*const Reference,bool)->*mut c_void,
}
