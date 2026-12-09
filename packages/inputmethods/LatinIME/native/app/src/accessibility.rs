// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AccessibilityUtils singleton's unconditional initInternal prefix.
use native_handler_runtime::CallbackFailure;
use native_input_method_service_client::{AccessibilityManager, AudioManager};
use std::sync::{Arc, Mutex};
use once_cell::sync::OnceCell;
use super::latin_ime::{LatinIME, LatinContext};

struct Fields {
    context: Option<LatinContext>,
    accessibility: Option<AccessibilityManager>,
    audio: Option<AudioManager>,
}
pub(crate) struct AccessibilityUtils { fields: Mutex<Fields> }
impl AccessibilityUtils {
    pub(crate) fn get_instance() -> Arc<Self> {
        static INSTANCE: OnceCell<Arc<AccessibilityUtils>> = OnceCell::new();
        INSTANCE.get_or_init(|| Arc::new(Self { fields: Mutex::new(Fields {
            context: None, accessibility: None, audio: None,
        }) })).clone()
    }
    pub(crate) fn init(&self, context: &Arc<LatinIME>) -> Result<(), CallbackFailure> {
        // Original ENABLE_ACCESSIBILITY is true, independent of Secure settings.
        let root = context.context_reference()?;
        let old = std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .context, Some(root));
        drop(old);
        let manager = context.base()?.accessibility_manager()?;
        let old = std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .accessibility, manager);
        drop(old);
        let audio = context.base()?.audio_manager()?;
        let old = std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .audio, audio);
        drop(old);
        Ok(())
    }
}
