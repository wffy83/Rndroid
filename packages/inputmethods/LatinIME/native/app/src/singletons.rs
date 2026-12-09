// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LatinIME process singletons, retaining their original instance fields.
use native_handler_runtime::CallbackFailure;
use native_shared_preferences_client::{NativeSharedPreferences, OnSharedPreferenceChange,
    PreferenceChangeListener, PreferenceListenerKey};
use std::sync::{Arc, Mutex};
use once_cell::sync::OnceCell;
use super::latin_ime::LatinIME;
pub(crate) use super::settings_values::SettingsValues;

pub(crate) struct Settings {
    pub(crate) values_monitor: parking_lot::ReentrantMutex<()>,
    pub(crate) fields: Mutex<SettingsFields>,
}
pub(crate) struct SettingsFields {
    // The original singleton's strong Context field is assigned by Settings.init,
    // not by constructor or an Application-context substitution.
    pub(crate) context: Option<super::latin_ime::LatinContext>,
    pub(crate) resources: Option<native_system_resources_client::Resources>,
    pub(crate) preferences: Option<Arc<native_shared_preferences_client::NativeSharedPreferences>>,
    pub(crate) values: Option<Arc<SettingsValues>>,
    pub(crate) registration: Option<native_shared_preferences_client::PreferenceListenerRegistration>,
}
impl Settings {

    pub(crate) fn read_show_setup_wizard_icon(
        preferences: &native_shared_preferences_client::NativeSharedPreferences,
        context: &native_context_sdk::Context) -> Result<bool, CallbackFailure> {
        // Calling this static method initializes the same Settings class, including
        // its BuildCompat fields and original empty singleton constructor, not onCreate.
        let _settings = Self::get_instance()?;
        if !preferences.contains("pref_show_setup_wizard_icon")? {
            return context.application_flags().map(|flags| flags & 1 == 0)
                .map_err(native_context_sdk::Error::into_callback_failure);
        }
        preferences.get_boolean("pref_show_setup_wizard_icon", false)
    }

