// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/autofill/AutofillManager.java
// Copyright (C) 2017 The Android Open Source Project

//! Same cached AutofillManager and its independent original Context source.
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use std::{any::Any, sync::{Arc, Mutex}};
/// Same nullable original String[] object, not a copied hint list.
pub type AutofillHints = Arc<Mutex<Vec<Option<Vec<u16>>>>>;

/// Original AutofillManager.AutofillClient, implemented by the same Activity's
/// AutofillClientController. Context stores its inward facet; active operations
/// retain the outward Context/Activity rather than closing a resident cycle.
pub trait AutofillClient: Send + Sync {
    /// Original Activity.getComponentName on this same client.
    fn component_name(&self) -> Result<crate::native_intent::Utf16ComponentName, CallbackFailure>;
    /// Retains this client's original Activity through callback/foreign RETURN.
    fn activity_reference(&self) -> Result<Reference, CallbackFailure>;
    /// Original controller's current popup query, on its UI owner.
    fn is_fill_ui_showing(&self) -> Result<bool, CallbackFailure>;
    /// Original controller's hide operation and actual handled result.
    fn request_hide_fill_ui(&self) -> Result<bool, CallbackFailure>;
}

/// Synchronous getters on the original View; no value is cached or registered.
/// The caller keeps the complete actual receiver/Context through call/CF RETURN.
pub trait AutofillView {
    /// Reads the original View autofill type.
    fn autofill_type(&self) -> Result<i32, CallbackFailure>;
    /// Evaluates the original View importance policy.
    fn important_for_autofill(&self) -> Result<bool, CallbackFailure>;
    /// Reports the actual EditText ancestry.
    fn is_edit_text(&self) -> bool;
    /// Reads the original TextView minimum line count.
    fn min_lines(&self) -> i32;
    /// Reads the complete original IME option flags.
    fn ime_options(&self) -> i32;
    /// Reports the original platform widget classification.
    fn is_platform_widget(&self) -> bool;
    /// Obtains the original View identifier at this read point.
    fn autofill_id(&self) -> Result<Arc<crate::native_autofill_id::AutofillId>, CallbackFailure>;
    /// Reads the original credential view classification.
    fn is_credential(&self) -> bool;
    /// Borrows the original nullable shared hint list.
    fn autofill_hints(&self) -> Option<AutofillHints>;
    /// Reads the original unfocused, laid-out, visible EditText gate for automatic filling.
    fn eligible_for_automatic_start(&self) -> Result<bool, CallbackFailure>;
}
/// The actual allocating AFM; ownership and all flags/session state stay there.
pub trait AutofillManagerOwner: Any + Send + Sync {
    /// Borrows the original allocating manager instance.
    fn original_instance(&self) -> &(dyn Any + Send + Sync);
    /// Queries the same Context client, independently of service availability.
    fn is_autofill_ui_showing(&self) -> Result<bool, CallbackFailure>;
    /// Hides the original current fill UI, including the null-ID forced path.
    fn request_hide_fill_ui(&self) -> Result<(), CallbackFailure>;
    /// Reads the manager policy for unimportant Views.
    fn trigger_on_unimportant(&self) -> bool;
    /// Reads the manager policy for filtered important Views.
    fn trigger_on_filtered_important(&self) -> bool;
    /// Delegates the original View eligibility checks.
    fn is_autofillable(&self, view: &dyn AutofillView) -> Result<bool, CallbackFailure>;
    /// Reads the manager augmented-enabled condition.
    fn augmented_autofill_enabled(&self) -> Result<bool, CallbackFailure>;
    /// Delegates the augmented notification with original failure propagation.
    fn notify_augmented(&self, view: &dyn AutofillView) -> Result<(), CallbackFailure>;
    /// Delegates the entered notification with original failure propagation.
    fn notify_entered(&self, view: &dyn AutofillView) -> Result<(), CallbackFailure>;
    /// Delegates the fill-dialog notification with original failure propagation.
    fn notify_fill_dialog(&self, view: &dyn AutofillView) -> Result<(), CallbackFailure>;
    /// Delegates the exited notification with original failure propagation.
    fn notify_exited(&self, view: &dyn AutofillView) -> Result<(), CallbackFailure>;
    /// Original real-View visibility notification, under the manager's session monitor.
    fn notify_visibility_changed(&self, view: &dyn AutofillView, visible: bool) -> Result<(), CallbackFailure>;
}
#[derive(Clone)]
/// Same manager allocation with its independent outward Context lifetime.
pub struct AutofillManagerReference {
    instance: Arc<dyn AutofillManagerOwner>,
    _context: SharedReference,
}
impl AutofillManagerReference {
    /// # Safety
    /// instance is this Context's allocating AFM. Context supports every getter,
    /// callback and final foreign release RETURN, independently from its cache.
    pub unsafe fn from_original(instance: Arc<dyn AutofillManagerOwner>, context: Reference) -> Self {
        Self { instance, _context: SharedReference::from_owned(context) }
    }
    /// Borrows the original allocating manager instance.
    pub fn original_instance(&self) -> &(dyn Any + Send + Sync) { self.instance.original_instance() }
    /// Original same-client UI query; keep the Context through a failed callback.
    pub fn is_autofill_ui_showing(&self) -> Result<bool, CallbackFailure> {
        self.instance.is_autofill_ui_showing()
    }
    /// Original forced hide, with the same Context through callback/CF RETURN.
    pub fn request_hide_fill_ui(&self) -> Result<(), CallbackFailure> {
        self.instance.request_hide_fill_ui()
    }

    /// Reads the manager policy for unimportant Views.
    pub fn trigger_on_unimportant(&self) -> bool { self.instance.trigger_on_unimportant() }
    /// Reads the manager policy for filtered important Views.
    pub fn trigger_on_filtered_important(&self) -> bool { self.instance.trigger_on_filtered_important() }
    /// Delegates the original View eligibility checks.
    pub fn is_autofillable(&self, view: &dyn AutofillView) -> Result<bool, CallbackFailure> { self.instance.is_autofillable(view) }
    /// Reads the manager augmented-enabled condition.
    pub fn augmented_autofill_enabled(&self) -> Result<bool, CallbackFailure> { self.instance.augmented_autofill_enabled() }
    /// Delegates the augmented notification with original failure propagation.
    pub fn notify_augmented(&self, view: &dyn AutofillView) -> Result<(), CallbackFailure> { self.instance.notify_augmented(view) }
    /// Delegates the entered notification with original failure propagation.
    pub fn notify_entered(&self, view: &dyn AutofillView) -> Result<(), CallbackFailure> { self.instance.notify_entered(view) }
    /// Delegates the fill-dialog notification with original failure propagation.
    pub fn notify_fill_dialog(&self, view: &dyn AutofillView) -> Result<(), CallbackFailure> { self.instance.notify_fill_dialog(view) }
    /// Delegates the exited notification with original failure propagation.
    pub fn notify_exited(&self, view: &dyn AutofillView) -> Result<(), CallbackFailure> { self.instance.notify_exited(view) }
    /// Original real-View visibility notification on this same Context manager.
    pub fn notify_visibility_changed(&self, view: &dyn AutofillView, visible: bool) -> Result<(), CallbackFailure> {
        self.instance.notify_visibility_changed(view, visible)
    }
}
