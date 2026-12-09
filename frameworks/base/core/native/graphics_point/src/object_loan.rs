// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Point owner issues loans to its same canonical Arc<Mutex<Point>>.
use crate::native_graphics_point_client::Point;
use native_application_abi::{Reference, SharedReference};
use crate::native_graphics_point_sdk::PointLoan;
use std::{ffi::c_void, sync::{Arc, Mutex}};

/// Retain the same represented Point object; no second coordinate storage.
pub fn loan(point: &Arc<Mutex<Point>>) -> PointLoan {
    PointLoan { object: unsafe { SharedReference::from_owned(Reference::from_class_parts( Arc::into_raw(point.clone()).cast(),
        retain, release, REFERENCE_CLASS.identity())) }, x, y, equals }
}
/// Acquire only this original owner's canonical loan, for its same Point.set
/// API. No other owner casts or reconstructs a Point from a coordinate DTO.
pub fn acquire(reference:&Reference)->Option<Arc<Mutex<Point>>>{
    if !reference.has_class(REFERENCE_CLASS.identity()){return None;}
    unsafe{Arc::increment_strong_count(reference.as_ptr().cast::<Mutex<Point>>());
        Some(Arc::from_raw(reference.as_ptr().cast::<Mutex<Point>>()))}
}
// API: F:android.graphics.Point#x, F:android.graphics.Point#y
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Mutex<Point>>()); }
// API: F:android.graphics.Point#x, F:android.graphics.Point#y
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<Mutex<Point>>())); }
// API: F:android.graphics.Point#x
unsafe extern "C" fn x(data: *const c_void) -> i32 {
    (*data.cast::<Mutex<Point>>()).lock().unwrap_or_else(std::sync::PoisonError::into_inner).x
}
// API: F:android.graphics.Point#y
unsafe extern "C" fn y(data: *const c_void) -> i32 {
    (*data.cast::<Mutex<Point>>()).lock().unwrap_or_else(std::sync::PoisonError::into_inner).y
}
// API: M:java.lang.Object#equals(Object)
unsafe extern "C" fn equals(data: *const c_void, other: *const Reference) -> bool {
    let Some(other) = other.as_ref() else { return false; };
    if std::ptr::eq(data, other.as_ptr()) { return true; }
    if !other.has_class(REFERENCE_CLASS.identity()) { return false; }
    // Original x comparison precedes y; do not retain both field guards or
    // compare a copied Point, which could deadlock on the same allocation.
    x(data) == x(other.as_ptr()) && y(data) == y(other.as_ptr())
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