    pub(crate) fn on_create(self: &Arc<Self>, context: &Arc<LatinIME>,
        application: &native_application_abi::SharedReference) -> Result<(), CallbackFailure> {
        let context_reference = context.context_reference()?;
        let old = std::mem::replace(&mut self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .context, Some(context_reference));
        // The original assignment retires the previous Context, not its inward
        // binding. Final APP/image release occurs outside the short field guard.
        drop(old);
        let resources = context.base()?.resources()?;
        let old = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).resources, resources.clone());
        drop(old);
        let preferences = Arc::new(context.base()?.default_shared_preferences()?);
        let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .preferences.replace(preferences.clone());
        drop(old);
        // The accepted Settings key already owns its original LatinContext and Service.
        let listener = PreferenceChangeListener::for_application(self, context.application_binding()?);
        // Original SharedPreferencesImpl uses the process's same AT H for notify,
        // not LatinIME.mHandler and not a newly constructed main queue Handler.
        let handler = context.base()?.main_executor_handler()?;
        let registration = preferences.register_listener(&listener, application, &handler)?;
        let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .registration.replace(registration);
        drop(old);
        if let Some(threshold) = preferences.get_string_optional("auto_correction_threshold")? {
            let editor = preferences.edit()?;
            editor.remove("auto_correction_threshold")?;
            let resources = resources.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let off = resources.string(super::resource_ids::AUTO_CORRECTION_THRESHOLD_MODE_INDEX_OFF)
                .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
            editor.put_boolean("pref_key_auto_correction", threshold != off)?;
            // Original migration ignores false commit, not a callback exception.
            let _ = editor.commit()?;
        }
        Ok(())
    }
    pub(crate) fn on_destroy(&self) -> Result<(), CallbackFailure> {
        let preferences = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .preferences.clone().ok_or_else(super::latin_ime::invariant_missing_preferences)?;
        preferences.unregister_listener(PreferenceListenerKey::of(self))?;
        // Original unregister happens first. An earlier notify snapshot owns its
        // own promoted listener even after this registering-object root is gone.
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .registration.take();
        drop(retired);
        Ok(())
    }
    fn on_preference_changed(&self) -> Result<(), CallbackFailure> {
        let _monitor = self.values_monitor.lock();
        let values = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values.clone();
        let Some(values) = values else {
            let _ = native_log_output::warning_nullable(native_log_output::MAIN,
                Some(&"Settings".encode_utf16().collect::<Vec<_>>()),
                Some(&"onSharedPreferenceChanged called before loadSettings."
                    .encode_utf16().collect::<Vec<_>>()))?;
            return Ok(());
        };
        let context = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .context.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.load_settings(context, values.locale.as_ref(), values.input_attributes.clone())?;
        let values = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .values.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        super::stats_utils::on_load_settings(&values);
        Ok(())
    }

    pub(crate) fn load_settings(&self, context: super::latin_ime::LatinContext,
        locale: Option<&native_locale_client::LocaleValue>,
        input_attributes: Arc<super::input_attributes::InputAttributes>) -> Result<(), CallbackFailure> {
        let _monitor = self.values_monitor.lock();
        // mContext is committed before the original try/job. A later resource,
        // settings or asynchronous-submission failure does not restore it.
        let previous = std::mem::replace(&mut self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).context, Some(context.clone()));
        drop(previous);
        let preferences = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .preferences.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .resources.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let values = super::run_in_locale::run(&resources, locale,
            |resources| SettingsValues::new(context, &preferences, resources, input_attributes))?;
        // Assignment is normal-only, after RunInLocale's real finally. Keep the
        // displaced APP fields/code root live until the short storage guard ends.
        let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .values.replace(values);
        drop(previous);
        Ok(())
    }
    pub(crate) fn get_instance() -> Result<Arc<Self>, CallbackFailure> {
        // Original Settings static language/UI flags initialize BuildCompatUtils.
        let _ = super::settings_values::build_compat()?;
        static INSTANCE: OnceCell<Arc<Settings>> = OnceCell::new();
        Ok(INSTANCE.get_or_init(|| Arc::new(Self {
            values_monitor: parking_lot::ReentrantMutex::new(()),
            fields: Mutex::new(SettingsFields {
                context: None, resources: None, preferences: None, values: None, registration: None,
            }),
        })).clone())
    }
}

impl OnSharedPreferenceChange for Settings {
    fn on_shared_preference_changed(
        self: &Arc<Self>, _preferences: &NativeSharedPreferences, _key: Option<&str>,
    ) -> Result<(), CallbackFailure> {
        self.on_preference_changed()
    }
}

