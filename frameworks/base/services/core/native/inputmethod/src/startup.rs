// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Lifecycle/systemRunning registrations and per-user overlay resource initialization.
//! This child module operates on the canonical service fields under the original ImfLock.
#[cfg(target_os = "android")]
use native_framework::native_intent;
#[cfg(target_os = "android")]
use native_framework::native_log_output;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
#[cfg(target_os = "android")]
use native_framework::{native_activity_thread_runtime, native_background_thread, native_package_monitor};
use native_activity_thread_runtime::{BroadcastDelivery, BroadcastPendingResult,
    NativeBroadcastReceiver, NativeBroadcastReceiverObject, ReceiverCallbackError,
    ReceiverRegistrationSpec};
use native_package_monitor::{PackageCallbacks, PackageEvents};
use std::cell::{Cell, RefCell};
use crate::input_method::overlay_boolean::OverlayBoolean;

struct HardKeyboardListener { service: Arc<InputMethodManagerService> }
impl crate::window_manager::window_manager_local_service::HardKeyboardStatusChangeListener for HardKeyboardListener {
    fn on_hard_keyboard_status_change(&self, available: bool) -> Result<(), CallbackFailure> {
        self.service.send(Message::HardKeyboardSwitchChanged(available), 4000)
    }
}

struct SystemReceiver { service: Weak<InputMethodManagerService> }
impl NativeBroadcastReceiver for SystemReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, _: &mut BroadcastPendingResult)
        -> Result<(), ReceiverCallbackError> {
        let service = self.service.upgrade().ok_or_else(|| ReceiverCallbackError::Original(
            boundary("Published IMMS system receiver lost its original service root")))?;
        match delivery.intent.action.as_deref() {
            Some("android.intent.action.USER_ADDED" | "android.intent.action.USER_REMOVED") =>
                service.update_current_profile_ids().map_err(ReceiverCallbackError::Original),
            Some("android.intent.action.LOCALE_CHANGED") =>
                service.on_action_locale_changed().map_err(ReceiverCallbackError::Original),
            _ => {
                native_log_output::warning_record(native_log_output::SYSTEM, TAG,
                    &format!("Unexpected intent {}", delivery.intent));
                Ok(())
            },
        }
    }
}
struct AllUsersReceiver { service: Weak<InputMethodManagerService> }
impl NativeBroadcastReceiver for AllUsersReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, pending: &mut BroadcastPendingResult)
        -> Result<(), ReceiverCallbackError> {
        let service = self.service.upgrade().ok_or_else(|| ReceiverCallbackError::Original(
            boundary("Published IMMS all-users receiver lost its original service root")))?;
        if delivery.intent.action.as_deref() == Some("android.intent.action.CLOSE_SYSTEM_DIALOGS") {
            // This actual ReceiverDispatcher invocation supplied the original PendingResult.
            // There is no synthetic pending result or substitution of the Context's user.
            let user = pending.sending_user_id();
            if user != -1 && user != service.settings.current_user_id() { return Ok(()); }
            let _monitor = IMF_LOCK.lock();
            service.menu.get().ok_or_else(|| ReceiverCallbackError::Original(
                native_throwable_sdk::null_pointer_message(None)))?
                .hide_input_method_menu_locked().map_err(ReceiverCallbackError::Original)
        } else {
            native_log_output::warning_record(native_log_output::SYSTEM, TAG,
                &format!("Unexpected intent {}", delivery.intent));
            Ok(())
        }
    }
}
struct PackageReceiver {
    service: Weak<InputMethodManagerService>,
    events: PackageEvents,
}
impl NativeBroadcastReceiver for PackageReceiver {
    fn on_receive(&mut self, delivery: &BroadcastDelivery, pending: &mut BroadcastPendingResult)
        -> Result<(), ReceiverCallbackError> {
        let service = self.service.upgrade().ok_or_else(|| ReceiverCallbackError::Original(
            boundary("Published IMMS PackageMonitor lost its original service root")))?;
        let callbacks = ImePackageCallbacks {
            service: &service, changed: RefCell::new(Vec::new()), ime_appeared: Cell::new(false),
        };
        if let Some(code) = self.events.receive(&delivery.intent, &callbacks)? {
            let mut result = pending.result();
            result.code = code;
            pending.set_result(result)?;
        }
        Ok(())
    }
}

