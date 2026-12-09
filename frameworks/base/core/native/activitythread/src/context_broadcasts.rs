// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! ContextImpl's reached scalar broadcast paths with a null result receiver.
//! Actual sending remains in this Context's ActivityThread/AMS connection, not a new dispatcher.
#[cfg(native_framework_libcore)]
use crate::native_process_uid;
#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{lock_unpoisoned, NativeApplicationContext};
use native_context_abi::{BroadcastText, ContextOrderedBroadcastArgs, ContextOrderedBroadcastSender};
use native_handler_runtime::CallbackFailure;
use crate::native_intent::Intent;

#[derive(Debug)]
struct ContextBroadcastFailure(String);
impl std::fmt::Display for ContextBroadcastFailure {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        output.write_str(&self.0)
    }
}
impl std::error::Error for ContextBroadcastFailure {}
/// Retains an existing Native construction/endpoint diagnostic. This helper does
/// not classify an Android Throwable or consume an owned callback failure.
pub fn context_failure(error: String) -> CallbackFailure {
    CallbackFailure::new(ContextBroadcastFailure(error))
}

/// Original mMainThread receiver operations, supplied by ActivityThread over its weak
/// inward edge. Platform owners call Rust directly; the SDK alone crosses the API C ABI.
pub trait ContextReceiverRegistrar: Send + Sync {
    /// Original null-receiver registration. AMS returns the sticky Intent
    /// without installing a LoadedApk receiver dispatcher.
    fn query_sticky(&self, context: &NativeApplicationContext,
        input: native_context_sdk_abi::ReceiverRegistrationSpec)
        -> Result<Option<native_application_abi::Reference>, CallbackFailure>;
    /// Start through this Context's existing ActivityThread connection to AMS.
    /// The canonical Intent is synchronously borrowed through the IPC return.
    unsafe fn start_service_as_user(&self, context: &NativeApplicationContext,
        intent: &native_application_abi::Reference, user_id: i32)
        -> Result<Option<crate::native_intent::ComponentName>, CallbackFailure>;
    /// Same mMainThread/LoadedApk service dispatcher. This existing weak
    /// projection transports no service authority and has no independent map.
    /// # Safety
    /// Use this same ActivityThread/LoadedApk chain and original Context with any
    /// supplied same-cohort Intent/connection borrowed through return. Accepted
    /// callbacks independently retain their enclosing source/code through delivery,
    /// rejection and final foreign release RETURN on their original owners.
    unsafe fn bind_service(&self, context: &NativeApplicationContext,
        intent: Option<&native_application_abi::Reference>,
        connection: Option<&native_context_sdk::ServiceConnection>, flags: i32,
        user: Option<i32>)
        -> Result<bool, CallbackFailure>;
    /// Original same-owner forget of the connection before AMS unbind.
    /// # Safety
    /// Keep this Context and any supplied original connection/source live through
    /// the synchronous call, including failure; preserve the existing dispatcher
    /// and accepted-callback source/code until their final release RETURN.
    unsafe fn unbind_service(&self, context: &NativeApplicationContext,
        connection: Option<&native_context_sdk::ServiceConnection>) -> Result<(), CallbackFailure>;
    /// Original AccountManager receiver, allocated by the same Runtime/LoadedApk owner.
    /// The resident receiver has only an inward enclosing-manager binding; registration
    /// and accepted Args retain the actual Context/cache independently.
    fn accounts_changed_receiver(&self,
        manager: std::sync::Weak<crate::native_account_client::AccountManager>)
        -> std::sync::Arc<dyn crate::native_account_client::AccountsChangedReceiver>;
    /// Same resident mMainThread receiver dispatcher allocation, rooted for a synchronous
    /// platform call. Only its allocating ActivityThread owner may downcast this lease.
    fn dispatcher_owner(&self) -> Result<std::sync::Arc<dyn std::any::Any + Send + Sync>, CallbackFailure>;
    /// Original ContextImpl.mMainThread.scheduleContextCleanup on its same H.
    /// # Safety
    /// Use this actual Context/outer component's original owner and retain its full
    /// allocation/code while obtaining the queued outward roots. No field guard may
    /// span image retain or error/final release.
    unsafe fn schedule_context_cleanup(&self, context: &NativeApplicationContext,
        who: &[u16], what: &str) -> Result<(), CallbackFailure>;
    /// Original ActivityThread.onSystemUiContextCleanup, after LoadedApk cleanup.
    fn on_system_ui_context_cleanup(&self, context: &NativeApplicationContext)
        -> Result<(), CallbackFailure>;
    /// Original LoadedApk.removeContextRegistrations, before System UI cleanup.
    /// Invoked only on the actual H119 with that Context/outer component rooted.
    fn remove_context_registrations(&self, context: &NativeApplicationContext,
        who: &[u16], what: &str) -> Result<(), CallbackFailure>;
    /// # Safety
    /// Callback transfers its owned original object. The selected Context is live until return.
    unsafe fn create(&self, context: &NativeApplicationContext, class_name: &str,
        callback: native_application_abi::ReceiverCallback)
        -> Result<native_application_abi::RegisteredReceiver, CallbackFailure>;
    /// # Safety
    /// Receiver is a live constructor-issued SDK Reference, borrowed synchronously.
    unsafe fn register(&self, context: &NativeApplicationContext,
        receiver: &native_application_abi::Reference,
        input: native_context_sdk_abi::ReceiverRegistrationSpec,
        handler: Option<&native_handler_runtime::Handler>, user_id: i32, return_sticky: bool)
        -> Result<Option<native_context_sdk_abi::Intent>, CallbackFailure>;
    /// # Safety
    /// Same constructor-issued receiver and Context remain live until return.
    unsafe fn unregister(&self, context: &NativeApplicationContext,
        receiver: &native_application_abi::Reference) -> Result<(), CallbackFailure>;
}
impl NativeApplicationContext {
    /// ContextImpl.scheduleFinalCleanup retains its original Context and strings in H119.
    /// The original sendMessage Boolean is ignored, not an acknowledgement of cleanup.
    /// # Safety
    /// Run on this Context/outer component's original owner, keeping that whole component
    /// and its image through the source-retain, enqueue, rejection and failure return.
    pub unsafe fn schedule_final_cleanup(&self, who: &[u16], what: &str)
        -> Result<(), CallbackFailure> {
        self.receiver_registrar()?.schedule_context_cleanup(self, who, what)
    }

