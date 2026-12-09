// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original BubbleOverflow constructor, without initialize/inflate/theme work.
use crate::bubble_positioner::BubblePositioner;
use native_application_client::InwardApplicationContext;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_layout_inflater_client::LayoutInflaterResident;
use std::sync::{Arc, Mutex};

/// Same original overflow owner. Nullable view fields are originally null here,
/// not a replacement for a view which the real constructor should create.
pub struct BubbleOverflow {
    _context: InwardApplicationContext,
    _positioner: Arc<BubblePositioner>,
    _inflater: LayoutInflaterResident,
    _bitmap: Mutex<Option<Arc<dyn std::any::Any + Send + Sync>>>,
    _dot_path: Mutex<Option<Arc<dyn std::any::Any + Send + Sync>>>,
    _dot_color: i32,
    _show_dot: bool,
    overflow_icon_inset: i32,
    _expanded_view: Mutex<Option<Arc<dyn std::any::Any + Send + Sync>>>,
    _overflow_button: Mutex<Option<Arc<dyn std::any::Any + Send + Sync>>>,
}
impl BubbleOverflow {
    /// Original LayoutInflater.from(context) precedes updateResources, then the
    /// explicit null assignments. No overflow layout or themed bitmap is created.
    /// The cached-inflater resident SDK holds the same Frame object/Context,
    /// not an outward strong Application edge in this APP-owned field. Actual
    /// outward/inflate use separately roots the same original outer Context.
    pub fn new(
        context: InwardApplicationContext,
        positioner: Arc<BubblePositioner>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let root = context.rooted()?;
        let sdk = Context::from_borrowed(root.as_abi());
        let inflater = sdk
            .layout_inflater()
            .map_err(native_context_sdk::Error::into_callback_failure)?;
        let resources = crate::display_layout::context_resources(&sdk)?;
        let overflow_icon_inset = resources
            .dimension(crate::bubble_positioner::resources::BUBBLE_OVERFLOW_ICON_INSET)
            .map_err(|original| original.into_callback_failure())?;
        // Kotlin's overflowBtn and expandedView backing fields are still null
        // when updateResources evaluates its two safe calls.
        Ok(Arc::new(Self {
            _context: context,
            _positioner: positioner,
            _inflater: inflater,
            _bitmap: Mutex::new(None),
            _dot_path: Mutex::new(None),
            _dot_color: 0,
            _show_dot: false,
            overflow_icon_inset,
            _expanded_view: Mutex::new(None),
            _overflow_button: Mutex::new(None),
        }))
    }
    /// Same resource field; no invented icon/view object or successful inflate.
    pub fn overflow_icon_inset(&self) -> i32 {
        self.overflow_icon_inset
    }
}
