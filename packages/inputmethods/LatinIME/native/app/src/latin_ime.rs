// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual com.android.inputmethod.latin.LatinIME allocation and constructor.
use super::{dictionary_facilitator::DictionaryFacilitator,
    input_logic::{ConstructorInitializers, InputLogic, RichInputConnection},
    singletons::{Settings, KeyboardSwitcher, StatsUtilsManager}, ui_handler::UIHandler};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::{CallbackFailure, Handler};
use native_input_method_service_client::InputMethodService;
use native_view_client::{View, ViewMember, ViewResult};
use std::{collections::BTreeMap, sync::{Arc, Mutex, Weak}};
use once_cell::sync::OnceCell;

#[allow(dead_code)] // Original subtype fields remain before bind/input lifecycle consumers.
pub(crate) struct SubtypeState {
    pub(crate) last_active_subtype: Option<SharedReference>,
    pub(crate) current_subtype_used: bool,
}
/// Original APP Context object plus the whole Framework Service/attached-base/
/// component/image root. Field order keeps APP destruction inside that root.
#[derive(Clone)]
pub(crate) struct LatinContext {
    pub(crate) object: Arc<LatinIME>,
    _service: SharedReference,
}
impl LatinContext {
    /// The same whole Service/image retained by this original strong Context field.
    pub(crate) fn source(&self) -> &Reference { self.shared_source().as_reference() }
    pub(crate) fn shared_source(&self) -> &SharedReference { &self._service }
    pub(crate) fn application_source(&self) -> Result<&Reference, CallbackFailure> {
        self.application_shared_source().map(SharedReference::as_reference)
    }
    pub(crate) fn application_shared_source(&self) -> Result<&SharedReference, CallbackFailure> {
        self.object.application_source.get().ok_or_else(|| invariant(
            "LatinIME lost its constructor's published Application code root"))
    }
}
pub(crate) struct LatinIME {
    base: OnceCell<InputMethodService>,
    dictionaries: OnceCell<Arc<DictionaryFacilitator>>,
    input_logic: Mutex<Option<InputLogic>>,
    // Inward fields from the original setInputView override. The Service still
    // owns its attached frame, and View methods use a scoped complete root.
    input_view: Mutex<Option<ViewMember>>,
    suggestion_strip_view: Mutex<Option<ViewMember>>,
    #[allow(dead_code)] // Original hardware-event roots remain without inventing an input consumer.
    hardware_decoders: Mutex<BTreeMap<i32, native_application_abi::LocalFieldValue>>,
    physical_key_detector: OnceCell<Mutex<super::emoji_alt_physical_key_detector::Detector>>,
    #[allow(dead_code)] // Original subtype state remains before the real binding/input suffix.
    subtype_state: Mutex<SubtypeState>,
    dictionary_pack_receiver: OnceCell<native_context_sdk::NativeBroadcastReceiverObject>,
    dictionary_dump_receiver: OnceCell<native_context_sdk::NativeBroadcastReceiverObject>,
    hide_soft_input_receiver: OnceCell<native_context_sdk::NativeBroadcastReceiverObject>,
    ringer_mode_receiver: OnceCell<native_context_sdk::NativeBroadcastReceiverObject>,
    handler: OnceCell<Handler>,
    handler_state: OnceCell<Arc<UIHandler>>,
    settings: OnceCell<Arc<Settings>>,
    keyboard_switcher: OnceCell<Arc<KeyboardSwitcher>>,
    stats: OnceCell<Arc<StatsUtilsManager>>,
    hardware_accelerated: OnceCell<bool>,
    rich_imm: Mutex<Option<Arc<super::rich_imm::RichIMM>>>,
    // API-34 getDisplayContext returns this SAME receiver. This inward self
    // alias is not another owning Arc cycle; each escaping use promotes the
    // actual whole Service/context/image root through context_reference.
    display_context: Mutex<Option<Weak<LatinIME>>>,
    // Native code-root projection supplied by this image's original Application,
    // not an Android Context substituted into any original Service field.
    // Same V4 published Application's inward metadata for required captures.
    // The existing strong Application/code source remains last through release.
    application_binding: OnceCell<native_application_abi::SourceBinding>,
    application_source: OnceCell<SharedReference>,
}
pub(crate) fn invariant(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
#[allow(dead_code)] // Diagnostic used by the preserved Settings onDestroy path, not a success fallback.
pub(crate) fn invariant_missing_preferences() -> CallbackFailure {
    invariant("original Settings preferences field is not initialized")
}
unsafe fn update_view_height(view: &View, height: i32) -> Result<(), CallbackFailure> {
    let Some(params) = view.layout_params()? else { return Ok(()); };
    let [width, previous_height] = params.size()?;
    if height != previous_height {
        params.set_size_fields(width, height)?;
        view.set_layout_params(Some(&params))?;
    }
    Ok(())
}

fn initialize<T>(slot: &OnceCell<T>, value: T) -> Result<(), CallbackFailure> {
    slot.set(value).map_err(|_| invariant("LatinIME constructor field supplied twice"))
}
impl LatinIME {
    /// Allocates the actual class object once. Android field constructors run
    /// through the existing typed receipt before attachBaseContext, so their
    /// real owned exceptions cannot be collapsed into a factory status/String.
    pub(crate) fn allocate() -> Arc<Self> {
        Arc::new(Self { base: OnceCell::new(), dictionaries: OnceCell::new(),
            input_logic: Mutex::new(None), input_view: Mutex::new(None),
            suggestion_strip_view: Mutex::new(None),
            hardware_decoders: Mutex::new(BTreeMap::new()),
            physical_key_detector: OnceCell::new(),
            subtype_state: Mutex::new(SubtypeState { last_active_subtype: None, current_subtype_used: false }),
            dictionary_pack_receiver: OnceCell::new(), dictionary_dump_receiver: OnceCell::new(),
            hide_soft_input_receiver: OnceCell::new(), ringer_mode_receiver: OnceCell::new(),
            handler: OnceCell::new(),
            handler_state: OnceCell::new(), settings: OnceCell::new(),
            keyboard_switcher: OnceCell::new(), stats: OnceCell::new(),
            hardware_accelerated: OnceCell::new(), rich_imm: Mutex::new(None),
            display_context: Mutex::new(None), application_binding: OnceCell::new(),
            application_source: OnceCell::new() })
    }
    pub(crate) fn construct(self: &Arc<Self>, application: &Reference,
        source_binding: &native_application_abi::SourceBinding) -> Result<(), CallbackFailure> {
        initialize(&self.base, InputMethodService::new()?)?;
        initialize(&self.application_source, unsafe { SharedReference::from_owned(application.clone()) })?;
        initialize(&self.application_binding, source_binding.clone())?;
        let dictionaries = DictionaryFacilitator::new()?;
        initialize(&self.dictionaries, dictionaries.clone())?;
        let input_logic = ConstructorInitializers::new()?.finish(Arc::downgrade(self), dictionaries);
        *self.input_logic.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(input_logic);
        initialize(&self.dictionary_pack_receiver,
            super::receivers::new(self, super::receivers::Kind::DictionaryPack, application))?;
        initialize(&self.dictionary_dump_receiver,
            super::receivers::new(self, super::receivers::Kind::DictionaryDump, application))?;
        initialize(&self.hide_soft_input_receiver,
            super::receivers::new(self, super::receivers::Kind::Hide, application))?;
        let source = self.application_source.get().expect("constructor retained the original Application");
        let (handler, state) = UIHandler::new(Arc::downgrade(self), source)?;
        initialize(&self.handler, handler)?;
        initialize(&self.handler_state, state)?;
        initialize(&self.ringer_mode_receiver,
            super::receivers::new(self, super::receivers::Kind::Ringer, application))?;
        initialize(&self.settings, Settings::get_instance()?)?;
        initialize(&self.keyboard_switcher, KeyboardSwitcher::get_instance())?;
        initialize(&self.stats, StatsUtilsManager::get_instance())?;
        let accelerated = self.base()?.enable_hardware_acceleration()?;
        initialize(&self.hardware_accelerated, accelerated)?;
        let _ = native_log_output::info_nullable(native_log_output::MAIN,
            Some(&"LatinIME".encode_utf16().collect::<Vec<_>>()),
            Some(&format!("Hardware accelerated drawing: {accelerated}")
                .encode_utf16().collect::<Vec<_>>()))?;
        Ok(())
    }
    pub(crate) fn base(&self) -> Result<&InputMethodService, CallbackFailure> {
        self.base.get().ok_or_else(|| invariant("LatinIME superclass is not constructed"))
    }
    pub(crate) fn context_reference(self: &Arc<Self>) -> Result<LatinContext, CallbackFailure> {
        let service = self.base()?.retained_context()?;
        Ok(LatinContext { object: self.clone(), _service: unsafe { SharedReference::from_owned(service) } })
    }
    pub(crate) fn application_binding(&self)
        -> Result<&native_application_abi::SourceBinding, CallbackFailure> {
        self.application_binding.get().ok_or_else(|| invariant(
            "LatinIME lost its constructor's published Application binding"))
    }
    pub(crate) fn identity_hash_code(&self) -> i32 {
        self as *const Self as usize as u32 as i32
    }
    pub(crate) fn object_text(&self) -> Vec<u16> {
        format!("com.android.inputmethod.latin.LatinIME@{:x}",
            self.identity_hash_code() as u32).encode_utf16().collect()
    }
    /// Actual class fact: LatinIME inherits the original Framework session factory.
    /// This is attached to the allocated class, never inferred from an incoming name.
    pub(crate) fn session_factory_overridden(&self) -> bool { false }
    pub(crate) fn on_create(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let application = self.application_source.get().ok_or_else(|| invariant(
            "LatinIME lost its constructor's published Application code root"))?;
        self.settings.get().ok_or_else(|| invariant("LatinIME Settings constructor is absent"))?
            .on_create(self, application)?;
        // DebugFlags.init has an empty original body; this second preferences
        // lookup is still evaluated at the original call point.
        super::debug_flags::init(&self.base()?.default_shared_preferences()?);
        super::rich_imm::RichIMM::init(self)?;
        let rich = super::rich_imm::RichIMM::get_instance()?;
        let previous = self.rich_imm.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(rich);
        drop(previous);
        super::audio_feedback::AudioAndHapticFeedbackManager::get_instance().init(self)?;
        super::accessibility::AccessibilityUtils::get_instance().init(self)?;
        self.stats.get().ok_or_else(|| invariant("LatinIME StatsUtilsManager constructor is absent"))?
            .on_create(self, self.dictionaries.get().ok_or_else(|| invariant("LatinIME dictionary constructor is absent"))?)?;
        let _wm = self.base()?.window_manager()?;
        let display_context = self.get_display_context()?;
        let previous = self.display_context.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(display_context);
        drop(previous);
        self.keyboard_switcher.get().ok_or_else(|| invariant("LatinIME KeyboardSwitcher constructor is absent"))?
            .init(self)?;
        // AT invokes this concrete lifecycle on the original attached Service,
        // same main H and whole image root; never a base-only substitute create.
        unsafe { self.base()?.on_create()?; }
        self.handler_state.get().ok_or_else(|| invariant("LatinIME UIHandler constructor is absent"))?
            .on_create()?;
        self.load_settings()?;
        self.reset_dictionary_facilitator_if_necessary()?;
        self.register_receivers()?;
        let values = self.settings.get().ok_or_else(|| invariant("LatinIME Settings constructor is absent"))?
            .fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values.clone();
        let rich = self.rich_imm.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        super::stats_utils::on_create(values.as_deref(), rich.as_deref());
        native_log_output::warning_record(native_log_output::MAIN, "NativeStartupDiag",
            &format!("DIAG tail phase=latin.on_create.return service_local={:p} ok=true payload=REDACTED",
                Arc::as_ptr(self)));
        Ok(())
    }
    fn register_receivers(&self) -> Result<(), CallbackFailure> {
        use native_context_sdk::{IntentFilter, ReceiverRegistrationSpec};
        use super::receivers as action;
        fn receiver(slot: &OnceCell<native_context_sdk::NativeBroadcastReceiverObject>)
            -> Result<&native_context_sdk::NativeBroadcastReceiverObject, CallbackFailure> {
            slot.get().ok_or_else(|| invariant("LatinIME receiver constructor is absent"))
        }
        let single = |action: &str, flags, permission: Option<&str>| {
            let mut filter = IntentFilter::default();
            filter.add_action(action);
            ReceiverRegistrationSpec { filter, flags,
                required_permission: permission.map(str::to_owned) }
        };
        unsafe {
            let _sticky = self.base()?.register_receiver(receiver(&self.ringer_mode_receiver)?,
                single(action::RINGER, 0, None), None)?;
            let mut filter = IntentFilter::default();
            filter.add_action(action::PACKAGE_ADDED);
            filter.add_action(action::PACKAGE_REMOVED);
            filter.add_data_scheme("package");
            let _sticky = self.base()?.register_receiver(receiver(&self.dictionary_pack_receiver)?,
                ReceiverRegistrationSpec { filter, flags: 0, required_permission: None }, None)?;
            // Build.VERSION.SDK_INT is evaluated here, after both earlier commits.
            let sdk = super::settings_values::build_compat()?.sdk;
            let not_exported = if sdk >= 33 { 4 } else { 0 };
            let _sticky = self.base()?.register_receiver(receiver(&self.dictionary_pack_receiver)?,
                single(action::NEW_DICTIONARY, not_exported, None), None)?;
            let _sticky = self.base()?.register_receiver(receiver(&self.dictionary_dump_receiver)?,
                single(action::DUMP, not_exported, None), None)?;
            let _sticky = self.base()?.register_receiver(receiver(&self.hide_soft_input_receiver)?,
                single(action::HIDE, if sdk >= 33 { 2 } else { 0 }, Some(action::HIDE)), None)?;
        }
        Ok(())
    }
    pub(crate) fn on_destroy(&self) -> Result<(), CallbackFailure> {
        self.keyboard_switcher.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .release_input_view()?;
        let retired_input = self.input_view.lock().unwrap_or_else(std::sync::PoisonError::into_inner).take();
        let retired_strip = self.suggestion_strip_view.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).take();
        drop((retired_input, retired_strip));
        self.dictionaries()?.close_dictionaries()?;
        self.settings.get().ok_or_else(|| invariant("LatinIME Settings constructor is absent"))?
            .on_destroy()?;
        // No rollback/finally or Drop-time unregister: original failures retain
        // their preceding commits and stop before the next explicit operation.
        for receiver in [&self.hide_soft_input_receiver, &self.ringer_mode_receiver,
            &self.dictionary_pack_receiver, &self.dictionary_dump_receiver] {
            let receiver = receiver.get().ok_or_else(|| invariant("LatinIME receiver constructor is absent"))?;
            unsafe { self.base()?.unregister_receiver(receiver)?; }
        }
        self.stats.get().ok_or_else(|| invariant("LatinIME StatsUtilsManager constructor is absent"))?
            .on_destroy(self)?;
        unsafe { self.base()?.on_destroy() }
    }
    pub(crate) fn on_initialize_interface(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let display = self.get_display_context()?;
        let previous = self.display_context.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).replace(display);
        drop(previous);
        self.keyboard_switcher.get().ok_or_else(|| invariant("LatinIME KeyboardSwitcher constructor is absent"))?
            .update_keyboard_theme(self)
    }
    pub(crate) fn ui_handler(&self) -> Result<&Handler, CallbackFailure> {
        self.handler.get().ok_or_else(|| invariant("LatinIME UIHandler constructor is absent"))
    }
    pub(crate) fn on_start_input(self: &Arc<Self>, info: Option<native_input_method_service_client::EditorInfo>,
        restarting: bool) -> Result<(), CallbackFailure> {
        self.handler_state.get().ok_or_else(|| invariant("LatinIME UIHandler constructor is absent"))?
            .on_start_input(self.ui_handler()?, info, restarting)
    }
    pub(crate) fn on_start_input_internal(&self, info: Option<&native_input_method_service_client::EditorInfo>,
        _restarting: bool) -> Result<(), CallbackFailure> {
        // Original super.onStartInput is intentionally empty. CompatUtils reads
        // the real nullable hintLocales field, with null EditorInfo as a return.
        let Some(info) = info else { return Ok(()); };
        let Some(locales) = info.hint_locales() else { return Ok(()); };
        if locales.is_empty() { return Ok(()); }
        let Some(_primary) = locales.get(0) else { return Ok(()); };
        Err(invariant("LatinIME positive primary-hint subtype switch is not paired"))
    }
    pub(crate) fn on_start_input_view(self: &Arc<Self>,
        editor: Option<native_input_method_service_client::EditorInfo>, restarting: bool)
        -> Result<(), CallbackFailure> {
        self.handler_state.get().ok_or_else(|| invariant("LatinIME UIHandler constructor is absent"))?
            .on_start_input_view(self.ui_handler()?, editor, restarting)
    }
    pub(crate) unsafe fn on_create_input_view(self: &Arc<Self>)
        -> Result<Reference, CallbackFailure> {
        let switcher = self.keyboard_switcher.get()
            .ok_or_else(|| invariant("LatinIME KeyboardSwitcher constructor is absent"))?;
        let context = self.display_context.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        switcher.on_create_input_view(&context)
    }

    pub(crate) unsafe fn set_input_view(&self, view: native_view_client::ScopedViewResult<'_>)
        -> Result<(), CallbackFailure> {
        let base = self.base()?;
        base.set_input_view(view.view())?;
        let retired = self.input_view.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(view.member().clone());
        drop(retired);
        self.update_soft_input_window_layout_parameters(Some(view.view()))?;
        let strip = view.view().find_view_by_id(super::resource_ids::SUGGESTION_STRIP_VIEW as i32)?;
        let retired = std::mem::replace(
            &mut *self.suggestion_strip_view.lock().unwrap_or_else(std::sync::PoisonError::into_inner),
            strip.map(|strip| strip.into_member()));
        drop(retired);
        Ok(())
    }

    unsafe fn update_soft_input_window_layout_parameters(&self, input: Option<&View>)
        -> Result<(), CallbackFailure> {
        const MATCH_PARENT: i32 = -1;
        const WRAP_CONTENT: i32 = -2;
        const BOTTOM: i32 = 0x50;
        let base = self.base()?;
        base.set_window_height(MATCH_PARENT)?;
        let Some(input) = input else { return Ok(()); };
        let height = if base.is_fullscreen_mode() { WRAP_CONTENT } else { MATCH_PARENT };
        // The exact parent installed by InputMethodService.setInputView is inputArea.
        let parent = input.parent()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let frame = parent.as_view()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        update_view_height(frame.view(), height)?;
        let parameters = frame.view().layout_params()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        use native_frame_layout_client::FrameLayout;
        use native_linear_layout_client::LinearLayout;
        if let Some(gravity) = LinearLayout::layout_gravity(&parameters)? {
            if gravity != BOTTOM {
                LinearLayout::set_layout_gravity(&parameters, BOTTOM)?;
                frame.view().set_layout_params(Some(&parameters))?;
            }
        } else if FrameLayout::layout_params_gravity(&parameters)? != BOTTOM {
            FrameLayout::set_layout_params_gravity(&parameters, BOTTOM)?;
            frame.view().set_layout_params(Some(&parameters))?;
        }
        update_view_height(input, height)
    }

    pub(crate) fn on_evaluate_fullscreen_mode(&self) -> Result<bool, CallbackFailure> {
        if self.is_ime_suppressed_by_hardware_keyboard()? { return Ok(false); }
        let base = self.base()?;
        let resources = base.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let fullscreen_allowed = resources.boolean(super::resource_ids::CONFIG_USE_FULLSCREEN_MODE)
            .map_err(native_system_resources_client::ResourceReadError::into_callback_failure)?;
        if !base.on_evaluate_fullscreen_mode()? || !fullscreen_allowed { return Ok(false); }
        const IME_FLAG_NO_EXTRACT_UI: i32 = 0x1000_0000;
        Ok(!base.current_input_editor_info()?.is_some_and(|info| info.ime_options() & IME_FLAG_NO_EXTRACT_UI != 0))
    }

    pub(crate) unsafe fn update_fullscreen_mode(&self) -> Result<(), CallbackFailure> {
        let base = self.base()?;
        base.update_fullscreen_mode()?;
        // initViews can replace the Framework input area before setInputView
        // installs the next LatinIME view. setInputView also applies the layout
        // to a newly installed hierarchy before the Window is attached.
        let input = self.input_view.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let input = input.map(|view| view.rooted()).transpose()?;
        let attached = match input.as_ref().map(ViewResult::view) {
            Some(view) if view.is_attached_to_window()? => Some(view),
            _ => None,
        };
        self.update_soft_input_window_layout_parameters(attached)
    }
    pub(crate) fn on_window_visibility(&self, visible: bool) -> Result<(), CallbackFailure> {
        if !visible {
            self.keyboard_switcher.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .close_keyboard()?;
        }
        if super::settings_values::build_compat()?.effective_sdk > 23 {
            let base = self.base()?;
            let color = if visible && base.is_input_view_shown() { 0xff00_0000_u32 as i32 } else { 0 };
            unsafe { base.set_navigation_bar_color(color)?; }
        }
        Ok(())
    }

    pub(crate) fn on_start_input_view_internal(self: &Arc<Self>,
        editor: Option<&native_input_method_service_client::EditorInfo>, restarting: bool)
        -> Result<(), CallbackFailure> {
        self.dictionaries()?.on_start_input();
        let manager = self.rich_imm.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        manager.refresh_subtype_caches()?;
        let switcher = self.keyboard_switcher.get()
            .ok_or_else(|| invariant("LatinIME KeyboardSwitcher constructor is absent"))?;
        let context = self.display_context.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().and_then(Weak::upgrade).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        switcher.update_keyboard_theme(&context)?;
        let settings = self.current_settings()?;
        let Some(editor) = editor else {
            native_log_output::error(native_log_output::MAIN, "LatinIME", "Null EditorInfo in onStartInputView()");
            return Ok(());
        };
        let has_view = switcher.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .keyboard_view.is_some();
        // Original callback can arrive before onCreateInputView in landscape.
        if !has_view { return Ok(()); }
        unsafe { self.update_fullscreen_mode()?; }
        let resources = self.base()?.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let orientation = resources.configuration()?.orientation();
        let different = !restarting || settings.input_attributes.input_type != editor.input_type()
            || switcher.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .keyboard_layout_set.is_none();
        if different || settings.display_orientation != orientation { self.load_settings()?; }
        let settings = self.current_settings()?;
        self.input_logic.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .start_editor(editor.initial_selection());
        if different {
            switcher.close_keyboard()?;
            switcher.load_keyboard_layout_set(self, Some(editor), &settings)?;
        } else {
            switcher.reset_keyboard_state(self, settings.auto_cap && editor.initial_caps_mode() != 0,
                settings.split_keyboard)?;
        }
        self.set_neutral_suggestion_strip()?;
        UIHandler::cancel_update_suggestion_strip(self.ui_handler()?);
        Ok(())
    }
    pub(crate) fn on_finish_input(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        self.handler_state.get().ok_or_else(|| invariant("LatinIME UIHandler constructor is absent"))?
            .on_finish_input(self.ui_handler()?)
    }
    /// Original LatinIME.onFinishInputView. StatsUtils and StatsUtilsManager hooks are empty in
    /// this tree; the gesture consumer reset has no Native gesture consumer to clear.
    pub(crate) fn on_finish_input_view(self: &Arc<Self>, finishing: bool) -> Result<(), CallbackFailure> {
        self.handler_state.get().ok_or_else(|| invariant("LatinIME UIHandler constructor is absent"))?
            .on_finish_input_view(self.ui_handler()?, finishing)
    }
    /// Original deallocateMemory: KeyboardSwitcher cancels ongoing keyboard events. This
    /// MainKeyboardView keeps no offscreen buffer, so releasing pointers is its whole state.
    fn deallocate_memory(&self) -> Result<(), CallbackFailure> {
        let switcher = self.keyboard_switcher.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (keyboard, emoji) = {
            let fields = switcher.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.keyboard_view.clone(), fields.emoji_palettes_view.clone())
        };
        if let Some(keyboard) = keyboard {
            super::keyboard_view::closing(&keyboard.rooted()?)?;
        }
        if emoji.is_some() { return Err(invariant("LatinIME EmojiPalettesView.stopEmojiPalettes is not paired")); }
        Ok(())
    }
    pub(crate) fn on_finish_input_internal(&self) -> Result<(), CallbackFailure> {
        unsafe { self.base()?.on_finish_input()?; }
        // Actual DictionaryFacilitatorImpl hook is empty in this tree, but its
        // receiver is evaluated after the superclass cleanup at the original point.
        self.dictionaries()?.on_finish_input();
        self.keyboard_switcher.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .close_keyboard()
    }
    pub(crate) fn on_finish_input_view_internal(&self, finishing: bool) -> Result<(), CallbackFailure> {
        let base = self.base()?;
        unsafe { base.on_finish_input_view(finishing)?; }
        self.cleanup_internal_state_for_finish_input()
    }

    fn cleanup_internal_state_for_finish_input(&self) -> Result<(), CallbackFailure> {
        UIHandler::cancel_update_suggestion_strip(self.ui_handler()?);
        let composing = self.input_logic.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .word_composer.code_point_size > 0;
        if composing {
            // The composing buffer is retired below, after the current editor receives
            // the same finishComposingText command as RichInputConnection.
            unsafe { self.base()?.on_finish_input()?; }
        }
        self.input_logic.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.reset_composing_state();
        Ok(())
    }

    pub(crate) fn on_update_selection(&self,
        args: native_input_method_service_client::UpdateSelectionArguments) -> Result<(), CallbackFailure> {
        let settings = self.current_settings()?;
        if !self.base()?.is_input_view_shown() { return Ok(()); }
        let moved = self.input_logic.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .update_selection(args.old, args.new);
        if moved && settings.needs_suggestions() && args.composing[0] >= 0 {
            return Err(invariant("LatinIME cursor recorrection requires live composing-word state"));
        }
        Ok(())
    }

    pub(super) fn on_software_key(&self, key: &super::keyboard_text::KeySpec, time: i64)
        -> Result<(), CallbackFailure> {
        let base = self.base()?;
        if !base.is_input_view_shown() { return Ok(()); }
        let switcher = self.keyboard_switcher.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let settings = self.current_settings()?;
        match key.code {
            -1 | -2 | -3 | -13 => return switcher.switch_keyboard(self, key.code, settings.split_keyboard),
            -11 => return switcher.show_emoji(self),
            _ => {}
        }
        let Some(connection) = base.current_input_connection()? else { return Ok(()); };
        let has_selection = self.input_logic.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.connection.has_selection();
        let code = key.code;
        if code == -5 {
            RichInputConnection::edit_batch(&connection, || {
                let accepted = if has_selection { connection.commit_text(Some(&[]), 1)? }
                    else { connection.delete_surrounding_text_in_code_points(1, 0)? };
                if accepted {
                    self.input_logic.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                        .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?.mark_deletion(time);
                }
                Ok(())
            })?;
            return Ok(());
        }
        let text_key = code == super::keyboard_text::CODE_OUTPUT_TEXT;
        let text = if text_key {
            key.output.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .encode_utf16().collect::<Vec<_>>()
        } else if code == 10 {
            const IME_FLAG_NO_ENTER_ACTION: i32 = 0x4000_0000;
            const IME_MASK_ACTION: i32 = 0xff;
            const IME_ACTION_NONE: i32 = 1;
            if let Some(editor) = base.current_input_editor_info()? {
                let options = editor.ime_options();
                if options & IME_FLAG_NO_ENTER_ACTION == 0 {
                    if editor.action_label().is_some() {
                        return Err(invariant("LatinIME Enter requires the editor's custom action ID"));
                    }
                    let action = options & IME_MASK_ACTION;
                    if action != IME_ACTION_NONE {
                        connection.perform_editor_action(action)?;
                        return Ok(());
                    }
                }
            }
            vec![10]
        } else {
            let scalar = char::from_u32(code as u32)
                .ok_or_else(|| invariant("LatinIME selected a keyboard action requiring its original owner"))?;
            if scalar.is_ascii_digit() || settings.input_attributes.input_type == 0 {
                return Err(invariant("LatinIME selected the original hardware-key compatibility path"));
            }
            if scalar.is_alphabetic() && settings.needs_suggestions() {
                return Err(invariant("LatinIME word composition and suggestion lookup are not paired"));
            }
            let mut units = [0; 2];
            scalar.encode_utf16(&mut units).to_vec()
        };
        let accepted = RichInputConnection::edit_batch(&connection, || {
            let accepted = connection.commit_text(Some(&text), 1)?;
            if accepted {
                self.input_logic.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .commit_selection(&text, text_key, time);
            }
            Ok(accepted)
        })?;
        if accepted {
            let shifted = switcher.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .keyboard.as_ref().is_some_and(|keyboard| matches!(keyboard.element, 1 | 2));
            if shifted { switcher.reset_keyboard_state(self, false, settings.split_keyboard)?; }
        }
        Ok(())
    }
    /// Original override, including the super call before the APP field query.
    /// # Safety
    /// On the actual Service/main owner, retain SAME Insets, Service/Context
    /// and APP image through the synchronous superclass call and failure release.
    pub(crate) unsafe fn on_compute_insets(&self,
        insets: &native_input_method_service_client::insets_abi::Insets)
        -> Result<(), CallbackFailure> {
        self.base()?.on_compute_insets(insets.as_reference())?;
        let input = self.input_view.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(input) = input else { return Ok(()); };
        let strip = self.suggestion_strip_view.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        let Some(strip) = strip else { return Ok(()); };
        let switcher = self.keyboard_switcher.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (emoji, keyboard, has_keyboard_layout) = {
            let fields = switcher.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.emoji_palettes_view.clone(), fields.keyboard_view.clone(), fields.keyboard_layout_set.is_some())
        };
        let emoji = emoji.map(|view| view.rooted()).transpose()?;
        let showing_emoji = match &emoji {
            Some(view) => view.view().is_shown()?,
            None => false,
        };
        let keyboard = if showing_emoji { emoji } else { keyboard.map(|view| view.rooted()).transpose()? };
        let Some(keyboard) = keyboard else { return Ok(()); };
        let input_height = input.rooted()?.view().geometry()?[1];
        let keyboard = keyboard.view();
        let shown = keyboard.is_shown()?;
        let hidden = !showing_emoji && (!has_keyboard_layout || !shown);
        if !self.base()?.on_evaluate_input_view_shown()?
            && self.current_settings()?.has_hardware_keyboard && hidden && !shown {
            insets.set_content_top(input_height);
            insets.set_visible_top(input_height);
            return Ok(());
        }
        let strip = strip.rooted()?;
        let strip_height = if !showing_emoji && strip.view().visibility()? == 0 {
            strip.view().geometry()?[1]
        } else { 0 };
        let [width, height, ..] = keyboard.geometry()?;
        let visible_top = input_height - height - strip_height;
        if shown {
            const TOUCHABLE_INSETS_REGION: i32 = 3;
            insets.set_touchable_insets(TOUCHABLE_INSETS_REGION);
            insets.touchable_region().set_rect(0, visible_top, width, input_height);
        }
        insets.set_content_top(visible_top);
        insets.set_visible_top(visible_top);
        Ok(())
    }
    fn get_display_context(self: &Arc<Self>) -> Result<Weak<LatinIME>, CallbackFailure> {
        let sdk = super::settings_values::build_compat()?.sdk;
        if !(19..32).contains(&sdk) { return Ok(Arc::downgrade(self)); }
        Err(invariant("LatinIME pre-12L createDisplayContext receiver is not paired"))
    }
    pub(crate) fn load_settings(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let rich = self.rich_imm.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let locale = rich.current_subtype_locale()?;
        let editor = self.base()?.current_input_editor_info()?;
        let fullscreen = self.base()?.is_fullscreen_mode();
        let package = self.base()?.package_name()?;
        let attributes = super::input_attributes::InputAttributes::new(editor, fullscreen, Some(package));
        let settings = self.settings.get().ok_or_else(|| invariant("LatinIME Settings constructor is absent"))?;
        settings.load_settings(self.context_reference()?, Some(&locale), attributes)?;
        let values = settings.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        super::audio_feedback::AudioAndHapticFeedbackManager::get_instance().on_settings_changed(values.clone())?;
        let handler = self.handler.get().ok_or_else(|| invariant("LatinIME UIHandler constructor is absent"))?;
        if !handler.has_messages(5, None) {
            self.reset_dictionary_facilitator(&locale)?;
        }
        if !values.use_personalized {
            super::user_history_dictionary::UserHistoryDictionary::remove_all(&self.context_reference()?)?;
            let _ = self.dictionaries()?.clear_user_history_dictionary()?;
        }
        self.reset_dictionary_facilitator_if_necessary()?;
        self.stats.get().ok_or_else(|| invariant("LatinIME StatsUtilsManager constructor is absent"))?
            .on_load_settings(self, &values)
    }
    fn dictionaries(&self) -> Result<&Arc<DictionaryFacilitator>, CallbackFailure> {
        self.dictionaries.get().ok_or_else(|| invariant("LatinIME dictionary constructor is absent"))
    }
    fn current_settings(&self) -> Result<Arc<super::settings_values::SettingsValues>, CallbackFailure> {
        self.settings.get().ok_or_else(|| invariant("LatinIME Settings constructor is absent"))?
            .fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).values.clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    pub(crate) fn on_key_before_super(&self, arguments: native_input_method_service_client::KeyArguments)
        -> Result<(), CallbackFailure> {
        let detector = self.physical_key_detector.get_or_try_init(|| {
            let resources = self.base()?.resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            super::emoji_alt_physical_key_detector::Detector::new(&resources).map(Mutex::new)
        })?;
        if !self.current_settings()?.emoji_alt_key { return Ok(()); }
        detector.lock().unwrap_or_else(std::sync::PoisonError::into_inner).on_key(arguments)
    }
    fn reset_dictionary_facilitator(self: &Arc<Self>, locale: &native_locale_client::LocaleValue)
        -> Result<(), CallbackFailure> {
        let values = self.current_settings()?;
        let account = values.account.as_ref().map(|value| value.encode_utf16().collect::<Vec<_>>());
        let context = self.context_reference()?;
        self.dictionaries()?.reset_dictionaries(context.clone(), Some(locale), values.use_contacts,
            values.use_personalized, false, account.as_deref(), &[], Some(context))?;
        let mut input = self.input_logic.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let input = input.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if values.auto_correction_per_user {
            input.suggest.auto_correction_threshold = values.auto_correction_threshold;
        }
        input.suggest.plausibility_threshold = values.plausibility_threshold;
        Ok(())
    }
    fn reset_dictionary_facilitator_if_necessary(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let rich = self.rich_imm.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // This actual RichSubtype producer's @Nonnull getLocale returns its
        // retained Locale. No null is replaced by an invented fallback value.
        let locale = rich.current_subtype_locale()?;
        if self.dictionaries()?.is_for_locale(Some(&locale)) {
            let settings = self.current_settings()?;
            let account = settings.account.as_ref().map(|value| value.encode_utf16().collect::<Vec<_>>());
            if self.dictionaries()?.is_for_account(account.as_deref()) { return Ok(()); }
        }
        self.reset_dictionary_facilitator(&locale)
    }
    pub(crate) fn reset_suggest_main_dictionary(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let settings = self.current_settings()?;
        let dictionaries = self.dictionaries()?;
        let locale = dictionaries.group.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .locale.clone();
        let account = settings.account.as_ref().map(|value| value.encode_utf16().collect::<Vec<_>>());
        let context = self.context_reference()?;
        dictionaries.reset_dictionaries(context.clone(), locale.as_ref(), settings.use_contacts,
            settings.use_personalized, true, account.as_deref(), &[], Some(context))
    }
    pub(crate) fn on_update_main_dictionary_availability(&self, _available: bool)
        -> Result<(), CallbackFailure> {
        // MainKeyboardView forwards availability to batch-input recognition.
        // The suggestion restart still goes to the original main Handler.
        let handler = self.handler.get().ok_or_else(|| invariant("LatinIME UIHandler constructor is absent"))?;
        if handler.has_messages(8, None) {
            handler.remove_messages(8);
            if self.current_settings()?.suggestions_per_user {
                handler.remove_messages(4);
                handler.remove_messages(10);
                let message = native_message_client::Message::obtain();
                message.set_what(4);
                let _ = message.send_to_handler(handler)?;
            }
        }
        Ok(())
    }
    fn set_neutral_suggestion_strip(&self) -> Result<(), CallbackFailure> {
        use super::input_logic::{empty_suggested_words, SuggestedWordsReference};
        let settings = self.current_settings()?;
        let suggestions = if settings.bigram_prediction {
            SuggestedWordsReference::Words(empty_suggested_words())
        } else {
            SuggestedWordsReference::Punctuation(settings.spacing.punctuation_suggestions.clone())
        };
        // setSuggestedWords reads Settings again before it mutates InputLogic.
        let _current_settings = self.current_settings()?;
        let (retired_words, retired_auto_correction, needs_composing_update) = {
            let mut input = self.input_logic.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let input = input.as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let (nonempty, will_auto_correct, correction) = match &suggestions {
                SuggestedWordsReference::Words(words) => {
                    let correction = if words.will_auto_correct {
                        Some(words.suggested_words.get(1).cloned().ok_or_else(|| {
                            native_throwable_sdk::index_out_of_bounds_message(Some(
                                &format!("Index: 1, Size: {}", words.suggested_words.len()).encode_utf16().collect::<Vec<_>>()))
                        })?)
                    } else { words.typed_word.clone() };
                    (!words.suggested_words.is_empty(), words.will_auto_correct, correction)
                }
                SuggestedWordsReference::Punctuation(words) => {
                    // The original immutable PunctuationSuggestions superclass
                    // constructor supplies typedWord=null and willAutoCorrect=false.
                    (!words.words.is_empty(), words.will_auto_correct, None)
                }
            };
            let retired_auto_correction = if nonempty {
                std::mem::replace(&mut input.word_composer.auto_correction, correction)
            } else { None };
            let retired_words = std::mem::replace(&mut input.suggested_words, suggestions);
            let needs_composing_update = input.auto_correction_indicator_on != will_auto_correct
                && input.word_composer.code_point_size > 0;
            if needs_composing_update { input.auto_correction_indicator_on = will_auto_correct; }
            (retired_words, retired_auto_correction, needs_composing_update)
        };
        drop((retired_words, retired_auto_correction));
        if needs_composing_update {
            return Err(invariant("LatinIME active composing-text underline receiver is not paired"));
        }
        let strip = self.suggestion_strip_view.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(strip) = strip {
            let base = self.base()?;
            let visible = !settings.input_attributes.is_password_field && (settings.shows_voice_input
                || settings.input_attributes.should_show_suggestions && settings.suggestions_per_user
                || settings.input_attributes.application_specified_completion_on);
            let strip = strip.rooted()?;
            super::suggestion_strip::set_visibility(&strip, visible, base.is_fullscreen_mode(),
                settings.shows_voice_input)?;
            super::suggestion_strip::clear(&strip)?;
        }
        Ok(())
    }
    fn resume_suggestions(&self, _for_start_input: bool) -> Result<(), CallbackFailure> {
        let settings = self.current_settings()?;
        let switcher = self.keyboard_switcher.get()
            .ok_or_else(|| invariant("LatinIME KeyboardSwitcher constructor is absent"))?;
        // Java evaluates getCurrentKeyboardScriptId before entering InputLogic.
        let layout_set = switcher.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .keyboard_layout_set.clone();
        let _script_id = layout_set.as_ref().map_or(-1, |layout| layout.script());
        let skip = if settings.is_broken_by_recorrection()
            || !settings.spacing.current_language_has_spaces
            || !(settings.input_attributes.should_show_suggestions
                && (settings.auto_correction_per_user || settings.suggestions_per_user)) {
            true
        } else {
            let input = self.input_logic.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let input = input.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            input.input_logic_handler.in_batch_input.load(std::sync::atomic::Ordering::SeqCst)
                || input.connection.expected_selection_end != input.connection.expected_selection_start
                || input.connection.expected_selection_start < 0
        };
        if skip { return self.set_neutral_suggestion_strip(); }
        Err(invariant("LatinIME active cursor-word recorrection receiver is not paired"))
    }
    /// Original LatinIME.onConfigurationChanged.
    fn on_configuration_changed(self: &Arc<Self>, configuration: &native_configuration_client::Configuration)
        -> Result<(), CallbackFailure> {
        let conf = configuration.copy_of()?;
        let settings = self.current_settings()?;
        if settings.display_orientation != conf.orientation() {
            self.handler_state.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .start_orientation_changing(self.ui_handler()?)?;
            let composing = self.input_logic.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?.word_composer.code_point_size > 0;
            if composing { return Err(invariant("LatinIME orientation commitTyped with SuggestionSpan is not paired")); }
        }
        // Settings.readHasHardwareKeyboard(conf).
        let has_hardware_keyboard = conf.keyboard() != 1 && conf.hard_keyboard_hidden() != 2;
        if settings.has_hardware_keyboard != has_hardware_keyboard {
            self.load_settings()?;
            if self.is_ime_suppressed_by_hardware_keyboard()? {
                self.cleanup_internal_state_for_finish_input()?;
            }
        }
        self.base()?.on_configuration_changed(configuration.as_reference())
    }

    pub(crate) fn save_keyboard_state(&self) -> Result<(), CallbackFailure> {
        self.keyboard_switcher.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?.save_keyboard_state()
    }
    /// Original isImeSuppressedByHardwareKeyboard with KeyboardSwitcher's HIDDEN state.
    fn is_ime_suppressed_by_hardware_keyboard(&self) -> Result<bool, CallbackFailure> {
        if self.base()?.on_evaluate_input_view_shown()? || !self.current_settings()?.has_hardware_keyboard {
            return Ok(false);
        }
        let switcher = self.keyboard_switcher.get().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (emoji, keyboard, has_layout) = {
            let fields = switcher.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (fields.emoji_palettes_view.clone(), fields.keyboard_view.clone(), fields.keyboard_layout_set.is_some())
        };
        // SAFETY: same main-thread Service owner as onComputeInsets' identical reads.
        let showing_emoji = match emoji { Some(view) => view.rooted()?.view().is_shown()?, None => false };
        let keyboard_shown = match keyboard { Some(view) => view.rooted()?.view().is_shown()?, None => false };
        Ok(!showing_emoji && (!has_layout || !keyboard_shown))
    }
    pub(crate) fn handle_ui_message(&self, message: &native_message_client::Message)
        -> Result<(), CallbackFailure> {
        match message.scalars().what {
            4 => return self.resume_suggestions(false),
            9 => return self.deallocate_memory(),
            10 => return self.resume_suggestions(true),
            _ => {}
        }
        Err(invariant("LatinIME selected UIHandler operation is not yet paired"))
    }
    pub(crate) fn dispatch_lifecycle<T>(self: &Arc<Self>, operation: u32, payload: &[u8], _response: &mut T)
        -> Result<(), CallbackFailure> {
        const SERVICE_ON_TRIM_MEMORY: u32 = 10;
        // LatinIME inherits the empty Service.onTrimMemory(int) implementation.
        if operation == SERVICE_ON_TRIM_MEMORY && payload.len() == std::mem::size_of::<i32>() {
            return Ok(());
        }
        if operation == native_service_context_client::SERVICE_CONFIGURATION_CHANGED
            && payload.len() == std::mem::size_of::<native_configuration_client::Configuration>() {
            // The framework retains this borrowed Configuration through the callback.
            let configuration = unsafe { std::ptr::read_unaligned(payload.as_ptr()
                .cast::<std::mem::ManuallyDrop<native_configuration_client::Configuration>>()) };
            if !configuration.has_original_owner() {
                return Err(invariant("LatinIME received a foreign Configuration object"));
            }
            return self.on_configuration_changed(&configuration);
        }
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
            format!("LatinIME concrete Service lifecycle is not yet paired: operation={operation} payload_size={}", payload.len()))))
    }
}
