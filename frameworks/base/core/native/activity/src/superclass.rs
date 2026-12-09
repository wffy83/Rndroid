// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/Activity.java
// Copyright (C) 2006 The Android Open Source Project

//! Actual Activity superclass bodies. APP overrides call these APIs themselves;
//! neither a successful image dispatch nor Instrumentation marks super as called.
use crate::native_activity::{ActivityBaseReference, ActivityCallbackReference};
use native_application_abi::ActivityEvent;
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, atomic::Ordering};

impl ActivityBaseReference {
    /// Activity.getWindowManager returns precisely its nullable mWindowManager field.
    /// The transport roots that same manager/parent/Context, without another Android getter.
    /// # Safety
    /// The same Activity and Framework runtime remain live through handle issuance.
    pub unsafe fn super_get_window_manager(&self)
        -> Result<Option<native_application_abi::Reference>, CallbackFailure> {
        let (manager, binding) = {
            let fields = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner());
            (fields.window_manager.clone(), fields.window_config_callback.clone())
        };
        let Some(manager) = manager else { return Ok(None); };
        let callback = binding.map(|binding| binding.retain().ok_or_else(||
            CallbackFailure::new(std::io::Error::other("Activity WindowManager configuration record retired"))))
            .transpose()?;
        Ok(Some(manager.reference(callback)?.sdk_reference()))
    }

    /// ContextWrapper.getBaseContext returns legal null; it does not dereference mBase.
    pub fn super_get_base_context(&self)
        -> Result<Option<native_application_abi::Reference>, CallbackFailure> {
        self.0.context.base_context()
    }

    /// Resident projection of the actual virtual getBaseContext result. The callback
    /// is evaluated separately first; legal null does not enter this non-null lookup.
    pub fn typed_base_for_reference(&self, reference: &native_application_abi::Reference)
        -> Result<Arc<dyn crate::native_context_theme_wrapper::BaseContext>, CallbackFailure> {
        self.0.context.typed_base_for_reference(reference)
    }

    /// The original superclass returns null, not an empty String or a copied description.
    pub fn super_on_create_description(&self)
        -> Result<Option<native_application_abi::Reference>, CallbackFailure> { Ok(None) }

    /// Original Activity.onStateNotSaved is empty. H separately calls the Fragment
    /// controller after the virtual callback; this superclass must not move that prefix.
    pub fn super_on_state_not_saved(&self) -> Result<(), CallbackFailure> { Ok(()) }

    /// Original public superclass callback is empty; dispatch writes the completion flag
    /// and notifies Instrumentation before invoking the actual APP override.
    pub fn super_on_enter_animation_complete(&self) -> Result<(), CallbackFailure> { Ok(()) }

    /// Original Activity Window.Callback superclass bodies are both empty; no
    /// mCalled flag, attachment mutation or subclass notification belongs here.
    pub fn super_on_attached_to_window(&self) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original public Activity.onDetachedFromWindow has an empty superclass body.
    pub fn super_on_detached_from_window(&self) -> Result<(), CallbackFailure> { Ok(()) }
    /// Original Activity.onWindowFocusChanged is an empty public superclass callback.
    pub fn super_on_window_focus_changed(&self, _has_focus: bool) -> Result<(), CallbackFailure> { Ok(()) }

    /// Original Activity.onTopResumedActivityChanged has an empty superclass body.
    /// No mCalled flag, resumed field or ActivityThread state is written by it.
    pub fn super_on_top_resumed_activity_changed(&self, _is_top_resumed: bool)
        -> Result<(), CallbackFailure> { Ok(()) }

    /// Original super.onPostCreate(Bundle). The title-ready prefix survives a virtual
    /// title callback failure, whereas mCalled is committed only after that callback.
    /// # Safety
    /// callback is this base's same actual component on its synchronous lifecycle owner.
    pub unsafe fn super_on_post_create(&self, callback: &ActivityCallbackReference,
        _state: Option<&crate::native_bundle_object::BundleReference>) -> Result<(), CallbackFailure> {
        let child = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .parent.is_some();
        if !child {
            self.0.title_ready.store(true, Ordering::Relaxed);
            let title = self.0.attachment.lock().unwrap_or_else(std::sync::PoisonError::into_inner).title.clone();
            {
                let units=title.as_ref().map(|title|title.text().to_utf16()).transpose()?;
                callback.on_title_changed(units.as_deref(), self.0.title_color.load(Ordering::Relaxed))?;
            }
        }
        self.0.called.store(true, Ordering::Relaxed);
        self.notify_content_capture(crate::native_activity::content_capture::START)?;
        self.notify_voice_activity_event(crate::native_activity::voice::START)
    }

    /// Original inherited onTitleChanged. Window null is legal; an actual ActionBar
    /// allocation must use its original receiver and is not replaced by a field write.
    /// # Safety
    /// Any installed Window.Callback is invoked on its original same-component owner.
    pub unsafe fn super_on_title_changed(&self, title: Option<&[u16]>, color: i32)
        -> Result<(), CallbackFailure> {
        if !self.0.title_ready.load(Ordering::Relaxed) { return Ok(()); }
        let window = self.0.window.lock().unwrap_or_else(|error| error.into_inner()).clone();
        if let Some(window) = window {
            let window = window.borrow_on_owner();
            window.set_title(title)?;
            if color != 0 { window.set_title_color(color)?; }
        }
        if let Some(bar) = self.action_bar() {
            let title = title.map(|title| crate::native_spannable::PlainText::from_owned(title.to_vec()));
            unsafe { bar.set_window_title(title)?; }
        }
        Ok(())
    }

    /// Original super.onCreate, over this same attached base. Actual restoration receivers
    /// remain explicit when their inputs exist; the cold null branch is not an empty Bundle.
    /// # Safety
    /// The caller retains this exact factory component/image on its synchronous owner.
    pub unsafe fn super_on_create(&self, callback: &ActivityCallbackReference,
        state: Option<&crate::native_bundle_object::BundleReference>) -> Result<(), CallbackFailure> {
        let info = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .activity_info.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if info.activity_parent_activity_name.is_some() {
            if let Some(bar) = self.action_bar() {
                unsafe { bar.set_default_display_home_as_up_enabled(true)?; }
            }
            self.0.enable_default_action_bar_up.store(true, Ordering::Relaxed);
        }
        if let Some(state) = state {
            self.autofill_controller().on_activity_created(state)?;
            let fragments = self.0.attachment.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .last_non_configuration_instances.as_ref()
                .and_then(|retained| retained.fragments.clone());
            self.0.fragments.restore_all_state(state, fragments.as_deref())?;
        }
        self.0.fragments.dispatch_create()?;
        let activity = callback.as_reference();
        let mut state_reference = state.map(crate::native_bundle_object::BundleReference::as_reference);
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::Created, &activity,
            state_reference.as_mut())?;
        let voice = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner())
            .voice_interactor.clone();
        if voice.is_some() { return Err(destroy_unpaired("VoiceInteractor.attachActivity")); }
        self.0.restored_from_bundle.store(state.is_some(), Ordering::Relaxed);
        self.0.called.store(true, Ordering::Relaxed);
        if self.predictive_back_enabled()? { self.register_default_back_callback(callback)?; }
        Ok(())
    }

    /// Activity.attachBaseContext first commits the same superclass base, then installs
    /// this Activity's actual AutofillClient and copies the base's current capture options.
    /// Application options are not read until Activity.attach's later original suffix.
    pub fn super_attach_base_context(&self,
        base: Option<&crate::native_context_theme_wrapper::BaseContextReference>)
        -> Result<(), CallbackFailure> {
        match base {
            Some(base) => {
                let base = base.base_context();
                self.0.context.attach_context(base.clone())?;
                base.set_autofill_client(Some(self.autofill_controller()));
                base.set_content_capture_options(self.0.context.content_capture_options()?);
                Ok(())
            }
            None => self.0.context.attach_base_context(None),
        }
    }
    /// Factory2's inherited overload dispatches to this same APP's distinct legacy
    /// onCreateView for non-fragment names. It must not infer the inherited legacy null
    /// result when the actual selected APP has overridden that method.
    /// # Safety
    /// The actual component/code and original arguments remain rooted on their calling
    /// owner throughout this synchronous virtual dispatch. No field borrow spans APP code.
    pub unsafe fn super_on_create_view(&self, callback: &ActivityCallbackReference,
        parent: Option<&crate::native_view::object_abi::View<'_>>, name: Option<&[u16]>,
        context: Option<&crate::native_view::object_abi::ConstructorContext>,
        attributes: Option<&native_system_resources_client::XmlParserSdkView>)
        -> Result<Option<crate::native_layout_inflater::InflatedViewReference>, CallbackFailure> {
        const FRAGMENT: &[u16] = &[102, 114, 97, 103, 109, 101, 110, 116];
        if name != Some(FRAGMENT) {
            return callback.on_create_view_legacy(name,
                context.map(|context| context.object.as_reference()), attributes);
        }
        let context=context.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let attributes=attributes.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        self.0.fragments.manager().on_create_view(parent,FRAGMENT,context,attributes)
    }

    /// Original Activity.onContentChanged has an empty body; this is its actual
    /// superclass implementation, not a replacement for a derived virtual callback.
    pub fn super_on_content_changed(&self) -> Result<(), CallbackFailure> { Ok(()) }

    /// Original Activity.setContentView(View) calls the same concrete Window,
    /// then realizes Decor again before inspecting the ActionBar guards.
    /// # Safety
    /// Same original main View/component caller, with its actual callback lease live.
    pub unsafe fn super_set_content_view(&self, view: Option<Arc<dyn crate::native_view::ViewObject>>)
        -> Result<(), CallbackFailure> {
        let window = self.0.window.lock().unwrap_or_else(|error| error.into_inner()).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        window.borrow_on_owner().set_content_view(view)?;
        self.init_window_decor_action_bar()
    }

    pub(super) unsafe fn init_window_decor_action_bar(&self) -> Result<(), CallbackFailure> {
        // This is a second original getWindow evaluation, after setContentView.
        let window = self.0.window.lock().unwrap_or_else(|error| error.into_inner()).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let window = window.borrow_on_owner();
        let decor = window.get_decor_view()?;
        if self.0.attachment.lock().unwrap_or_else(|error| error.into_inner()).parent.is_some()
            || !window.window().has_feature(8)
            || self.0.action_bar.lock().unwrap_or_else(|error| error.into_inner()).is_some() {
            return Ok(());
        }
        let bar = unsafe { crate::native_toolbar::window_decor_action_bar::WindowDecorActionBar::new(
            &decor, window.window().has_feature(9),
        )? };
        let previous = self.0.action_bar.lock().unwrap_or_else(|error| error.into_inner())
            .replace(super::action_bar::ActivityActionBar::WindowDecor(bar.clone()));
        drop(previous);
        unsafe { bar.set_default_display_home_as_up_enabled(self.0.enable_default_action_bar_up.load(Ordering::Relaxed))?; }
        let icon = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner()).activity_info.as_ref()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.icon_resource_id();
        unsafe { window.set_default_decor_icon(icon) }
    }

    /// Original callback: parent guard, captured mDecor/getParent, virtual
    /// getWindowManager, same manager update, then direct lazy capture-field guard.
    /// It neither inflates Decor nor substitutes Activity's mWindowManager field
    /// for an APP getWindowManager override.
    /// # Safety
    /// Use this actual Activity's main owner with component/code and optional
    /// original LayoutParams rooted across reentry.
    pub unsafe fn super_on_window_attributes_changed(&self,
        attributes_reference: Option<&native_application_abi::Reference>) -> Result<(), CallbackFailure> {
        if self.0.attachment.lock().unwrap_or_else(|error| error.into_inner()).parent.is_some() {
            return Ok(());
        }
        let Some(decor) = self.decor()? else { return Ok(()); };
        let mut manager = None;
        let mut attributes = None;
        let result: Result<(), CallbackFailure> = (|| {
            if decor.view().parent()?.is_none() { return Ok(()); }
            manager = self.paired_callback()?.get_window_manager()?;
            let manager_object = manager.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let window_manager = crate::native_window_manager_impl::WindowManagerReference::from_sdk_reference(
                manager_object.as_reference())?;
            attributes = attributes_reference.map(|reference|
                crate::native_window::WindowAttributesReference::from_borrowed_reference(reference)
                    .ok_or_else(|| destroy_unpaired("foreign WindowManager.LayoutParams SDK object"))).transpose()?;
            window_manager.update_view_layout(&decor, attributes.as_ref())?;
            // The original callback tests the existing field; this is not
            // getContentCaptureManager and must not allocate or query a service.
            let capture = self.0.content_capture_manager.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
            if let Some(_capture) = capture {
                return Err(destroy_unpaired("ContentCaptureManager.updateWindowAttributes"));
            }
            Ok(())
        })();
        // Same fields/foreign targets retire before the manager's whole
        // Activity/component-code root at original failure readout.
        result
    }

    /// Original super.onResume, including its real Application/local dispatch ordering.
    /// A failed transition/autofill/capture receiver leaves mCalled at its original value.
    /// # Safety
    /// callback is this exact component, held on its original synchronous owner.
    pub unsafe fn super_on_resume(&self, callback: &ActivityCallbackReference)
        -> Result<(), CallbackFailure> {
        let activity = callback.as_reference();
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::Resumed, &activity, None)?;
        self.0.transition_state.on_resume()?;
        self.autofill_controller().on_activity_resumed()?;
        self.notify_content_capture(crate::native_activity::content_capture::RESUME)?;
        self.0.called.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Original super.onPause: lifecycle callbacks and Autofill precede capture and voice.
    /// The latter's checked RemoteException catch remains inside its actual IPC client.
    /// # Safety
    /// callback is the same paired Activity on its synchronous lifecycle owner.
    pub unsafe fn super_on_pause(&self, callback: &ActivityCallbackReference)
        -> Result<(), CallbackFailure> {
        let activity = callback.as_reference();
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::Paused, &activity, None)?;
        self.autofill_controller().on_activity_paused()?;
        self.notify_content_capture(crate::native_activity::content_capture::PAUSE)?;
        self.notify_voice_activity_event(crate::native_activity::voice::PAUSE)?;
        self.0.called.store(true, Ordering::Relaxed);
        Ok(())
    }

    /// Original Activity.onRestart's sole field write, not an onStart substitute.
    pub fn super_on_restart(&self) { self.0.called.store(true, Ordering::Relaxed); }

    /// Activity.onConfigurationChanged inherited by FallbackHome. The original
    /// Fragment, PhoneWindow, ActionBar and callback order is observable on MAIN.
    /// # Safety
    /// The callback names this same Activity and its image remains rooted.
    pub unsafe fn super_on_configuration_changed(&self, callback: &ActivityCallbackReference,
        configuration: &crate::native_configuration::ConfigurationReference) -> Result<(), CallbackFailure> {
        self.0.called.store(true, Ordering::Relaxed);
        self.0.fragments.dispatch_configuration_changed(configuration)?;
        let window = self.0.window.lock().unwrap_or_else(|error| error.into_inner()).clone();
        if let Some(window) = window { window.borrow_on_owner().on_configuration_changed()?; }
        if let Some(bar) = self.action_bar() { bar.on_configuration_changed(); }
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::ConfigurationChanged, &callback.as_reference(), None)?;
        let callbacks = self.0.destroy_fields.lock().unwrap_or_else(|error| error.into_inner())
            .callbacks_controller.clone();
        if let Some(callbacks) = callbacks { callbacks.dispatch_configuration_changed(configuration)?; }
        Ok(())
    }

    /// Original onRestoreInstanceState(Bundle), without inventing an mCalled check.
    /// # Safety
    /// Same Activity and Window/component roots on their synchronous owner.
    pub unsafe fn super_on_restore_instance_state(&self,
        state: Option<&crate::native_bundle_object::BundleReference>) -> Result<(), CallbackFailure> {
        let has_window = self.0.window.lock().unwrap_or_else(|error| error.into_inner()).is_some();
        if has_window {
            let state = state.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(hierarchy) = state.get_bundle("android:viewHierarchyState")? {
                // Re-read mWindow after the actual Bundle call, as the original
                // subsequent invokevirtual does; no storage loan crosses either.
                let window = self.0.window.lock().unwrap_or_else(|error| error.into_inner()).clone()
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                window.borrow_on_owner().restore_hierarchy_state(&hierarchy)?;
            }
        }
        Ok(())
    }

    /// Original Activity.onSaveInstanceState over the SAME Window, Bundle and Fragment manager.
    /// # Safety
    /// Same Activity component/code and original mutable Bundle stay rooted on this caller.
    pub unsafe fn super_on_save_instance_state(&self, callback: &ActivityCallbackReference,
        state: Option<&crate::native_bundle_object::BundleReference>) -> Result<(), CallbackFailure> {
        // Java evaluates mWindow.saveHierarchyState before the null Bundle invokevirtual.
        let window = self.0.window.lock().unwrap_or_else(|error| error.into_inner()).clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let hierarchy = window.borrow_on_owner().save_hierarchy_state()?;
        let state = state.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        state.put_bundle(Some("android:viewHierarchyState"), Some(hierarchy))?;
        if let Some(fragments) = self.0.fragments.save_all_state()? {
            state.put_parcelable(Some("android:fragments"), Some(fragments))?;
        }
        self.autofill_controller().on_save_instance_state(state)?;
        let activity = callback.as_reference();
        let mut reference = state.as_reference();
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::SaveInstanceState, &activity, Some(&mut reference))
    }

    /// Activity.java onStart: mCalled is written before loaders and callbacks, including
    /// when a later original receiver fails. DEBUG_LIFECYCLE is the original constant false.
    /// # Safety
    /// callback is this exact factory component on its original synchronous call owner.
    pub unsafe fn super_on_start(&self, callback: &ActivityCallbackReference)
        -> Result<(), CallbackFailure> {
        self.0.called.store(true, Ordering::Relaxed);
        self.0.fragments.do_loader_start()?;
        let activity = callback.as_reference();
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::Started, &activity, None)?;
        self.autofill_controller().on_activity_started()
    }

    /// Original Activity.onStop body. In particular, a later Autofill/voice failure occurs
    /// after mCalled=true and after the translucent callback was cleared, not before them.
    /// # Safety
    /// callback retains this exact component/image on the original synchronous owner.
    pub unsafe fn super_on_stop(&self, callback: &ActivityCallbackReference)
        -> Result<(), CallbackFailure> {
        if let Some(bar) = self.action_bar() { bar.set_show_hide_animation_enabled(false); }
        self.0.transition_state.on_stop()?;
        let activity = callback.as_reference();
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::Stopped, &activity, None)?;
        let old_callback = self.0.translucent_callback.lock()
            .unwrap_or_else(|error| error.into_inner()).take();
        drop(old_callback);
        self.0.called.store(true, Ordering::Relaxed);
        let intent = self.0.attachment.lock().unwrap_or_else(|error| error.into_inner()).intent.clone();
        self.autofill_controller().on_activity_stopped(intent.as_ref(),
            self.0.changing_configurations.load(Ordering::Relaxed))?;
        self.0.enter_animation_complete.store(false, Ordering::Relaxed);
        self.notify_voice_activity_event(crate::native_activity::voice::STOP)
    }

    /// Original Activity.onDestroy's explicit cleanup. Constructor-null lazy objects skip
    /// their branches; an allocated receiver is never confused with that original null.
    /// # Safety
    /// The original component/image and this base remain rooted throughout this call.
    pub unsafe fn super_on_destroy(&self, callback: &ActivityCallbackReference)
        -> Result<(), CallbackFailure> {
        self.0.called.store(true, Ordering::Relaxed);
        self.autofill_controller().on_activity_destroyed()?;
        let dialogs = self.0.destroy_fields.lock()
            .unwrap_or_else(|error| error.into_inner()).managed_dialogs.clone();
        if let Some(dialogs) = dialogs {
            if !dialogs.is_empty() {
                return Err(destroy_unpaired("ManagedDialog.isShowing/dismiss"));
            }
            let old = self.0.destroy_fields.lock()
                .unwrap_or_else(|error| error.into_inner()).managed_dialogs.take();
            drop(old);
        }
        {
            let _monitor = self.0.managed_cursors.enter();
            let mut cursors = self.0.managed_cursor_objects.lock()
                .unwrap_or_else(|error| error.into_inner());
            if !cursors.is_empty() {
                return Err(destroy_unpaired("ManagedCursor.close"));
            }
            cursors.clear();
        }
        let search = self.0.destroy_fields.lock()
            .unwrap_or_else(|error| error.into_inner()).search_manager.clone();
        if search.is_some() { return Err(destroy_unpaired("SearchManager.stopSearch")); }
        if let Some(bar) = self.action_bar() { bar.destroy()?; }
        let activity = callback.as_reference();
        self.dispatch_activity_lifecycle_callbacks(ActivityEvent::Destroyed, &activity, None)?;
        self.notify_content_capture(crate::native_activity::content_capture::STOP)?;
        let translation = self.0.destroy_fields.lock()
            .unwrap_or_else(|error| error.into_inner()).ui_translation_controller.clone();
        if translation.is_some() {
            return Err(destroy_unpaired("UiTranslationController.onActivityDestroyed"));
        }
        self.unregister_default_back_callback()?;
        let callbacks = self.0.destroy_fields.lock()
            .unwrap_or_else(|error| error.into_inner()).callbacks_controller.clone();
        if callbacks.is_some() {
            return Err(destroy_unpaired("ComponentCallbacksController.clearCallbacks"));
        }
        Ok(())
    }

    /// Original Activity.onTrimMemory, including Fragment and Context callbacks.
    pub fn on_trim_memory(&self, level:i32)->Result<(),CallbackFailure>{
        self.0.called.store(true,Ordering::Relaxed);
        self.0.fragments.dispatch_trim_memory(level)?;
        let callbacks=self.0.destroy_fields.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).callbacks_controller.clone();
        if let Some(callbacks)=callbacks { callbacks.dispatch_trim_memory(level)?; }
        Ok(())
    }

    /// Original super.onPostResume. Its voice IPC is deliberately after makeActive and
    /// the ActionBar animation call, not folded into onResume or posted on a new Handler.
    /// # Safety
    /// callback belongs to this same factory component on its original owner.
    pub unsafe fn super_on_post_resume(&self, _callback: &ActivityCallbackReference)
        -> Result<(), CallbackFailure> {
        let window = self.0.window.lock().unwrap_or_else(|error| error.into_inner()).clone();
        if let Some(window) = window { window.borrow_on_owner().make_active()?; }
        if let Some(bar) = self.action_bar() { bar.set_show_hide_animation_enabled(true); }
        self.notify_voice_activity_event(crate::native_activity::voice::RESUME)?;
        self.0.called.store(true, Ordering::Relaxed);
        Ok(())
    }
}


#[derive(Debug)]
struct FragmentInflationUnpaired;
impl std::fmt::Display for FragmentInflationUnpaired {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str("Activity Factory2 requires the original FragmentManager.onCreateView receiver")
    }
}
impl std::error::Error for FragmentInflationUnpaired {}

#[derive(Debug)]
struct DestroyUnpaired(&'static str);
impl std::fmt::Display for DestroyUnpaired {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(output, "Activity.onDestroy has not paired the original {} receiver", self.0)
    }
}
impl std::error::Error for DestroyUnpaired {}
fn destroy_unpaired(receiver: &'static str) -> CallbackFailure {
    CallbackFailure::new(DestroyUnpaired(receiver))
}