    /// Borrows the original ActivityThread projection without a Runtime type/import edge.
    /// No lookup, initialization or second dispatcher is performed by this Context getter.
    pub fn activity_thread_receiver_owner(&self)
        -> Result<std::sync::Arc<dyn std::any::Any + Send + Sync>, CallbackFailure> {
        self.receiver_registrar()?.dispatcher_owner()
    }
    pub(super) fn receiver_registrar(&self) -> Result<std::sync::Arc<dyn ContextReceiverRegistrar>, CallbackFailure> {
        let registrar = lock_unpoisoned(&self.inner.registered_receiver_registrar).clone();
        registrar.ok_or_else(|| context_failure(
            "Context ActivityThread receiver registrar is missing".into()))
    }
    /// Original registerReceiver, with this Context's actual identity and scheduler.
    /// # Safety
    /// Receiver is the SDK constructor's original borrowed object; no Rust layout is read here.
    pub unsafe fn register_receiver_sdk(&self, receiver: &native_application_abi::Reference,
        input: native_context_sdk_abi::ReceiverRegistrationSpec,
        handler: Option<&native_handler_runtime::Handler>)
        -> Result<Option<native_context_sdk_abi::Intent>, CallbackFailure> {
        self.receiver_registrar()?.register(self, receiver, input, handler, self.registration_user_id(), true)
    }
    /// Original registerReceiverForAllUsers delegates with UserHandle.ALL, retaining this
    /// Context/getOuterContext and the same LoadedApk dispatcher map.
    /// # Safety
    /// Receiver is the same live SDK constructor-issued object borrowed until return.
    pub unsafe fn register_receiver_for_all_users_sdk(&self,
        receiver: &native_application_abi::Reference,
        input: native_context_sdk_abi::ReceiverRegistrationSpec,
        handler: Option<&native_handler_runtime::Handler>)
        -> Result<Option<native_context_sdk_abi::Intent>, CallbackFailure> {
        self.receiver_registrar()?.register(self, receiver, input, handler, -1, true)
    }
    /// Original unregisterReceiver: the same owner forgets locally before AMS IPC.
    /// # Safety
    /// Same live SDK receiver object is borrowed for this synchronous operation.
    pub unsafe fn unregister_receiver_sdk(&self, receiver: &native_application_abi::Reference)
        -> Result<(), CallbackFailure> {
        self.receiver_registrar()?.unregister(self, receiver)
    }
    /// Completes LoadedApk's reference to its actual ActivityThread receiver dispatcher.
    /// The resident registrar retains only a weak ActivityThread edge, not a second owner.
    pub fn attach_registered_receiver_registrar(
        &self, registrar: std::sync::Arc<dyn ContextReceiverRegistrar>) {
        let mut slot = lock_unpoisoned(&self.inner.registered_receiver_registrar);
        assert!(slot.is_none(), "Context ActivityThread receiver registrar already attached");
        *slot = Some(registrar);
    }

