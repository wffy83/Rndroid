// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AlphaUpdateListener.updateVisibility, without an APP shadow flag.
use native_handler_runtime::CallbackFailure;
use native_view_client::ViewResult;

pub const ALPHA_CUTOFF_THRESHOLD: f32 = 0.01;

pub fn update_visibility(original: &ViewResult) -> Result<(), CallbackFailure> {
    let view = original.view();
    if view.alpha()? < ALPHA_CUTOFF_THRESHOLD && view.visibility()? != 4 {
        view.set_visibility(4)?;
    } else if view.alpha()? > ALPHA_CUTOFF_THRESHOLD && view.visibility()? != 0 {
        if original.is_view_group() {
            let old = view.descendant_focusability()?;
            view.set_descendant_focusability(0x60000)?;
            view.set_visibility(0)?;
            view.set_descendant_focusability(old)?;
        } else {
            view.set_visibility(0)?;
        }
    }
    Ok(())
}
