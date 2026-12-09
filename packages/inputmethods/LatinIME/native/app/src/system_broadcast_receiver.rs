// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: packages/inputmethods/LatinIME/java/src/com/android/inputmethod/latin/SystemBroadcastReceiver.java
// Copyright (C) 2014 The Android Open Source Project

//! Original SystemBroadcastReceiver's boot/icon and uncached current-IME consumer.
//! No Service, keyboard UI or RichIMM instance substitutes for the receiver Context.
use native_application_abi::Reference;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;
use native_initialize_sdk_client::{PackageManager, ReceiverContext};
use native_input_method_manager_client::InputMethodManager;

const TAG: &str = "SystemBroadcastReceiver";
const BOOT: &str = "android.intent.action.BOOT_COMPLETED";
const REPLACED: &str = "android.intent.action.MY_PACKAGE_REPLACED";
const LOCALE: &str = "android.intent.action.LOCALE_CHANGED";

pub(crate) fn on_receive(action: Option<&str>, context: &Context, outer: &Reference)
    -> Result<(), CallbackFailure> {
    if action == Some(REPLACED) {
        info(&format!("Package has been replaced: {}", context.package_name()))?;
        // A real package replacement also calls RichIMM.init(context), installs the
        // additional subtypes and removes downloads. That distinct unreached branch
        // must not be reported as boot completion or silently use a Service Context.
        return Err(super::latin_ime::invariant(
            "SystemBroadcastReceiver package-replacement subtype/download path is not paired"));
    } else if action == Some(BOOT) {
        info("Boot has been completed")?;
        toggle_app_icon(context, outer)?;
    } else if action == Some(LOCALE) {
        info("System locale changed")?;
        super::keyboard_layout_set::on_system_locale_changed();
    }
    // Includes USER_INITIALIZE and a null/other action, exactly as the original
    // constant.equals branches. Do not initialize RichIMM or cache either list.
    let imm = context.input_method_manager().map_err(native_context_sdk::Error::into_callback_failure)?;
    let imm = imm.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let list = imm.input_method_list()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let valid_for_user = !list.is_empty();
    let current = valid_for_user && is_this_ime_current(context, imm)?;
    if !current {
        extern "C" { fn getpid() -> i32; }
        // Original Process.myPid -> Os.getpid, not Binder callingPid or AMS pid.
        let pid = unsafe { getpid() };
        info(&format!("Killing my process: pid={pid}"))?;
        native_process_signal_client::kill_process(pid);
    }
    Ok(())
}

fn toggle_app_icon(context: &Context, outer: &Reference) -> Result<(), CallbackFailure> {
    let flags = context.application_flags().map_err(native_context_sdk::Error::into_callback_failure)?;
    let system = flags & 1 != 0;
    if native_log_output::is_loggable(TAG, 4) {
        info(&format!("toggleAppIcon() : FLAG_SYSTEM = {system}"))?;
    }
    let preferences = context.default_shared_preferences()
        .map_err(native_context_sdk::Error::into_callback_failure)?;
    // Preserve expression evaluation: getPackageManager, ComponentName(Context,...)
    // (and thus getPackageName), then Settings.readShowSetupWizardIcon, then invoke.
    // A nullable PM throws only at invocation, after the actual preference reads.
    let restricted = unsafe { ReceiverContext::from_borrowed(outer, context.as_abi()) };
    let manager = restricted.package_manager().map_err(|error| error.into_callback_failure())?;
    let package = context.package_name();
    let show = super::singletons::Settings::read_show_setup_wizard_icon(&preferences, context)?;
    PackageManager::set_component_enabled_setting(manager.as_ref(), &package,
        "com.android.inputmethod.latin.setup.SetupActivity", if show { 1 } else { 2 }, 1)
        .map_err(|error| error.into_callback_failure())
}

fn is_this_ime_current(context: &Context, imm: &InputMethodManager)
    -> Result<bool, CallbackFailure> {
    let package: Vec<u16> = context.package_name().encode_utf16().collect();
    // UncachedInputMethodManagerUtils.getInputMethodInfoOf queries the full list
    // again and returns its first package match; it does not reuse the emptiness list.
    let list = imm.input_method_list()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut matched = None;
    for info in &list {
        let info = info.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if package == info.package_name() { matched = Some(info); break; }
    }
    let resolver = context.content_resolver().map_err(native_context_sdk::Error::into_callback_failure)?;
    let current = native_settings_app_sdk::secure_string_for_user(&resolver.resolver_client(),
        "default_input_method", context.registration_user_id())?;
    // Settings is read even if getInputMethodInfoOf returned null. Only then
    // does the original imi!=null && imi.getId().equals(currentId) short-circuit.
    match matched {
        None => Ok(false),
        Some(info) => {
            let id = info.id().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            Ok(current.map(|value| value.encode_utf16().collect::<Vec<_>>()).as_ref() == Some(&id))
        }
    }
}

fn info(message: &str) -> Result<(), CallbackFailure> {
    native_log_output::info_nullable(native_log_output::MAIN,
        Some(&TAG.encode_utf16().collect::<Vec<_>>()),
        Some(&message.encode_utf16().collect::<Vec<_>>())).map(|_| ())
}