    /// Creates the receiver's retained lease through the attached ActivityThread registrar.
    ///
    /// # Safety
    /// The synchronous output callback remains valid until return. Callback.object transfers
    /// one owned Reference retained for the receiver's original delivery lifetime.
    pub unsafe fn new_action_receiver(&self, receiver_class_name: &str,
        callback: native_application_abi::ReceiverCallback,
        receive: native_application_abi::RegisteredReceiverResult,
        output: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
        let result = self.receiver_registrar().and_then(|registrar|
            registrar.create(self, receiver_class_name, callback));
        match result {
            Ok(lease) => { receive(output, &lease); std::ptr::null_mut() }
            Err(failure) => failure.into_owned_handle(),
        }
    }

    /// Completes the original mMainThread reference during ActivityThread construction.
    /// The reference retains the actual producer; a discarded Context cannot destroy AMS.
    pub fn attach_ordered_broadcast_sender(&self, sender: ContextOrderedBroadcastSender) {
        let mut slot = lock_unpoisoned(&self.inner.ordered_broadcast_sender);
        assert!(slot.is_none(), "Context ActivityThread broadcast reference already attached");
        *slot = Some(sender);
    }

    /// Original ordered broadcast overload with null resultReceiver/scheduler/options and
    /// null initialData/initialExtras. Caller retains its own Binder identity/finally boundary.
    ///
    /// Currently admits locally constructed action-only Intents and the DATA_ACTIVITY_CHANGE
    /// scalar extras. Unpaired URI/object-extras paths are explicit errors, never erased extras.
    pub fn send_ordered_broadcast_as_user_no_result(&self, intent: Intent, user_id: i32,
        receiver_permission: Option<&str>, initial_code: i32) -> Result<(), CallbackFailure> {
        self.send_scalar_broadcast_as_user(intent, user_id, receiver_permission, initial_code, true, None)
    }

    /// Original sendBroadcast(Intent), not an AsUser/options overload. The process
    /// warning precedes resolver/type evaluation; sending inherits Binder identity.
    #[cfg(target_os = "android")]
    pub fn send_broadcast(&self, intent: Intent) -> Result<(), CallbackFailure> {
        self.warn_if_calling_from_system_process()?;
        self.send_scalar_broadcast_as_user(intent, self.registration_user_id(), None,
            -1, false, None)
    }

    #[cfg(target_os = "android")]
    #[inline(never)]
    pub fn warn_if_calling_from_system_process(&self) -> Result<(), CallbackFailure> {
        // Process.myUid, not the instantaneous Binder caller or this Context's user.
        if native_process_uid::my_uid() == 1000 {
            let mut message: Vec<u16> =
                "Calling a method in the system process without a qualified user: "
                    .to_utf16_vec();
            message.extend(crate::native_debug_callers::get_callers(5)?);
            native_log_println::println_buffer(crate::native_log_output::SYSTEM, 5,
                &"ContextImpl".to_utf16_vec(), &message);
        }
        Ok(())
    }