// The original MyPackageMonitor collects these names on its registered Handler
// for the current delivery. The known IMEs remain on the service under ImfLock.
struct ImePackageCallbacks<'a> {
    service: &'a InputMethodManagerService,
    changed: RefCell<Vec<String>>,
    ime_appeared: Cell<bool>,
}

impl ImePackageCallbacks<'_> {
    fn current_user(&self, state: &PackageEvents) -> bool {
        state.changing_user() == self.service.settings.current_user_id()
    }

    fn should_rebuild(&self) -> bool {
        if self.ime_appeared.get() { return true; }
        let monitor = lock(&self.service.package_monitor);
        self.changed.borrow().iter().any(|package| monitor.known_ime_packages().contains(package))
    }

    fn clear_subtypes(&self, list: &mut dyn Iterator<Item = Arc<InputMethodInfo>>, user: i32)
        -> Result<bool, CallbackFailure> {
        let additional = lock(&self.service.additional_subtypes).clone();
        let mut changed = false;
        for ime in list {
            additional.remove(ime.id());
            changed = true;
        }
        if changed {
            additional_subtypes::save(&additional, &self.service.method_map, user)?;
        }
        Ok(changed)
    }

    fn previous_ime_still_installed(&self, info: &InputMethodInfo, user: i32) -> Result<bool, CallbackFailure> {
        let service = &info.service().service;
        let component = native_intent::ComponentName::new(service.packageName.clone(), service.className.clone());
        match self.service.package_manager_for_user(user)?.service_info_facts(&component, 0) {
            Ok(_) => Ok(true),
            Err(original) if native_throwable_sdk::has_catch_membership(&original,
                native_throwable_sdk::CatchMembership::NameNotFound) => Ok(false),
            Err(original) => Err(original),
        }
    }
}

