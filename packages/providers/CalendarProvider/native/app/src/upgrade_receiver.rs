// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! CalendarUpgradeReceiver's original synchronous PRE_BOOT work and Throwable catch.
use crate::{database::CalendarDatabaseHelper, schema};
use native_application_abi::Reference;
use native_context_sdk::Context;
use native_handler_runtime::CallbackFailure;

pub(crate) const CLASS: &str = "com.android.providers.calendar.CalendarUpgradeReceiver";
const TAG: &str = "CalendarUpgradeReceiver";

pub(crate) fn on_receive(context: &Context, source: &Reference) -> Result<(), CallbackFailure> {
    let result = receive(context, source);
    match result {
        Ok(()) => Ok(()),
        Err(original) => {
            // A missing Native implementation/foreign source is not invented into a
            // Throwable and must not disable this installed receiver as 'recovery'.
            let readout = native_throwable_sdk::borrowed_readout(&original);
            if readout.map_or(true, |readout| readout.context.is_null()) {
                return Err(original);
            }
            let Some(cause) = native_throwable_sdk::retained_cause(&original) else {
                return Err(original);
            };
            // SAFETY: Framework takes the original independent Throwable retention;
            // the actual source remains held by this delivered component through return.
            unsafe { native_log_wtf::wtf_exception(native_log_wtf::MAIN, TAG,
                "Error during upgrade attempt. Disabling receiver.", cause) }
                .map_err(native_log_wtf::LogPrintFailure::into_callback_failure)?;
            // Same Context.getPackageManager/setComponentEnabledSetting API and its
            // original failure. There is no finally disable if WTF itself throws.
            let restricted = unsafe { native_initialize_sdk_client::ReceiverContext::from_borrowed(
                source, context.as_abi()) };
            let manager = restricted.package_manager().map_err(|error| error.into_callback_failure())?;
            let package = context.package_name();
            native_initialize_sdk_client::PackageManager::set_component_enabled_setting(
                manager.as_ref(), &package, CLASS, 2, 1).map_err(|error| error.into_callback_failure())
        }
    }
}

fn receive(context: &Context, source: &Reference) -> Result<(), CallbackFailure> {
    let started = native_system_time_client::current_time_millis();
    let preferences = context.get_shared_preferences_named(TAG)?;
    if preferences.get_int("db_version", 0)? != schema::DATABASE_VERSION {
        let editor = preferences.edit()?;
        // Intentionally commit BEFORE opening the helper/file. A false disk result
        // does not suppress the upgrade attempt, and no rollback is added on error.
        editor.put_int("db_version", schema::DATABASE_VERSION)?.commit()?;
        let helper = CalendarDatabaseHelper::get_instance(context, source)?;
        let path = context.database_path(&schema::DATABASE_NAME.encode_utf16().collect::<Vec<_>>())
            .map_err(|error| error.into_callback_failure())?;
        if path.exists().map_err(|error| match native_file_path_client::OperationError::from(error).into_uncaught() {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(original) => CallbackFailure::new(original),
        })? {
            native_log_output::info_nullable(native_log_output::MAIN,
                Some(&TAG.encode_utf16().collect::<Vec<_>>()),
                Some(&"Creating or opening calendar database".encode_utf16().collect::<Vec<_>>()))?;
            helper.writable().map_err(|error| error.into_callback_failure())?;
        }
        let elapsed = native_system_time_client::current_time_millis().wrapping_sub(started);
        let _ = native_event_log_client::write_event_int64(4000, elapsed);
    }
    Ok(())
}
