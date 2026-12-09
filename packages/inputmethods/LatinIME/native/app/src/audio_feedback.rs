// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original AudioAndHapticFeedbackManager construction and settings/ringer state.
use native_handler_runtime::CallbackFailure;
use native_input_method_service_client::{AudioManager, Vibrator};
use std::sync::{Arc, Mutex};
use once_cell::sync::OnceCell;
use super::{latin_ime::LatinIME, singletons::SettingsValues};

struct Fields {
    audio: Option<AudioManager>,
    vibrator: Option<Vibrator>,
    settings: Option<Arc<SettingsValues>>,
    sound_on: bool,
}
pub(crate) struct AudioAndHapticFeedbackManager { fields: Mutex<Fields> }
impl AudioAndHapticFeedbackManager {
    pub(crate) fn get_instance() -> Arc<Self> {
        static INSTANCE: OnceCell<Arc<AudioAndHapticFeedbackManager>> = OnceCell::new();
        INSTANCE.get_or_init(|| Arc::new(Self { fields: Mutex::new(Fields {
            audio: None, vibrator: None, settings: None, sound_on: false,
        }) })).clone()
    }
    pub(crate) fn init(&self, context: &LatinIME) -> Result<(), CallbackFailure> {
        let audio = context.base()?.audio_manager()?;
        let old = std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .audio, audio);
        drop(old);
        // Original assignment order matters if this second constructor fails.
        let vibrator = context.base()?.vibrator()?;
        let old = std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .vibrator, vibrator);
        drop(old);
        Ok(())
    }
    pub(crate) fn has_vibrator(&self) -> Result<bool, CallbackFailure> {
        let vibrator = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .vibrator.clone();
        match vibrator { None => Ok(false), Some(vibrator) => vibrator.has_vibrator() }
    }
    fn reevaluate_if_sound_is_on(&self) -> Result<bool, CallbackFailure> {
        let settings = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .settings.clone();
        let Some(settings) = settings else { return Ok(false); };
        if !settings.sound_on { return Ok(false); }
        let audio = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .audio.clone();
        let Some(audio) = audio else { return Ok(false); };
        Ok(audio.get_ringer_mode()? == 2) // Original AudioManager.RINGER_MODE_NORMAL.
    }
    pub(crate) fn on_settings_changed(&self, settings: Arc<SettingsValues>) -> Result<(), CallbackFailure> {
        let old = std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .settings, Some(settings));
        drop(old);
        let value = self.reevaluate_if_sound_is_on()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).sound_on = value;
        Ok(())
    }
    #[allow(dead_code)] // Original receiver target remains before ringer broadcast registration is paired.
    pub(crate) fn on_ringer_mode_changed(&self) -> Result<(), CallbackFailure> {
        let value = self.reevaluate_if_sound_is_on()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).sound_on = value;
        Ok(())
    }
}