impl PackageCallbacks for ImePackageCallbacks<'_> {
    fn appeared(&self, state: &PackageEvents, package: &str) -> Result<(), CallbackFailure> {
        if !self.ime_appeared.get() {
            let manager = self.service.package_manager_for_user(state.changing_user())?;
            let mut intent = native_intent::Intent::with_action(crate::input_method::SERVICE_INTERFACE);
            intent.package_name = Some(package.to_owned());
            let services = manager.query_intent_services_as_user(&intent, 0x200, state.changing_user())?;
            self.ime_appeared.set(!services.is_empty());
        }
        self.changed.borrow_mut().push(package.to_owned());
        Ok(())
    }

    fn disappeared(&self, _: &PackageEvents, package: &str) -> Result<(), CallbackFailure> {
        self.changed.borrow_mut().push(package.to_owned());
        Ok(())
    }

    fn package_modified(&self, _: &PackageEvents, package: &str) -> Result<(), CallbackFailure> {
        self.changed.borrow_mut().push(package.to_owned());
        Ok(())
    }

    fn suspended(&self, _: &PackageEvents, packages: Option<&[Option<String>]>)
        -> Result<(), CallbackFailure> {
        self.changed.borrow_mut().extend(packages.into_iter().flatten().flatten().cloned());
        Ok(())
    }

    fn unsuspended(&self, state: &PackageEvents, packages: Option<&[Option<String>]>)
        -> Result<(), CallbackFailure> {
        self.suspended(state, packages)
    }

    fn data_cleared(&self, state: &PackageEvents, package: &str, _: i32) -> Result<(), CallbackFailure> {
        let _monitor = IMF_LOCK.lock();
        if !self.current_user(state) { return Ok(()); }
        let methods = lock(&self.service.method_list).clone();
        let mut removed = methods.into_iter().filter(|ime| ime.package_name() == package);
        if self.clear_subtypes(&mut removed, state.changing_user())? {
            self.changed.borrow_mut().push(package.to_owned());
        }
        Ok(())
    }

    fn force_stop(&self, state: &PackageEvents, _: &native_intent::Intent, _: i32, doit: bool)
        -> Result<bool, CallbackFailure> {
        let _monitor = IMF_LOCK.lock();
        if !self.current_user(state) { return Ok(false); }
        let Some(id) = self.service.settings.selected_input_method()? else { return Ok(false); };
        let current = lock(&self.service.method_list).iter().find(|ime| ime.id() == id).cloned();
        let affects_current = current.is_some_and(|ime| state.disappearing(ime.package_name()) != 0);
        if affects_current && doit {
            self.service.reset_selected_input_method_and_subtype_locked("")?;
            self.service.choose_new_default_ime_locked()?;
        }
        Ok(affects_current)
    }

    fn finish_changes(&self, state: &PackageEvents) -> Result<(), CallbackFailure> {
        let _monitor = IMF_LOCK.lock();
        if !self.current_user(state) || !self.should_rebuild() { return Ok(()); }
        let user = state.changing_user();
        let methods = lock(&self.service.method_list).clone();
        let selected = self.service.settings.selected_input_method()?;
        let mut current = None;
        if let Some(id) = selected.as_deref() {
            for ime in &methods {
                if ime.id() == id { current = Some(ime.clone()); }
                match state.disappearing(ime.package_name()) {
                    2 | 3 => { self.service.set_input_method_enabled_locked(ime.id(), false)?; },
                    1 => { self.clear_subtypes(&mut std::iter::once(ime.clone()), user)?; },
                    _ => (),
                }
            }
        }
        self.service.build_input_method_list_locked(false)?;
        let mut changed = false;
        if let Some(ime) = current.as_ref() {
            if matches!(state.disappearing(ime.package_name()), 2 | 3)
                && !self.previous_ime_still_installed(ime, user)?
            {
                let back = lock(&self.service.fields).back_disposition;
                self.service.update_system_ui_with_visibility_locked(0, back)?;
                if !self.service.choose_new_default_ime_locked()? {
                    changed = true;
                    current = None;
                    self.service.reset_selected_input_method_and_subtype_locked("")?;
                }
            }
        }
        if let Some(ime) = current {
            changed |= state.modified(ime.package_name());
        } else {
            changed = self.service.choose_new_default_ime_locked()?;
        }
        if changed { self.service.update_from_settings_locked(false)?; }
        Ok(())
    }
}

pub(super) fn init_pool_failure(error: crate::native_system_service::SystemServerInitTaskError) -> CallbackFailure {
    if error.exception().is_normal() { CallbackFailure::new(error) }
    else { unsafe { CallbackFailure::from_uncaught(error.exception().clone_failure()) } }
}

