// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/TextView.java
// Copyright (C) 2006 The Android Open Source Project

//! Original TextView.onCreateDrawableState. The inherited View owns the actual
//! dirty/cache/virtual-dispatch protocol; this class only adds its own states.
use super::{r, TextView};
use native_handler_runtime::CallbackFailure;
use crate::native_view::{DrawableState, InitialDrawableState, View};
use std::sync::{Arc, Mutex};

// Original TextView class-owned int[]{R.attr.state_multiline}, not a second
// View state cache. All instances merge this same original constant array.
static MULTILINE_STATE_SET: Mutex<Option<DrawableState>> = Mutex::new(None);
fn multiline_state_set() -> DrawableState {
    MULTILINE_STATE_SET.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_or_insert_with(|| crate::native_view::new_drawable_state(vec![r::STATE_MULTILINE])).clone()
}

// At the original superclass-constructor call the Java-derived field storage
// still has mSingleLine=false and mEditor=null. This partial projection cannot
// retain a whole TextView/APP or an outward reference back into its base View.
pub(super) struct InitialState(pub Option<Arc<crate::native_view::ApplicationClass>>,
    pub Mutex<Option<crate::native_text_layout::TextDirection>>);
impl InitialDrawableState for InitialState {
    unsafe fn text_view_super_rtl(&self, view: &View, _direction: i32)
        -> Option<Result<(), CallbackFailure>> {
        Some((|| {
            // View.super has no body; Editor, transformation and mLayout are
            // still their original null constructor defaults at this callback.
            let direction = text_direction_without_editor(view)?;
            *self.1.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(direction);
            Ok(())
        })())
    }
    fn initial_text_direction(&self) -> Option<crate::native_text_layout::TextDirection> {
        *self.1.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    fn on_create_drawable_state(&self, view: &View, extra_space: i32)
        -> Result<Option<DrawableState>, CallbackFailure> {
        if let Some(result)=self.0.as_ref().and_then(|class|unsafe{
            class.on_create_drawable_state(&crate::native_view::ViewObject::inherited_view(view),extra_space)}){
            return result;
        }
        create(view, extra_space, false, || Ok(false))
    }
    fn text_view_super_state(&self,view:&View,extra_space:i32)
        ->Option<Result<Option<DrawableState>,CallbackFailure>>{
        Some(create(view,extra_space,false,||Ok(false)))
    }
}

// The same final heuristic switch, after the original password/phone cases.
// Constructor defaults make those cases false; published TextView uses this
// only after performing its real original tests in the same order.
pub(super) fn text_direction_without_editor(view: &View)
    -> Result<crate::native_text_layout::TextDirection, CallbackFailure> {
    use crate::native_text_layout::TextDirection;
    let default_rtl = view.layout_direction()? == 1;
    Ok(match view.text_direction() {
        2 => TextDirection::AnyRtlLtr, 3 => TextDirection::Ltr, 4 => TextDirection::Rtl,
        5 => TextDirection::Locale, 6 => TextDirection::FirstStrongLtr, 7 => TextDirection::FirstStrongRtl,
        _ => if default_rtl { TextDirection::FirstStrongRtl } else { TextDirection::FirstStrongLtr },
    })
}

impl TextView {
    pub(super) fn create_drawable_state(&self, extra_space: i32)
        -> Result<Option<DrawableState>, CallbackFailure> {
        let single_line = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).single_line;
        create(&self.view, extra_space, single_line, || {
            Ok(self.is_text_selectable())
        })
    }
}

fn create(view: &View, extra_space: i32, single_line: bool,
    selectable: impl FnOnce() -> Result<bool, CallbackFailure>)
    -> Result<Option<DrawableState>, CallbackFailure> {
    let state = if single_line { view.on_create_drawable_state_super(extra_space)? }
        else {
            let state = view.on_create_drawable_state_super(extra_space.wrapping_add(1))?;
            crate::native_view::merge_drawable_states(state.as_ref(), Some(&multiline_state_set()))?;
            state
        };
    if selectable()? {
        let state = state.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let length = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).len();
        for index in 0..length {
            if state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)[index] != r::STATE_PRESSED {
                continue;
            }
            let mut output = Vec::new();
            output.try_reserve_exact(length - 1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            output.resize(length - 1, 0);
            // Both original System.arraycopy operations read this SAME source
            // array, first prefix then suffix. No state guard spans a virtual
            // getter, source acquisition, Canvas operation or APP callback.
            {
                let state = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                output[..index].copy_from_slice(&state[..index]);
            }
            {
                let state = state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                output[index..].copy_from_slice(&state[index + 1..]);
            }
            return Ok(Some(crate::native_view::new_drawable_state(output)));
        }
    }
    Ok(state)
}
