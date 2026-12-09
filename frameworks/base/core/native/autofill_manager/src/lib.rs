// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/autofill/AutofillManager.java
// Copyright (C) 2017 The Android Open Source Project

//! Original Context-cached AutofillManager cold constructor and TextView's
//! actual notifyValueChanged. Nullable service is not a missing-manager result.
//! Session creation/fill remain explicit positive branches, never fake success.
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_handler_runtime::CallbackFailure;
use crate::native_autofill_manager_reference::{AutofillClient, AutofillManagerReference, AutofillManagerOwner, AutofillView};
use crate::native_array_set::{Utf16StringSet, empty::ArraySet};
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
mod flags;
pub(crate) mod value;

// Original android.view.autofill.Helper's shared process flags.
static DEBUG: AtomicBool = AtomicBool::new(false);
static VERBOSE: AtomicBool = AtomicBool::new(false);
/// Current shared Helper.sVerbose flag, including the original constructor's
/// updates from AutofillOptions.loggingLevel.
pub fn verbose() -> bool { VERBOSE.load(Ordering::Relaxed) }

/// The same notifying View, borrowed only during its real notification.
pub trait ValueChangedView {
    /// Returns the inherited View belonging to this same notifying allocation.
    fn original_view(&self) -> Arc<crate::native_view::View>;
    /// Leases the actual current text for EditText, including a read failure.
    /// Other view types have no EditText value.
    fn original_edit_text(&self) -> Result<Option<crate::native_spannable::TextLease>, CallbackFailure>;
    /// Dispatches the original setAutofilled on this same concrete View.
    /// # Safety
    /// Keep the complete receiver, Context and declaring sources on the actual
    /// serialized hierarchy owner through virtual effects and any escaping
    /// CallbackFailure's final release return. No View field loan spans a virtual call.
    unsafe fn set_autofilled(&self, filled: bool, hide: bool) -> Result<(), CallbackFailure>;
}
#[allow(dead_code)]
struct Flags {
    dialog_enabled: bool, dialog_hints: Vec<Vec<u16>>, suppress_credential_dialog: bool,
    on_unimportant: bool, filtered_important: bool, all_types: bool,
    non_autofillable_ime_actions: Utf16StringSet, multiline_filter: bool,
    fully_denied: bool, fully_allowed: bool, partially_denied: bool, partially_allowed: bool,
    denied_activities: Utf16StringSet, allowed_activities: Utf16StringSet,
    include_not_none: bool, include_children: bool,
}
impl Flags {
    fn new() -> Self { Self { dialog_enabled: false, dialog_hints: Vec::new(),
        suppress_credential_dialog: false, on_unimportant: false, filtered_important: false,
        all_types: false, non_autofillable_ime_actions: Utf16StringSet::new(), multiline_filter: false,
        fully_denied: false, fully_allowed: false, partially_denied: false, partially_allowed: false,
        denied_activities: Utf16StringSet::new(), allowed_activities: Utf16StringSet::new(),
        include_not_none: false, include_children: false } }
}
struct State {
    session: i32, state: i32, enabled: bool,
    last_autofilled_data: Option<native_application_abi::SharedReference>,
    has_credential_field: bool,
    id_shown_fill_ui: Option<Arc<crate::native_autofill_id::AutofillId>>,
}
/// Cold constructor and value-change client state of the Context-cached
/// AutofillManager. A null service still retains this actual manager instance
/// and its own monitor, options and flags.
pub struct AutofillManager {
    _metrics: crate::native_metrics_logger::MetricsLogger,
    service: Option<binder::SpIBinder>,
    monitor: parking_lot::ReentrantMutex<()>,
    state: Mutex<State>,
    options: Mutex<Option<Arc<crate::native_autofill_options::AutofillOptions>>>,
    requested: AtomicBool,
    flags: Mutex<Flags>,
    _all_tracked_views: ArraySet<Arc<crate::native_autofill_id::AutofillId>>,
    // Same original Context getter edges, weak in the resident cache. Every
    // outward reference keeps that actual Context alive through RETURN.
    client: Box<dyn Fn() -> Result<Option<Arc<dyn AutofillClient>>, CallbackFailure> + Send + Sync>,
    current_options: Box<dyn Fn() -> Result<Option<Arc<crate::native_autofill_options::AutofillOptions>>, CallbackFailure> + Send + Sync>,
}
impl AutofillManager {
    /// The fetcher has evaluated nullable ServiceManager.getService first. The
    /// original ctx.getOuterContext/options/package getters are evaluated by
    /// the caller here, at their real constructor positions, not ahead of it.
    pub fn new(service: Option<binder::SpIBinder>,
        options: impl FnOnce() -> Result<Option<Arc<crate::native_autofill_options::AutofillOptions>>, CallbackFailure>,
        package: impl FnOnce() -> Result<Option<Vec<u16>>, CallbackFailure>,
        client: impl Fn() -> Result<Option<Arc<dyn AutofillClient>>, CallbackFailure> + Send + Sync + 'static,
        current_options: impl Fn() -> Result<Option<Arc<crate::native_autofill_options::AutofillOptions>>, CallbackFailure> + Send + Sync + 'static)
        -> Result<Arc<Self>, CallbackFailure> {
        let metrics = crate::native_metrics_logger::MetricsLogger::new();
        // Each ArraySet field is a separate original object; the constructor
        // does not manufacture an ID, read a service feature or add a client.
        let initial_flags = Flags::new();
        let tracked = ArraySet::new();
        let this = Arc::new(Self { _metrics: metrics, service,
            monitor: parking_lot::ReentrantMutex::new(()),
            state: Mutex::new(State { session: i32::MAX, state: 0, enabled: false,
                last_autofilled_data: None, has_credential_field: false, id_shown_fill_ui: None }),
            options: Mutex::new(None), requested: AtomicBool::new(false),
            flags: Mutex::new(initial_flags), _all_tracked_views: tracked,
            client: Box::new(client), current_options: Box::new(current_options) });
        {
            *this.options.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = options()?;
            this.requested.store(false, Ordering::Relaxed);
            let enabled = flags::boolean("autofill_dialog_enabled", false)?;
            this.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).dialog_enabled = enabled;
            let hints = flags::hints()?;
            this.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).dialog_hints = hints;
            let enabled = flags::boolean("autofill_credential_manager_suppress_fill_and_save_dialog", true)?;
            this.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).suppress_credential_dialog = enabled;
            if DEBUG.load(Ordering::Relaxed) {
                let flags = this.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                let mut message: Vec<u16> = format!("Fill dialog is enabled:{}, hints=[", flags.dialog_enabled).to_utf16_vec();
                for (index, hint) in flags.dialog_hints.iter().enumerate() {
                    if index != 0 { message.extend(", ".encode_utf16()); }
                    message.extend_from_slice(hint);
                }
                message.push(93);
                drop(flags);
                log(3, &message);
            }
            if let Some(options) = this.options.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref() {
                DEBUG.store(options.logging_level & 2 != 0, Ordering::Relaxed);
                VERBOSE.store(options.logging_level & 4 != 0, Ordering::Relaxed);
            }
            let enabled = flags::boolean("trigger_fill_request_on_unimportant_view", true)?;
            this.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).on_unimportant = enabled;
            let enabled = flags::boolean("trigger_fill_request_on_filtered_important_views", true)?;
            this.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).filtered_important = enabled;
            let enabled = flags::boolean("should_enable_autofill_on_all_view_types", true)?;
            this.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).all_types = enabled;
            let value = flags::string("non_autofillable_ime_action_ids", "3,4")?;
            let set = flags::string_set(&value)?;
            let old = std::mem::replace(&mut this.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .non_autofillable_ime_actions, set);
            drop(old);
            let enabled = flags::boolean("multiline_filter_enabled", true)?;
            this.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).multiline_filter = enabled;
            let denied = flags::string("package_deny_list_for_unimportant_view", "")?;
            let allowed = flags::string("package_and_activity_allowlist_for_triggering_fill_request", "")?;
            let package = package()?;
            let marker = flags::package_marker(package.as_deref());
            let mut full = marker.clone(); full.push(59);
            let fully_denied = flags::index_of(&denied, &full, 0).is_some();
            this.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fully_denied = fully_denied;
            let fully_allowed = flags::index_of(&allowed, &full, 0).is_some();
            this.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).fully_allowed = fully_allowed;
            if !fully_denied {
                this.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).partially_denied = flags::index_of(&denied, &marker, 0).is_some();
            }
            if !fully_allowed {
                this.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).partially_allowed = flags::index_of(&allowed, &marker, 0).is_some();
            }
            if this.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).partially_denied {
                let set = flags::activity_set(&denied, package.as_deref())?;
                let old = std::mem::replace(&mut this.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).denied_activities, set);
                drop(old);
            }
            if this.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).partially_allowed {
                let set = flags::activity_set(&allowed, package.as_deref())?;
                let old = std::mem::replace(&mut this.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).allowed_activities, set);
                drop(old);
            }
            let enabled = flags::boolean("include_all_autofill_type_not_none_views_in_assist_structure", true)?;
            this.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).include_not_none = enabled;
            let enabled = flags::boolean("include_all_views_in_assist_structure", false)?;
            this.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).include_children = enabled;
        }
        Ok(this)
    }
    /// Borrows the exact cached manager issued by this reference; the reference
    /// retains its independent outward Context source throughout this loan.
    pub fn from_reference(reference: &AutofillManagerReference) -> &Self {
        reference.original_instance().downcast_ref::<Self>().expect("same allocating AutofillManager issuer")
    }
    /// Handles the fill-dialog gate before TextView requests soft input.
    pub fn show_dialog_on_editor_focus(&self) -> Result<bool, CallbackFailure> {
        let _monitor = self.monitor.lock();
        let has_feature = {
            let flags = self.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            flags.dialog_enabled || !flags.dialog_hints.is_empty()
        };
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !has_feature || self.service.is_none() || state.session == i32::MAX
            || state.has_credential_field {
            return Ok(false);
        }
        Err(unpaired("AutofillManager active session fill-dialog trigger IDs"))
    }
    /// # Safety
    /// The caller holds the same original View/Text/Context and full component
    /// through this invocation and an escaping error's final release RETURN.
    pub unsafe fn notify_value_changed(&self, view: &dyn ValueChangedView) -> Result<(), CallbackFailure> {
        if self.service.is_none() { return Ok(()); }
        let _original_monitor = self.monitor.lock();
        if self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).last_autofilled_data.is_none() {
            view.set_autofilled(false, false)?;
        } else { return Err(unpaired("AutofillManager existing ParcelableMap value/highlight comparison")); }
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let inactive = !state.enabled || state.state != 1;
        drop(state);
        if inactive {
            let started = self.start_autofill_if_needed(view)?;
            if !started && VERBOSE.load(Ordering::Relaxed) {
                let id = view.original_view().get_autofill_id()?;
                let mut message: Vec<u16> = "notifyValueChanged(".to_utf16_vec();
                message.extend(id.to_utf16());
                message.extend("): ignoring on state ".encode_utf16());
                let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).state;
                message.extend(state_name(state).encode_utf16());
                log(2, &message);
            }
            return Ok(());
        }
        Err(unpaired("AutofillManager active session updateSessionLocked"))
    }
    unsafe fn start_autofill_if_needed(&self, view: &dyn ValueChangedView) -> Result<bool, CallbackFailure> {
        let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let cold = state.state == 0 && state.session == i32::MAX;
        drop(state);
        if cold {
            if let Some(text) = view.original_edit_text()? {
                if text.text().len()? == 0 { return Ok(false); }
                // This positive path is not collapsed into a null manager,
                // disabled service or a successful absent client registration.
                return Err(unpaired("AutofillManager nonempty EditText focus/importance/session path"));
            }
        }
        Ok(false)
    }
}
impl AutofillManager {
    fn client_activity(&self) -> Result<Option<crate::native_intent::Utf16ComponentName>, CallbackFailure> {
        (self.client)()?.map(|client| client.component_name()).transpose()
    }
    fn activity_selected(&self, allowed: bool) -> Result<bool, CallbackFailure> {
        let (fully, partially) = {
            let flags = self.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if allowed { (flags.fully_allowed, flags.partially_allowed) }
            else { (flags.fully_denied, flags.partially_denied) }
        };
        if fully { return Ok(true); }
        if !partially { return Ok(false); }
        let Some(activity) = self.client_activity()? else { return Ok(false); };
        let name = activity.flatten_to_short_utf16();
        let flags = self.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(if allowed { flags.allowed_activities.contains(&name) }
            else { flags.denied_activities.contains(&name) })
    }
}
impl AutofillManagerOwner for AutofillManager {
    fn original_instance(&self) -> &(dyn std::any::Any + Send + Sync) { self }
    fn is_autofill_ui_showing(&self) -> Result<bool, CallbackFailure> {
        // Original isAutofillUiShowing uses Context.getAutofillClient directly,
        // without the service/feature gate or the session monitor.
        match (self.client)()? {
            Some(client) => client.is_fill_ui_showing(),
            None => Ok(false),
        }
    }
    fn request_hide_fill_ui(&self) -> Result<(), CallbackFailure> {
        let id = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .id_shown_fill_ui.clone();
        if id.is_some() {
            return Err(unpaired("AutofillManager shown-ID findView/anchor/callback path"));
        }
        if verbose() {
            log(2, &"requestHideFillUi(null): anchor = null".to_utf16_vec());
        }
        // Original null anchor + force=true still asks the same client to hide.
        // There is no service check, session lock, ID reset or listener callback.
        match (self.client)()? {
            Some(client) => { client.request_hide_fill_ui()?; }
            None if verbose() => return Err(unpaired("AutofillManager verbose absent-client Context diagnostic")),
            None => {}
        }
        Ok(())
    }
    fn trigger_on_unimportant(&self) -> bool {
        self.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).on_unimportant
    }
    fn trigger_on_filtered_important(&self) -> bool {
        self.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).filtered_important
    }
    fn is_autofillable(&self, view: &dyn AutofillView) -> Result<bool, CallbackFailure> {
        if view.autofill_type()? == 0 { return Ok(false); }
        if !view.important_for_autofill()? && self.activity_selected(false)? {
            log(3, &"view is not autofillable - activity denied for autofill".to_utf16_vec());
            return Ok(false);
        }
        if self.activity_selected(true)? {
            log(3, &"view is autofillable - activity allowed for autofill".to_utf16_vec());
            return Ok(true);
        }
        if view.is_edit_text() {
            let multiline = self.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).multiline_filter;
            if multiline && view.min_lines() > 1 {
                log(3, &"view not autofillable - has multiline input type".to_utf16_vec());
                return Ok(false);
            }
            let action = view.ime_options().to_string().to_utf16_vec();
            if self.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .non_autofillable_ime_actions.contains(&action) {
                log(3, &"view not autofillable - not passing ime action check".to_utf16_vec());
                return Ok(false);
            }
            return Ok(true);
        }
        if view.important_for_autofill()?
            || self.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).all_types { return Ok(true); }
        if view.is_platform_widget() { return Ok(true); }
        log(3, &"view is not autofillable - not important and filtered by view type check".to_utf16_vec());
        Ok(false)
    }
    fn augmented_autofill_enabled(&self) -> Result<bool, CallbackFailure> {
        let Some(options) = (self.current_options)()? else { return Ok(false); };
        options.is_augmented_autofill_enabled(|| self.client_activity())
    }
    fn notify_augmented(&self, view: &dyn AutofillView) -> Result<(), CallbackFailure> {
        let _id = view.autofill_id()?;
        // Original positive branch records this actual ID in the ArraySet
        // owner. Its nonempty element API remains an explicit unpaired branch.
        Err(unpaired("AutofillManager augmented entered-ID ArraySet branch"))
    }
    fn notify_entered(&self, _view: &dyn AutofillView) -> Result<(), CallbackFailure> {
        if self.service.is_none() { return Ok(()); }
        Err(unpaired("AutofillManager live service notifyViewEntered client/session branch"))
    }
    fn notify_fill_dialog(&self, view: &dyn AutofillView) -> Result<(), CallbackFailure> {
        if DEBUG.load(Ordering::Relaxed) {
            let mut message: Vec<u16> = "notifyViewEnteredForFillDialog:".to_utf16_vec();
            message.extend(view.autofill_id()?.to_utf16()); log(3, &message);
        }
        let suppress = self.flags.lock().unwrap_or_else(std::sync::PoisonError::into_inner).suppress_credential_dialog;
        if view.is_credential() && suppress {
            if DEBUG.load(Ordering::Relaxed) {
            let mut message: Vec<u16> = "Ignoring Fill Dialog request since important for credMan:".to_utf16_vec();
            message.extend(view.autofill_id()?.to_utf16()); log(3, &message);
        }
            self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).has_credential_field = true;
            return Ok(());
        }
        // Original argument evaluation precedes hasAutofillFeature, even when
        // the cached service is legally null. Keep the actual nullable values.
        let _id = view.autofill_id()?;
        let _hints = view.autofill_hints();
        if self.service.is_none() { return Ok(()); }
        Err(unpaired("AutofillManager live service fill-dialog client/session branch"))
    }
    fn notify_exited(&self, _view: &dyn AutofillView) -> Result<(), CallbackFailure> {
        if self.service.is_none() { return Ok(()); }
        Err(unpaired("AutofillManager live service notifyViewExited client/session branch"))
    }

    fn notify_visibility_changed(&self, view: &dyn AutofillView, visible: bool)
        -> Result<(), CallbackFailure> {
        let _monitor = self.monitor.lock();
        let (active, cold) = {
            let state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            (state.enabled && state.state == 1, state.state == 0 && state.session == i32::MAX)
        };
        if active {
            let _id = view.autofill_id()?;
            return Err(unpaired("AutofillManager active-session tracked view visibility change"));
        }
        // The original tryAddServiceClientIfNeeded returns false when the
        // Context's AutofillManager was constructed without the actual service.
        if visible && cold && view.eligible_for_automatic_start()? && self.service.is_some() {
            return Err(unpaired("AutofillManager live service automatic visibility session"));
        }
        Ok(())
    }
}

fn unpaired(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
fn log(priority: i32, message: &[u16]) {
    native_log_println::println(priority, &"AutofillManager".to_utf16_vec(), message);
}
fn state_name(state: i32) -> String {
    match state { 0 => "UNKNOWN".to_owned(), 1 => "ACTIVE".to_owned(), 2 => "FINISHED".to_owned(),
        3 => "SHOWING_SAVE_UI".to_owned(), 4 => "DISABLED_BY_SERVICE".to_owned(),
        5 => "UNKNOWN_COMPAT_MODE".to_owned(), 6 => "UNKNOWN_FAILED".to_owned(),
        _ => format!("INVALID:{state}") }
}