impl InputMethodManagerService {
    /// Original phase-550 initialization and registrations on this same published service.
    pub fn system_running(self: &Arc<Self>) -> Result<(), CallbackFailure> {
        let _monitor = IMF_LOCK.lock();
        if lock(&self.fields).system_ready { return Ok(()); }
        lock(&self.fields).system_ready = true;
        let locales = locale_matching::configuration(self.resources()?)?.locales;
        let previous = lock(&self.fields).last_system_locales.replace(locales);
        drop(previous);
        let user = self.settings.current_user_id();
        let unlocked = self.user_manager.as_ref()
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?
            .is_user_unlocking_or_unlocked(user)?;
        self.settings.switch_current_user(user, !unlocked)?;
        let status_bar = crate::native_statusbar::internal::get();
        let previous = std::mem::replace(&mut *lock(&self.status_bar), status_bar);
        drop(previous);
        let status_bar = lock(&self.status_bar).clone();
        if let Some(status_bar) = status_bar {
            status_bar.set_icon_visibility(&self.slot_ime, false)?;
        }
        self.update_system_ui_locked()?;
        let show = self.resources()?.boolean(r::SHOW_ONGOING_IME_SWITCHER).map_err(resource_failure)?;
        lock(&self.fields).show_ongoing_ime_switcher_for_phones = show;
        if show {
            self.window_manager.as_ref().and_then(|binding| binding.upgrade())
                .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?
                .set_on_hard_keyboard_status_change_listener(
                Some(Arc::new(HardKeyboardListener { service: self.clone() })))?;
        }

        let owner = self.clone();
        let future = crate::native_system_service::SystemServerInitThreadPool::submit(
            "Lazily initialize IMMS#mImeDrawsImeNavBarRes", move || {
                // The same IMF monitor prevents completion before the submitter stores its
                // Future. Clear-before-user-check is original even on a failed resource read.
                let _monitor = IMF_LOCK.lock();
                let previous = lock(&owner.ime_nav_future).take();
                drop(previous);
                if user != owner.settings.current_user_id() { return Ok(()); }
                owner.maybe_init_ime_navbar_config_locked(user).map_err(|error|
                    crate::native_system_service::SystemServerInitTaskError::from_callback_failure(
                        error.to_string(), error))
            }).map_err(init_pool_failure)?;
        let previous = lock(&self.ime_nav_future).replace(Arc::new(future));
        drop(previous);

        let handler = native_background_thread::BackgroundThread::process_shared()
            .map_err(native_handler_runtime::callback_failure_from_io)?.handler();
        let context = native_package_monitor::PackageMonitorContext {
            application_context: self.context.clone(), package_name: self.context.package_name(),
            feature_id: self.context.attribution_tag().map(str::to_owned),
            user_id: self.context.registration_user_id(),
        };
        let registration = lock(&self.package_monitor).registration.clone();
        registration.register_in_context(&context,
            "com.android.server.inputmethod.InputMethodManagerService$MyPackageMonitor",
            Box::new(PackageReceiver { service: Arc::downgrade(self), events: PackageEvents::new() }),
            &handler, Some(-1), true)?;
        self.settings_observer.register_content_observer_locked(self, user)?;

        let mut system_filter = native_intent::IntentFilter::default();
        for action in ["android.intent.action.USER_ADDED", "android.intent.action.USER_REMOVED",
            "android.intent.action.LOCALE_CHANGED"] { system_filter.add_action(action); }
        self.register_startup_receiver("com.android.server.inputmethod.InputMethodManagerService$ImmsBroadcastReceiverForSystemUser",
            Box::new(SystemReceiver { service: Arc::downgrade(self) }), system_filter,
            self.context.registration_user_id(), 0)?;
        let mut all_filter = native_intent::IntentFilter::default();
        all_filter.add_action("android.intent.action.CLOSE_SYSTEM_DIALOGS");
        self.register_startup_receiver("com.android.server.inputmethod.InputMethodManagerService$ImmsBroadcastReceiverForAllUsers",
            Box::new(AllUsersReceiver { service: Arc::downgrade(self) }), all_filter, -1, 2)?;

        let selected = self.settings.selected_input_method()?;
        self.build_input_method_list_locked(selected.as_ref().map_or(true, |id| id.is_empty()))?;
        self.update_from_settings_locked(true)?;
        // Argument evaluation precedes the utility's Resources.getSystem/TSMS lookup.
        let manager = self.package_manager_for_user(user)?;
        let enabled = self.settings.enabled_input_method_list()?;
        self.disable_non_selected_system_imes_until_used(&manager, user, &enabled)
    }

    fn register_startup_receiver(&self, class: &str, receiver: Box<dyn NativeBroadcastReceiver>,
        filter: native_intent::IntentFilter, user: i32, flags: u32) -> Result<(), CallbackFailure> {
        let receiver = NativeBroadcastReceiverObject::new_with_class(class, receiver);
        let registered = native_activity_thread_runtime::platform_receiver_in_context(
            &self.context, &receiver, None)?;
        let _ = registered.register_filter(ReceiverRegistrationSpec {
            filter, package_name: self.context.package_name(),
            feature_id: self.context.attribution_tag().map(str::to_owned),
            receiver_id: Some(format!("{class}@{}", receiver.identity_hash_code())),
            required_permission: None, user_id: user, flags,
        }).map_err(|error| error.into_callback_failure())?;
        Ok(())
    }