#[allow(dead_code)] // Original resource/locale/text slots remain in KeyboardSwitcher construction.
pub(crate) struct KeyboardTextsSet {
    pub(crate) resources: Option<native_system_resources_client::Resources>,
    pub(crate) resource_locale: Option<native_locale_client::LocaleValue>,
    pub(crate) resource_package_name: Option<String>,
    pub(crate) texts_table: Option<Vec<Option<Vec<u16>>>>,
}
pub(crate) struct KeyboardSwitcher {
    pub(crate) fields: Mutex<KeyboardSwitcherFields>,
}
#[allow(dead_code)] // Keep original nullable view roots/text state before keyboard-view consumers.
pub(crate) struct KeyboardSwitcherFields {
    pub(crate) latin_ime: Option<super::latin_ime::LatinContext>,
    pub(crate) current_input_view: Option<native_view_client::ViewMember>,
    pub(crate) main_keyboard_frame: Option<native_view_client::ViewMember>,
    pub(crate) keyboard_view: Option<native_view_client::ViewMember>,
    pub(crate) keyboard_layout_set: Option<Arc<super::keyboard_layout_set::KeyboardLayoutSet>>,
    pub(crate) keyboard: Option<Arc<super::keyboard_builder::Keyboard>>,
    pub(crate) emoji_palettes_view: Option<native_view_client::ViewMember>,
    pub(crate) texts: KeyboardTextsSet,
    pub(crate) hardware_accelerated: bool,
    pub(crate) rich_imm: Option<Arc<super::rich_imm::RichIMM>>,
    pub(crate) state: Option<super::keyboard_state::KeyboardState>,
    pub(crate) theme: Option<super::keyboard_theme::KeyboardTheme>,
    pub(crate) theme_context: Option<native_context_theme_wrapper_sdk::ContextThemeWrapper>,
}
impl KeyboardSwitcher {
    pub(crate) unsafe fn on_create_input_view(&self, owner: &Arc<LatinIME>)
        -> Result<native_application_abi::Reference, CallbackFailure> {
        self.close_keyboard()?;
        self.refresh_keyboard_theme(owner)?;
        let theme = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .theme_context.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let root = owner.base()?.inflate_input_layout(&theme, super::resource_ids::INPUT_VIEW)?;
        expect_view_class(&root, "com.android.inputmethod.latin.InputView")?;
        let frame = root.view().find_view_by_id(super::resource_ids::MAIN_KEYBOARD_FRAME as i32)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let keyboard = root.view().find_view_by_id(super::resource_ids::KEYBOARD_VIEW as i32)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let accelerated = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .hardware_accelerated;
        super::keyboard_view::bind_listener(&keyboard, Arc::downgrade(owner), accelerated)?;
        let output = root.view().as_reference().clone();
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.current_input_view.replace(root.into_member()),
                fields.main_keyboard_frame.replace(frame.into_member()),
                fields.emoji_palettes_view.take(),
                fields.keyboard_view.replace(keyboard.into_member()),
                // This layout's geometry was computed for the retired view.
                // The next onStartInputView rebuilds it using the new resources.
                fields.keyboard_layout_set.take(), fields.keyboard.take())
        };
        drop(retired);
        Ok(output)
    }

    pub(crate) fn close_keyboard(&self) -> Result<(), CallbackFailure> {
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .keyboard_view.clone();
        if let Some(view) = view {
            super::keyboard_view::closing(&view.rooted()?)?;
        }
        Ok(())
    }

    pub(crate) fn release_input_view(&self) -> Result<(), CallbackFailure> {
        self.close_keyboard()?;
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.current_input_view.take(), fields.main_keyboard_frame.take(),
                fields.keyboard_view.take(), fields.emoji_palettes_view.take(),
                fields.keyboard_layout_set.take(), fields.keyboard.take())
        };
        drop(retired);
        Ok(())
    }

    pub(crate) fn show_emoji(&self, owner: &LatinIME) -> Result<(), CallbackFailure> {
        let (root, frame, existing, context) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.current_input_view.clone(), fields.main_keyboard_frame.clone(),
                fields.emoji_palettes_view.clone(), fields.theme_context.clone())
        };
        // Called synchronously by MainKeyboardView on the original UI owner.
        let root = root.ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?;
        let frame = frame.ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?;
        let emoji = match existing {
            Some(view) => view.rooted()?,
            None => {
                let context = context.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                // The ordinary keyboard does not initialize a hidden emoji pager.
                // Request its real resource and APP constructor at the first Emoji action.
                let view = unsafe { owner.base()?.inflate_input_layout(
                    &context, super::resource_ids::EMOJI_PALETTES_LAYOUT)? };
                expect_view_class(&view, "com.android.inputmethod.keyboard.emoji.EmojiPalettesView")?;
                { root.view().add_view_default(Some(view.view()))?; }
                let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .emoji_palettes_view.replace(view.member().clone());
                drop(old);
                view
            }
        };
        self.close_keyboard()?;
        {
            frame.view().set_visibility(8)?;
            emoji.view().set_visibility(0)
        }
    }

    pub(crate) fn save_keyboard_state(&self) -> Result<(), CallbackFailure> {
        let (element, emoji) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.keyboard.as_ref().map(|keyboard| keyboard.element), fields.emoji_palettes_view.clone())
        };
        let emoji = if let Some(emoji) = emoji { emoji.rooted()?.view().is_shown()? } else { false };
        if element.is_some() || emoji {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.state.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.save_layout(element, emoji);
        }
        Ok(())
    }

    pub(crate) fn load_keyboard_layout_set(&self, owner: &LatinIME,
        editor: Option<&native_input_method_service_client::EditorInfo>,
        settings: &SettingsValues) -> Result<(), CallbackFailure> {
        let (context, rich) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.theme_context.clone(), fields.rich_imm.clone())
        };
        let context = context.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let manager = rich.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = context.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let package = String::from_utf16_lossy(&owner.base()?.package_name()?);
        let set = super::keyboard_layout_set::KeyboardLayoutSet::build(
            &resources, &package, &manager, editor, settings, owner.base()?.user_unlocked()? != Some(false))?;
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .keyboard_layout_set.replace(set.clone());
        drop(retired);
        let element = if settings.auto_cap && editor.is_some_and(|info| info.initial_caps_mode() != 0) {
            2
        } else {
            0
        };
        let (element, emoji) = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .state.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .take_saved_layout().unwrap_or((element, false));
        self.set_keyboard_element(owner, &set, element, settings.split_keyboard)?;
        if emoji { self.show_emoji(owner)?; }
        Ok(())
    }

    pub(crate) fn reset_keyboard_state(&self, owner: &LatinIME, automatic_shift: bool, split: bool)
        -> Result<(), CallbackFailure> {
        let set = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .keyboard_layout_set.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.set_keyboard_element(owner, &set, if automatic_shift { 2 } else { 0 }, split)
    }

    pub(crate) fn switch_keyboard(&self, owner: &LatinIME, code: i32, split: bool)
        -> Result<(), CallbackFailure> {
        let (set, keyboard) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.keyboard_layout_set.clone(), fields.keyboard.clone())
        };
        let set = set.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let keyboard = keyboard.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let element = keyboard.element;
        let next = match (code, element) {
            (-1 | -13, 5) => 6,
            (-1 | -13, 6) => 5,
            (-1, 0 | 2) => 1,
            (-1, 1 | 3 | 4) => 0,
            (-2, 3 | 4) => 0,
            (-2, 0..=2) => 3,
            (-3, 0..=4) => 5,
            (-3, 5 | 6) => 0,
            (-3, 7) => 5,
            (-3, 8) => 7,
            _ => return Ok(()),
        };
        self.set_keyboard_element(owner, &set, next, split)
    }

    fn set_keyboard_element(&self, owner: &LatinIME, set: &super::keyboard_layout_set::KeyboardLayoutSet,
        element: i32, split: bool) -> Result<(), CallbackFailure> {
        let context = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .theme_context.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = context.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let package = String::from_utf16_lossy(&owner.base()?.package_name()?);
        let layout = set.select_keyboard(element, split)?;
        let keyboard = super::keyboard_builder::load(&resources, &context.theme()?, &layout, &package)?;
        let keyboard = Arc::new(keyboard);
        let top_padding = keyboard.top_padding;
        let (retired, input, view) = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let old = fields.keyboard.as_ref().map(|keyboard| keyboard.element);
            fields.state.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .on_layout_applied(old, keyboard.element);
            (fields.keyboard.replace(Arc::clone(&keyboard)), fields.current_input_view.clone(),
                fields.keyboard_view.clone())
        };
        drop(retired);
        if let Some(view) = view {
            super::keyboard_view::set_keyboard(&view.rooted()?, keyboard)?;
        }
        if let Some(input) = input {
            super::input_view::set_keyboard_top_padding(&input.rooted()?, top_padding)?;
        }
        Ok(())
    }
    pub(crate) fn get_instance() -> Arc<Self> {
        static INSTANCE: OnceCell<Arc<KeyboardSwitcher>> = OnceCell::new();
        INSTANCE.get_or_init(|| Arc::new(Self { fields: Mutex::new(KeyboardSwitcherFields {
            latin_ime: None, current_input_view: None, main_keyboard_frame: None,
            keyboard_view: None, keyboard_layout_set: None, keyboard: None, emoji_palettes_view: None,
            texts: KeyboardTextsSet { resources: None, resource_locale: None,
                resource_package_name: None, texts_table: None },
            hardware_accelerated: false,
            rich_imm: None, state: None, theme: None, theme_context: None,
        }) })).clone()
    }
    pub(crate) fn init(self: &Arc<Self>, latin: &Arc<LatinIME>) -> Result<(), CallbackFailure> {
        let context = latin.context_reference()?;
        let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).latin_ime.replace(context);
        drop(old);
        let rich = super::rich_imm::RichIMM::get_instance()?;
        let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).rich_imm.replace(rich);
        drop(old);
        let state = super::keyboard_state::KeyboardState::new(self.clone());
        let old = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state.replace(state);
        drop(old);
        let accelerated = latin.base()?.enable_hardware_acceleration()?;
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hardware_accelerated = accelerated;
        Ok(())
    }
    pub(crate) fn update_keyboard_theme(&self, context: &Arc<LatinIME>) -> Result<(), CallbackFailure> {
        if self.refresh_keyboard_theme(context)? && self.fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).keyboard_view.is_some() {
            let handle = unsafe { self.on_create_input_view(context)? };
            let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .current_input_view.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            unsafe { context.set_input_view(view.rooted()?)?; }
            drop(handle);
        }
        Ok(())
    }

    fn refresh_keyboard_theme(&self, context: &Arc<LatinIME>) -> Result<bool, CallbackFailure> {
        let theme = super::keyboard_theme::get(context)?;
        let (previous_context, previous_theme) = {
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.theme_context.clone(), fields.theme)
        };
        // Preserve the original || evaluation, including both getResources calls
        // before invoking equals on the nullable result of the first getter.
        let updated = if let Some(previous_context) = previous_context {
            let theme = theme.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if previous_theme.map(|previous| previous.id) != Some(theme.id) { true }
            else {
                let previous_resources = previous_context.resources()?;
                let current_resources = context.base()?.resources()?;
                let previous_resources = previous_resources
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                !current_resources.as_ref().map_or(false,
                    |current| previous_resources.same_object(current))
            }
        } else { true };
        if updated {
            // mKeyboardTheme commits before the original mStyleId dereference
            // and constructor; a later failure does not restore the old theme.
            self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).theme = theme;
            let theme = theme.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let wrapper = unsafe { context.base()?.theme_context(theme.style)? };
            let previous = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .theme_context.replace(wrapper);
            drop(previous);
            super::keyboard_layout_set::on_keyboard_theme_changed();
        }
        Ok(updated)
    }
}
fn expect_view_class(view: &native_view_client::ViewResult, expected: &str) -> Result<(), CallbackFailure> {
    if view.class_name().iter().copied().eq(expected.encode_utf16()) { return Ok(()); }
    let message = format!("{} cannot be cast to {expected}", String::from_utf16_lossy(view.class_name()));
    Err(native_throwable_sdk::class_cast_message(Some(&message.encode_utf16().collect::<Vec<_>>())))
}

/// This AOSP StatsUtilsManager's selected callbacks are genuinely empty; it
/// remains an APP singleton, not a replacement for Framework/IME statistics.
pub(crate) struct StatsUtilsManager;
impl StatsUtilsManager {
    pub(crate) fn get_instance() -> Arc<Self> {
        static INSTANCE: OnceCell<Arc<StatsUtilsManager>> = OnceCell::new();
        INSTANCE.get_or_init(|| Arc::new(Self)).clone()
    }
    pub(crate) fn on_create(&self, _context: &LatinIME,
        _dictionaries: &super::dictionary_facilitator::DictionaryFacilitator)
        -> Result<(), CallbackFailure> { Ok(()) }
    // Original StatsUtilsManager.onLoadSettings has an empty body in this tree.
    pub(crate) fn on_load_settings(&self, _context: &LatinIME, _values: &SettingsValues)
        -> Result<(), CallbackFailure> { Ok(()) }
    #[allow(dead_code)] // Original genuinely empty statistics destroy hook, not a fabricated consumer.
    pub(crate) fn on_destroy(&self, _context: &LatinIME)
        -> Result<(), CallbackFailure> { Ok(()) }
}
