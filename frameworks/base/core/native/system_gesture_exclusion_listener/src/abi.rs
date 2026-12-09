// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Finite original Stub declaration; all lifetime operations use the same issuer.
use native_application_abi::{Reference, SharedReference};
use std::ffi::c_void;
#[repr(C)]
#[derive(Clone)]
/// Constructor-issued resident finite override and independent enclosing/code lifetimes.
pub(crate) struct Declaration {
    /// Same actual declaring listener object, with only an inward enclosing edge.
    pub object: SharedReference,
    /// Acquires the same listener's complete original outer root into exclusive owned output.
    pub root: unsafe extern "C" fn(*const c_void,*mut SharedReference)->*mut c_void,
    /// Original onSystemGestureExclusionChanged with the same nullable Region objects.
    pub changed: unsafe extern "C" fn(*const c_void,i32,*const Reference,*const Reference)->*mut c_void,
    /// Independent image lease, released after the declared callback object.
    pub _image: SharedReference,
}