    fn maybe_init_ime_navbar_config_locked(&self, target: i32) -> Result<(), CallbackFailure> {
        let parent = self.user_manager.as_ref()
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?
            .get_profile_parent_id(target)?;
        let previous = lock(&self.ime_nav_resource).clone();
        if let Some(previous) = previous.filter(|resource| resource.user_id() != parent) {
            previous.close()?;
            let previous = lock(&self.ime_nav_resource).take();
            drop(previous);
        }
        if lock(&self.ime_nav_resource).is_none() {
            let context = if self.context.registration_user_id() == parent { self.context.clone() }
                else { self.context.create_system_context_as_user(parent as u32) };
            let binding = self.self_binding.clone();
            let resource = OverlayBoolean::create(context, r::CONFIG_IME_DRAWS_IME_NAV_BAR,
                self.handler.handler(), Arc::new(move |resource| {
                    let owner = binding.upgrade().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
                    let _monitor = IMF_LOCK.lock();
                    let current = lock(&owner.ime_nav_resource).clone();
                    if current.as_ref().map_or(false, |current| Arc::ptr_eq(current, resource)) {
                        owner.send_on_nav_button_flags_changed_locked()?;
                    }
                    Ok(())
                }))?;
            let previous = lock(&self.ime_nav_resource).replace(resource);
            drop(previous);
        }
        Ok(())
    }

    fn update_current_profile_ids(&self) -> Result<(), CallbackFailure> {
        let ids = self.user_manager.as_ref()
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?
            .get_profile_ids(self.settings.current_user_id(), false)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        self.settings.set_current_profile_ids(ids);
        Ok(())
    }
    fn on_action_locale_changed(&self) -> Result<(), CallbackFailure> {
        let _monitor = IMF_LOCK.lock();
        let locales = locale_matching::configuration(self.resources()?)?.locales;
        if lock(&self.fields).last_system_locales.as_ref() == Some(&locales) { return Ok(()); }
        self.build_input_method_list_locked(true)?;
        self.reset_default_ime_locked()?;
        self.update_from_settings_locked(true)?;
        let previous = lock(&self.fields).last_system_locales.replace(locales);
        drop(previous);
        Ok(())
    }
    fn reset_default_ime_locked(&self) -> Result<(), CallbackFailure> {
        if let Some(id) = self.binding()?.selected_id() {
            let info = lock(&self.method_map).get(&id).cloned()
                .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
            if !info.is_system() { return Ok(()); }
        }
        let enabled = self.settings.enabled_input_method_list()?;
        let candidates = selection::default_enabled(&self.context, &enabled, false)?;
        let Some(info) = candidates.first() else {
            native_log_output::info_record(native_log_output::SYSTEM, TAG, "No default found");
            return Ok(());
        };
        self.set_selected_input_method_and_subtype_locked(Some(info), -1, false)
    }
    fn update_from_settings_locked(&self, enabled_changed: bool) -> Result<(), CallbackFailure> {
        self.update_input_methods_from_settings_locked(enabled_changed)?;
        self.menu.get().ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?
            .update_keyboard_from_settings_locked()
    }
    pub(super) fn update_system_ui_locked(&self) -> Result<(), CallbackFailure> {
        let vis = lock(&self.fields).ime_window_visibility;
        let back = lock(&self.fields).back_disposition;
        self.update_system_ui_with_visibility_locked(vis, back)
    }
    pub(super) fn update_system_ui_with_visibility_locked(&self, mut vis: i32, back: i32) -> Result<(), CallbackFailure> {
        if self.binding()?.current_token().is_none() { return Ok(()); }
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        if !lock(&self.fields).current_perceptible {
            if vis & 2 != 0 { vis = (vis & !2) | 8; }
        } else { vis &= !8; }
        let show_switcher = self.should_show_ime_switcher_locked(vis)?;
        let status_bar = lock(&self.status_bar).clone();
        if let Some(status_bar) = status_bar {
            let display = lock(&self.fields).current_token_display;
            let token = self.binding()?.current_token();
            status_bar.set_ime_window_status(display, token.as_ref(), vis, back, show_switcher)?;
        }
        Ok(())
    }