    /// Original unordered sendBroadcastAsUser overload with null options and OP_NONE.
    /// Identity is inherited unchanged; the caller owns any clear/restore boundary.
    pub fn send_broadcast_as_user(&self, intent: Intent, user_id: i32,
        receiver_permission: Option<&str>) -> Result<(), CallbackFailure> {
        self.send_scalar_broadcast_as_user(intent, user_id, receiver_permission, -1, false, None)
    }

    /// Actual sendBroadcastAsUser with the reached BroadcastOptions Bundle fields.
    pub fn send_broadcast_as_user_delivery_options(&self, intent: Intent, user_id: i32,
        receiver_permission: Option<&str>, delivery_group_policy: i32, defer_until_active: bool)
        -> Result<(), CallbackFailure> {
        self.send_scalar_broadcast_as_user(intent, user_id, receiver_permission, -1, false,
            Some((delivery_group_policy, defer_until_active, false)))
    }

    /// Reached sendBroadcastAsUser options from the actual Widget constructor.
    /// The fresh makeBasic Bundle's independent false BAL flag is retained;
    /// unsupported positive/general options are not silently discarded.
    pub fn send_broadcast_as_user_options(&self, intent: Intent, user_id: i32,
        permission: Option<&str>, options: Option<crate::native_broadcast_options::Snapshot>)
        -> Result<(), CallbackFailure> {
        let options = options.map(|options| {
            if options.delivery_group_extras_merger.is_some()
                || options.delivery_group_matching_namespace.is_some()
                || options.delivery_group_matching_key.is_some()
                || options.minimum_target_sdk != 0 || options.maximum_target_sdk != 10000
                || options.temporary_allowlist_duration_millis != 0
                || options.temporary_allowlist_type != -1
                || options.temporary_allowlist_reason_code != 0
                || options.temporary_allowlist_reason.is_some() || options.alarm_broadcast
                || options.background_activity_launch_allowed.is_some()
                || options.background_activity_launch_allowed_by_permission
                || options.id_for_response_event != 0 || options.background_activity_starts_allowed {
                return Err(context_failure("Context general/positive BroadcastOptions path is not paired".into()));
            }
            Ok((options.delivery_group_policy, options.deferral_policy == 2, options.interactive))
        }).transpose()?;
        self.send_scalar_broadcast_as_user(intent, user_id, permission, -1, false, options)
    }

