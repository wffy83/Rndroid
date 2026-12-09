// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/display/ColorFade.java
// Copyright (C) 2014 The Android Open Source Project

//! ColorFade construction, before prepare allocates any surface or GL resources.
use crate::display_service::local_service::DisplayManagerInternal;
use native_framework::native_surface_control_client::Transaction;

#[allow(dead_code)]
pub(in crate::display_service) struct ColorFade {
    transaction: Transaction,
    display_id: i32,
    display_manager: Option<DisplayManagerInternal>,
    tex_names: [i32; 1], tex_matrix: [f32; 16], proj_matrix: [f32; 16], gl_buffers: [i32; 2],
    vertices: Box<[f32; 8]>, tex_coords: Box<[f32; 8]>,
}
impl ColorFade {
    pub(in crate::display_service) fn new(display_id: i32) -> Self {
        // Original field initialization precedes the constructor's LocalServices lookup.
        let vertices = Box::new([0.0; 8]);
        let tex_coords = Box::new([0.0; 8]);
        let transaction = Transaction::new();
        let display_manager = DisplayManagerInternal::get();
        Self { transaction, display_id, display_manager, tex_names: [0; 1],
            tex_matrix: [0.0; 16], proj_matrix: [0.0; 16], gl_buffers: [0; 2], vertices, tex_coords }
    }
    pub(in crate::display_service) fn dismiss(&mut self) {
        // No prepare API is admitted yet: original mPrepared is false, so dismiss does nothing.
        // Adding prepare must pair its surface/GL cleanup here; this is not a prepared fallback.
    }
}