    fn package_manager_for_user(&self, user: i32)
        -> Result<native_framework::native_context_impl::NativeContextPackageManager, CallbackFailure> {
        let context = if self.context.registration_user_id() == user { self.context.clone() }
            else { self.context.create_system_context_as_user(user as u32) };
        context.package_manager().map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .ok_or_else(|| native_throwable_sdk::null_pointer_message(None))
    }

    pub(super) fn update_input_methods_from_settings_locked(&self, enabled_changed: bool)
        -> Result<(), CallbackFailure> {
        if enabled_changed {
            let manager = self.package_manager_for_user(self.settings.current_user_id())?;
            for info in self.settings.enabled_input_method_list()? {
                let application = match manager.application_info_classified(info.package_name(), 0x8000) {
                    Ok(application) => Some(application),
                    Err(error) if native_throwable_sdk::has_catch_membership(&error,
                        native_throwable_text_abi::CatchMembership::NameNotFound) => None,
                    Err(error) => return Err(error),
                };
                if application.as_ref().map_or(false, |application| application.enabledSetting == 4) {
                    manager.set_application_enabled_setting(info.package_name(), 0, 1)?;
                }
            }
        }
        let mut id = self.settings.selected_input_method()?;
        if id.as_ref().map_or(true, |id| id.is_empty()) && self.choose_new_default_ime_locked()? {
            id = self.settings.selected_input_method()?;
        }
        if let Some(id) = id.filter(|id| !id.is_empty()) {
            let result = (|| {
                let subtype = self.settings.selected_subtype_id(&id)?;
                self.set_input_method_locked(&id, subtype)
            })();
            match result {
                Ok(()) => {},
                Err(error) if native_throwable_sdk::has_catch_membership(&error,
                    native_throwable_text_abi::CatchMembership::IllegalArgument) => {
                    log_warning_exception(&format!("Unknown input method from prefs: {id}"), &error)?;
                    self.reset_current_method_and_client_locked(5)?;
                },
                Err(error) => return Err(error),
            }
        } else { self.reset_current_method_and_client_locked(4)?; }
        self.switching.reset(&self.context)?;
        self.hardware_shortcuts.reset(&self.settings)?;
        self.send_on_nav_button_flags_changed_locked()
    }

