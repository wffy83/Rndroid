// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Drawable's original framework resource identifiers, generated from the platform R source.

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_drawable_r;

include!(concat!(env!("OUT_DIR"), "/native_graphics_drawable_r.rs"));
