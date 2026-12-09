// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/libs/WindowManager/Shell/src/com/android/wm/shell/pip/PipBoundsState.java
// Copyright (C) 2020 The Android Open Source Project

//! Original PipBoundsState fields/resource ctor and same initial aspect-ratio assignment.
use crate::{
    display_layout::context_resources,
    pip_display_layout_state::PipDisplayLayoutState,
    pip_size_spec_handler::{resources, PipSizeSpecHandler},
};
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use once_cell::sync::OnceCell;
use std::sync::{
    atomic::{AtomicI32, AtomicU32, Ordering},
    Arc, Mutex,
};
struct PipReentryState {
    _size: Option<native_size_sdk::Size>,
    _snap_fraction: f32,
}
type MinimalSizeCallback = dyn Fn() -> Result<(), CallbackFailure> + Send + Sync;
type ShelfVisibilityCallback = dyn Fn(bool, i32, bool) -> Result<(), CallbackFailure> + Send + Sync;
type ExclusionBoundsCallback = dyn Fn(&[i32; 4]) -> Result<(), CallbackFailure> + Send + Sync;
struct InitialFields {
    _bounds: [i32; 4],
    _movement_bounds: [i32; 4],
    _normal_bounds: [i32; 4],
    _expanded_bounds: [i32; 4],
    _normal_movement_bounds: [i32; 4],
    _expanded_movement_bounds: [i32; 4],
    _max_size: [i32; 2],
    _min_size: [i32; 2],
    _launcher_icon_size: i32,
    _bounds_in_motion: [i32; 4],
    _animating_to_bounds: [i32; 4],
    _stashed_state: i32,
    _reentry_state: Option<PipReentryState>,
    /// Framework ComponentName / member / original last-PiP field / replacement or final state release.
    _last_component: Option<native_component_name_sdk::ComponentName>,
    _ime_showing: bool,
    _ime_height: i32,
    _shelf_showing: bool,
    _shelf_height: i32,
    _user_resized: bool,
    _user_moved: bool,
}
/// SAME bounds singleton; current ctor does not issue Rect/Point/reentry/keep-clear objects.
pub struct PipBoundsState {
    context: InwardApplicationContext,
    stash_offset: AtomicI32,
    aspect_ratio: AtomicU32,
    _initial: Mutex<InitialFields>,
    _restricted: Mutex<Vec<[i32; 4]>>,
    _unrestricted: Mutex<Vec<[i32; 4]>>,
    _named_unrestricted: Mutex<std::collections::HashMap<String, [i32; 4]>>,
    _minimal_size_callback: Mutex<Option<Arc<MinimalSizeCallback>>>,
    _shelf_callback: Mutex<Option<Arc<ShelfVisibilityCallback>>>,
    _exclusion_callbacks: Mutex<Vec<Arc<ExclusionBoundsCallback>>>,
    _size_spec: OnceCell<Arc<PipSizeSpecHandler>>,
    _display: OnceCell<Arc<PipDisplayLayoutState>>,
}
impl PipBoundsState {
    /// Original context assignment -> stash resource -> final size-spec/display assignments.
    pub fn new(
        context: InwardApplicationContext,
        size_spec: Arc<PipSizeSpecHandler>,
        display: Arc<PipDisplayLayoutState>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let owner = Arc::new(Self {
            context,
            stash_offset: AtomicI32::new(0),
            aspect_ratio: AtomicU32::new(0),
            _initial: Mutex::new(InitialFields {
                _bounds: [0; 4],
                _movement_bounds: [0; 4],
                _normal_bounds: [0; 4],
                _expanded_bounds: [0; 4],
                _normal_movement_bounds: [0; 4],
                _expanded_movement_bounds: [0; 4],
                _max_size: [0; 2],
                _min_size: [0; 2],
                _launcher_icon_size: 0,
                _bounds_in_motion: [0; 4],
                _animating_to_bounds: [0; 4],
                _stashed_state: 0,
                _reentry_state: None,
                _last_component: None,
                _ime_showing: false,
                _ime_height: 0,
                _shelf_showing: false,
                _shelf_height: 0,
                _user_resized: false,
                _user_moved: false,
            }),
            _restricted: Mutex::new(Vec::new()),
            _unrestricted: Mutex::new(Vec::new()),
            _named_unrestricted: Mutex::new(std::collections::HashMap::new()),
            _minimal_size_callback: Mutex::new(None),
            _shelf_callback: Mutex::new(None),
            _exclusion_callbacks: Mutex::new(Vec::new()),
            _size_spec: OnceCell::new(),
            _display: OnceCell::new(),
        });
        owner.reload_resources()?;
        assert!(
            owner._size_spec.set(size_spec).is_ok(),
            "original final size-spec assignment once"
        );
        assert!(
            owner._display.set(display).is_ok(),
            "original final display-state assignment once"
        );
        Ok(owner)
    }
    /// Original one resource read mutates only stash offset, never the current aspect ratio.
    pub fn reload_resources(&self) -> Result<(), CallbackFailure> {
        let application = self.context.rooted()?;
        let sdk = Context::from_borrowed(application.as_abi());
        let value = context_resources(&sdk)?
            .dimension(resources::PIP_STASH_OFFSET)
            .map_err(native_resources_read_abi::ResourceReadError::into_callback_failure)?;
        self.stash_offset.store(value, Ordering::Relaxed);
        Ok(())
    }
    /// Original plain float setter, preserving all f32 bit patterns and no extra callback.
    pub fn set_aspect_ratio(&self, value: f32) {
        self.aspect_ratio.store(value.to_bits(), Ordering::Relaxed);
    }
    /// Original current ratio, not a default resource reread.
    pub fn aspect_ratio(&self) -> f32 {
        f32::from_bits(self.aspect_ratio.load(Ordering::Relaxed))
    }
    /// Original current stash resource field.
    pub fn stash_offset(&self) -> i32 {
        self.stash_offset.load(Ordering::Relaxed)
    }
}