    fn set_input_method_locked(&self, id: &str, subtype_id: i32) -> Result<(), CallbackFailure> {
        let info = lock(&self.method_map).get(id).cloned().ok_or_else(||
            native_throwable_sdk::illegal_argument_message(Some(
                &format!("Unknown id: {id}").to_utf16_vec())))?;
        if self.binding()?.selected_id().as_deref() == Some(id) {
            let user = self.settings.current_user_id();
            if info.subtype_count() == 0 {
                return self.notify_input_method_subtype_changed_locked(user, Some(&info), None);
            }
            let old = lock(&self.fields).current_subtype.clone();
            let next = if subtype_id >= 0 && subtype_id < info.subtype_count() {
                info.subtype_at(subtype_id)?
            } else { self.current_input_method_subtype_locked()? };
            let (Some(next), Some(old)) = (next.as_ref(), old.as_ref()) else {
                // Object.toString uses the subtype's original overridden hashCode, not an
                // address hash or a replacement identity for this immutable allocation.
                let object_string = |value: &Option<Arc<InputMethodSubtype>>| value.as_ref()
                    .map_or_else(|| "null".into(), |subtype| format!(
                        "android.view.inputmethod.InputMethodSubtype@{:x}", subtype.hash_code() as u32));
                native_log_output::warning_record(native_log_output::SYSTEM, TAG, &format!(
                    "Illegal subtype state: old subtype = {}, new subtype = {}",
                    object_string(&old), object_string(&next)));
                return self.notify_input_method_subtype_changed_locked(user, Some(&info), None);
            };
            if next.as_ref() != old.as_ref() {
                self.set_selected_input_method_and_subtype_locked(Some(&info), subtype_id, true)?;
                if self.binding()?.current_method().is_some() {
                    self.update_system_ui_locked()?;
                    return Err(boundary("IInputMethodInvoker.changeInputMethodSubtype is not yet paired"));
                }
            }
            return Ok(());
        }
        let _identity = native_framework::native_binder_process::BinderCallingIdentity::clear();
        self.set_selected_input_method_and_subtype_locked(Some(&info), subtype_id, false)?;
        self.binding()?.set_selected_id(Some(id.to_owned()));
        if self.activity_manager.as_ref().ok_or_else(||
            native_throwable_sdk::null_pointer_message(None))?.is_system_ready() {
            let mut intent = native_intent::Intent::with_action("android.intent.action.INPUT_METHOD_CHANGED");
            intent.flags |= 0x2000_0000;
            intent.extra_input_method_id = Some(id.to_owned());
            self.context.send_broadcast_as_user(intent, -2, None)?;
        }
        self.unbind_current_client_locked(2)
    }

    fn reset_current_method_and_client_locked(&self, reason: i32) -> Result<(), CallbackFailure> {
        self.binding()?.set_selected_id(None);
        self.binding()?.unbind_current_method()?;
        self.unbind_current_client_locked(reason)
    }

    fn disable_non_selected_system_imes_until_used(&self,
        manager: &native_framework::native_context_impl::NativeContextPackageManager, user: i32,
        enabled: &[Arc<InputMethodInfo>]) -> Result<(), CallbackFailure> {
        let packages = Resources::system().string_array_classified(r::CONFIG_DISABLED_UNTIL_USED_PREINSTALLED_IMES)
            .map_err(resource_failure)?;
        if packages.is_empty() { return Ok(()); }
        let spell_checker = crate::textservices::internal::TextServicesManagerInternal::get()
            .current_spell_checker_package_name(user)?;
        for package in packages {
            let package = package.ok_or_else(|| native_throwable_sdk::null_pointer_message(None))?;
            if enabled.iter().any(|info| info.package_name() == package) { continue; }
            if spell_checker.as_deref() == Some(&package) { continue; }
            let application = match manager.application_info_classified(&package, 0x8000) {
                Ok(application) => application,
                Err(error) if native_throwable_sdk::has_catch_membership(&error,
                    native_throwable_text_abi::CatchMembership::NameNotFound) => continue,
                Err(error) => return Err(error),
            };
            if !application.systemApp { continue; }
            let state = match manager.application_enabled_setting(&package) {
                Ok(state) => state,
                Err(error) if native_throwable_sdk::has_catch_membership(&error,
                    native_throwable_text_abi::CatchMembership::IllegalArgument) => {
                    log_warning_exception(&format!("getApplicationEnabledSetting failed. packageName={package} userId={user}"), &error)?;
                    continue;
                },
                Err(error) => return Err(error),
            };
            if state == 0 || state == 1 {
                match manager.set_application_enabled_setting(&package, 4, 0) {
                    Ok(()) => {},
                    Err(error) if native_throwable_sdk::has_catch_membership(&error,
                        native_throwable_text_abi::CatchMembership::IllegalArgument) => {
                        log_warning_exception(&format!("setApplicationEnabledSetting failed. packageName={package} userId={user}"), &error)?;
                    },
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(())
    }
    pub(in crate::input_method) fn schedule_switch_user(&self, _user: i32) -> Result<(), CallbackFailure> {
        let _monitor = IMF_LOCK.lock();
        Err(boundary("IMMS user-switch hide/task replacement is not yet paired"))
    }
}