    fn send_scalar_broadcast_as_user(&self, intent: Intent, user_id: i32,
        receiver_permission: Option<&str>, initial_code: i32, ordered: bool,
        delivery_options: Option<(i32, bool, bool)>)
        -> Result<(), CallbackFailure> {
        // ContextImpl evaluates getContentResolver even when resolveTypeIfNeeded is null.
        self.content_resolver().map_err(context_failure)?;
        if intent.data_uri.is_some() || intent.mime_type.is_some() || intent.data.has_uri
            || (ordered && (intent.package_name.is_some() || intent.component.is_some()
                || intent.extra_app_widget_ids.is_some() || intent.extra_app_widget_id.is_some()))
            || intent.identifier.is_some() || !intent.categories.is_empty()
            || intent.client_label.is_some() || intent.client_intent.is_some()
            || intent.alarm_count.is_some() || intent.reboot_nowait.is_some()
            || intent.time_zone.is_some() || intent.extra_uid.is_some()
            || intent.extra_user_handle.is_some() || intent.extra_user.is_some()
            || intent.extra_replacing.is_some()
            || intent.extra_removed_for_all_users.is_some() || intent.extra_dock_state.is_some()
            || intent.extra_hdmi_plugged_state.is_some() || intent.extra_subscription_index.is_some()
            || intent.extra_phone_state.is_some() || intent.extra_distraction_restrictions.is_some()
            || intent.extra_setting_name.is_some() || intent.extra_setting_new_value.is_some()
            || intent.extra_setting_restored_from_sdk_int.is_some()
            || intent.extra_resource_type.is_some()
            || intent.extra_slot_index.is_some() || intent.extra_packages.is_some()
            || intent.extra_changed_package_list.is_some()
            || intent.extra_changed_component_name_list.is_some() || intent.extra_changed_uid_list.is_some()
            || intent.extra_changed_component_name.is_some() || intent.extra_dont_kill_app.is_some()
            || intent.extra_reason.is_some()
            || intent.extra_start_reason.is_some() || intent.extra_from_home_key.is_some()
            || intent.extra_text.is_some()
            || intent.extra_time.is_some() || intent.extra_condition_id.is_some()
            || intent.extra_condition_id_uri_type != 0 || intent.extra_key.is_some()
            || intent.extra_user_id.is_some()
            || (ordered && (intent.extra_automatic_zen_rule_id.is_some()
                || intent.extra_automatic_zen_rule_status.is_some())) {
            return Err(context_failure("Context broadcast Intent form is not implemented".into()));
        }
        // prepareToLeaveProcess sees only owned primitive extras: no FDs, selector, ClipData,
        // nested Intent or URI/unsafe-origin branch. This consumed value retains no FD allowance
        // that could subsequently be widened; transport cannot introduce an FD-bearing extra.
        let sender = { lock_unpoisoned(&self.inner.ordered_broadcast_sender).clone() };
        let sender = sender.ok_or_else(||
            context_failure("Context ActivityThread broadcast reference is missing".into()))?;
        let package = self.package_name();
        let arguments = ContextOrderedBroadcastArgs {
            calling_package: BroadcastText::borrowed(Some(&package)),
            attribution_tag: BroadcastText::borrowed(self.attribution_tag()),
            action: BroadcastText::borrowed(intent.action.as_deref()),
            package_name: BroadcastText::borrowed(intent.package_name.as_deref()),
            receiver_permission: BroadcastText::borrowed(receiver_permission),
            ordered,
            user_id, flags: intent.flags, initial_code,
            has_device_type: intent.extra_device_type.is_some(),
            device_type: intent.extra_device_type.unwrap_or(0),
            has_is_active: intent.extra_is_active.is_some(),
            is_active: intent.extra_is_active.unwrap_or(false),
            has_realtime_ns: intent.extra_realtime_ns.is_some(),
            realtime_ns: intent.extra_realtime_ns.unwrap_or(0),
            automatic_zen_rule_id: BroadcastText::borrowed(intent.extra_automatic_zen_rule_id.as_deref()),
            has_automatic_zen_rule_status: intent.extra_automatic_zen_rule_status.is_some(),
            automatic_zen_rule_status: intent.extra_automatic_zen_rule_status.unwrap_or(0),
            has_delivery_options: delivery_options.is_some(),
            delivery_group_policy: delivery_options.map_or(0, |value| value.0),
            defer_until_active: delivery_options.map_or(false, |value| value.1),
            input_method_id: BroadcastText::borrowed(intent.extra_input_method_id.as_deref()),
            has_from_foreground_app: intent.extra_from_foreground_app.is_some(),
            from_foreground_app: intent.extra_from_foreground_app.unwrap_or(false),
            component_package: BroadcastText::borrowed(intent.component.as_ref().map(|value| value.package_name())),
            component_class: BroadcastText::borrowed(intent.component.as_ref().map(|value| value.class_name())),
            has_app_widget_id: intent.extra_app_widget_id.is_some(),
            app_widget_id: intent.extra_app_widget_id.unwrap_or(0),
            has_app_widget_ids: intent.extra_app_widget_ids.is_some(),
            app_widget_ids_is_null: intent.extra_app_widget_ids == Some(None),
            app_widget_ids: intent.extra_app_widget_ids.as_ref().and_then(|value| value.as_ref())
                .map_or(std::ptr::null(), |value| value.as_ptr()),
            app_widget_ids_length: intent.extra_app_widget_ids.as_ref().and_then(|value| value.as_ref())
                .map_or(0, |value| value.len()),
            interactive: delivery_options.map_or(false, |value| value.2),
            maximum_target_sdk: if delivery_options.is_some() { 10000 } else { i32::MAX },
        };
        let failure = unsafe { (sender.send)(sender.owner.as_ptr(), &arguments) };
        if failure.is_null() { Ok(()) }
        else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
}
