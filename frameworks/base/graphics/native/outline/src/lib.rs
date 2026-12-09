// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/graphics/java/android/graphics/Outline.java
// Copyright (C) 2014 The Android Open Source Project

//! The original shared Outline object and selected rectangle/path operations.
//! Each operation borrows only its own fields. Provider callbacks receive the
//! same object, never an outer &mut/Mutex loan or a per-invocation replacement.

#[cfg(not(native_framework_libcore))]
extern crate self as native_graphics_outline;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;

use crate::native_rect::Rect;
use std::sync::Mutex;
pub mod sdk;

/// Original fields copied by RenderNode after the real provider returns.
/// This is a synchronous value read, not an object/cache or an editable owner.
#[derive(Clone, Copy)]
pub struct OutlineSnapshot {
    /// Original MODE_EMPTY, MODE_ROUND_RECT or MODE_PATH.
    pub mode: i32,
    /// The same mutable Outline.mRect member, initially empty.
    pub rect: Rect,
    /// Original RADIUS_UNDEFINED is negative infinity, not zero.
    pub radius: f32,
    /// Original mAlpha has Java's zero field initializer.
    pub alpha: f32,
}
struct Fields {
    snapshot: OutlineSnapshot,
    // Original private mPath: allocated lazily once, then set/rewind in place.
    path: Option<crate::native_graphics_path::Path>,
}
/// Original Outline allocation. Its private Path retains its native identity
/// across setPath, setEmpty and round-rectangle replacement.
pub struct Outline { fields: Mutex<Fields> }
impl Default for Outline {
    fn default() -> Self {
        Self { fields: Mutex::new(Fields { snapshot: OutlineSnapshot {
            mode: 0, rect: Rect::default(), radius: f32::NEG_INFINITY, alpha: 0.0,
        }, path: None }) }
    }
}
impl Outline {
    /// Original setEmpty leaves the alpha unchanged.
    pub fn set_empty(&self) {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(path) = fields.path.as_mut() { path.rewind(); }
        fields.snapshot.mode = 0;
        fields.snapshot.rect = Rect::default();
        fields.snapshot.radius = f32::NEG_INFINITY;
    }
    /// Original empty mode test; a transparent round rectangle is not empty.
    pub fn is_empty(&self) -> bool {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).snapshot.mode == 0
    }
    /// Original setAlpha neither clamps nor rejects the float.
    pub fn set_alpha(&self, alpha: f32) {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).snapshot.alpha = alpha;
    }
    /// Original setRect delegates to setRoundRect with a zero radius.
    pub fn set_rect(&self, rect: Rect) { self.set_round_rect(rect, 0.0); }
    /// Original empty-coordinate guard precedes assignment; radius is unchanged
    /// by validation and is not clamped by Outline itself.
    pub fn set_round_rect(&self, rect: Rect, radius: f32) {
        if rect.left >= rect.right || rect.top >= rect.bottom { self.set_empty(); return; }
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.snapshot.mode == 2 {
            if let Some(path) = fields.path.as_mut() { path.rewind(); }
        }
        fields.snapshot.mode = 1;
        fields.snapshot.rect = rect;
        fields.snapshot.radius = radius;
    }
    /// Original setOval: empty bounds clear geometry, a circle is represented
    /// as a round rect, and a noncircle rewinds/reuses this same private Path.
    pub fn set_oval(&self, rect: Rect) -> Result<(), String> {
        if rect.left >= rect.right || rect.top >= rect.bottom {
            self.set_empty();
            return Ok(());
        }
        let width = rect.right.wrapping_sub(rect.left);
        let height = rect.bottom.wrapping_sub(rect.top);
        if width == height {
            self.set_round_rect(rect, height as f32 / 2.0);
            return Ok(());
        }
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        match fields.path.as_mut() {
            Some(path) => path.rewind(),
            None => fields.path = Some(crate::native_graphics_path::Path::new()?),
        }
        fields.snapshot.mode = 2;
        fields.path.as_mut().expect("original mPath assigned before MODE_PATH")
            .add_oval([rect.left as f32, rect.top as f32, rect.right as f32, rect.bottom as f32],
                crate::native_graphics_path::Direction::Clockwise);
        fields.snapshot.rect = Rect::default();
        fields.snapshot.radius = f32::NEG_INFINITY;
        Ok(())
    }
    /// API 34's setConvexPath delegates to setPath without rejecting concavity.
    /// The source is copied into this Outline's same lazily allocated mPath.
    pub fn set_path(&self, source: &crate::native_graphics_path::Path) -> Result<(), String> {
        if source.is_empty() { self.set_empty(); return Ok(()); }
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if fields.path.is_none() { fields.path = Some(crate::native_graphics_path::Path::new()?); }
        fields.snapshot.mode = 2;
        fields.path.as_mut().expect("original mPath allocated before MODE_PATH").set(source);
        fields.snapshot.rect = Rect::default();
        fields.snapshot.radius = f32::NEG_INFINITY;
        Ok(())
    }
    /// Synchronous same-owner HWUI copy of the current original outline state.
    /// The callback may only copy staging geometry; it must not call providers,
    /// mutate this Outline or retain the private Path pointer.
    pub fn with_render_node_state<T>(&self,
        copy: impl FnOnce(OutlineSnapshot, Option<&mut crate::native_graphics_path::Path>) -> T) -> T {
        let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let snapshot = fields.snapshot;
        copy(snapshot, fields.path.as_mut())
    }
    /// Original field read for the synchronous HWUI value-copy boundary. It is
    /// deliberately performed after provider/reentrant work, not before it.
    pub fn snapshot(&self) -> OutlineSnapshot {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).snapshot
    }
}
