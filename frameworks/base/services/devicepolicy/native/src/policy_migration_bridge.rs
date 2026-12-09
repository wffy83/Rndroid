// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Typed owner reads and Slogf catch/write boundaries for the DPMS phase-550 migration.

#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_services_image)]
use native_framework::native_atomic_file;
use native_utf16::EncodeUtf16 as _;
use crate::native_device_policy_state::{DevicePolicyMigrationFailure, DevicePolicyMigrationReceiver, UserId};
use native_handler_runtime::CallbackFailure;
use std::io;
#[cfg(target_os = "android")]
use native_framework::native_log_output as slog;
#[cfg(not(target_os = "android"))]
use native_log_output as slog;

const TAG: &str = "DevicePolicyManagerService";

/// The existing Context's DeviceConfig and UserManager, sampled at each original call.
pub trait DevicePolicyMigrationSource: Send + Sync {
    fn permission_check_enabled(&self) -> Result<bool, DevicePolicyMigrationFailure>;
    fn policy_engine_for_finance_enabled(&self) -> Result<bool, DevicePolicyMigrationFailure>;
    fn user_ids(&self) -> Result<Vec<UserId>, DevicePolicyMigrationFailure>;
}

pub(super) struct MigrationReceiver<'a>(pub(super) &'a dyn DevicePolicyMigrationSource);
impl DevicePolicyMigrationReceiver for MigrationReceiver<'_> {
    fn permission_check_enabled(&mut self) -> Result<bool, DevicePolicyMigrationFailure> {
        self.0.permission_check_enabled()
    }
    fn policy_engine_for_finance_enabled(&mut self) -> Result<bool, DevicePolicyMigrationFailure> {
        self.0.policy_engine_for_finance_enabled()
    }
    fn user_ids(&mut self) -> Result<Vec<UserId>, DevicePolicyMigrationFailure> { self.0.user_ids() }
    fn started(&mut self) {
        slog::info(slog::SYSTEM, TAG,
            "Started device policies migration to the device policy engine.");
    }
    fn is_exception(&self, error: &DevicePolicyMigrationFailure) -> bool {
        let Some(error) = error.downcast_ref::<CallbackFailure>() else { return false; };
        let Some(readout) = native_throwable_sdk::borrowed_readout(error) else { return false; };
        if readout.context.is_null() || readout.operations.java_error
            || readout.operations.thread_death { return false; }
        // Each positive flag is a concrete Exception class fact. UnknownHostException and
        // DeadSystemException are checked exceptions, not unavailable/unknown readouts.
        if readout.operations.runtime_exception || readout.operations.unknown_host
            || readout.operations.dead_system { return true; }
        // Other excludes only the selected classes; it does not establish Exception.
        matches!(unsafe { readout.root() }
            .and_then(|root| unsafe { root.description.as_ref() })
            .and_then(native_throwable_text_abi::Description::catch_membership),
            Some(native_throwable_text_abi::CatchMembership::Security
                | native_throwable_text_abi::CatchMembership::IllegalArgument
                | native_throwable_text_abi::CatchMembership::MissingResource
                | native_throwable_text_abi::CatchMembership::NullPointer
                | native_throwable_text_abi::CatchMembership::NameNotFound))
    }
    fn failed(&mut self, error: DevicePolicyMigrationFailure) -> Result<(), DevicePolicyMigrationFailure> {
        let Some(original) = error.downcast_ref::<CallbackFailure>() else { return Err(error); };
        log_exception("Error occurred during device policy migration, will reattempt on the next system server restart.", original)
    }
    fn write_failed(&mut self, owner: &str, error: &io::Error) -> Result<(), DevicePolicyMigrationFailure> {
        let tag = if owner == "Owners" { "DevicePolicyManagerService" } else { "DevicePolicyEngine" };
        if let Some(readout) = native_atomic_file::exception_readout(error) {
            let buffer = if owner == "Owners" { slog::SYSTEM } else { slog::MAIN };
            log_readout(buffer, tag, "Exception when writing", readout)
        } else {
            // A native serializer/OS I/O error may have no original Throwable carrier.
            // Preserve its actual diagnostic instead of manufacturing an exception/stack.
            let buffer = if owner == "Owners" { slog::SYSTEM } else { slog::MAIN };
            slog::error(buffer, tag, &format!("Exception when writing: {error}"));
            Ok(())
        }
    }
    fn removal_failed(&mut self, path: &[u16]) {
        let mut message: Vec<u16> = "Failed to remove ".to_utf16_vec();
        message.extend_from_slice(path);
        // File.delete false is not a thrown IOException; Slog.e's return is ignored.
        slog::record_utf16(slog::SYSTEM, 6, &TAG.to_utf16_vec(), &message);
    }
    fn io_failure(&self, error: io::Error) -> DevicePolicyMigrationFailure {
        Box::new(match native_atomic_file::into_policy_uncaught(error) {
            Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
            Err(error) => CallbackFailure::new(error),
        })
    }
}

fn log_exception(message: &str, error: &CallbackFailure) -> Result<(), DevicePolicyMigrationFailure> {
    let Some(readout) = native_throwable_sdk::borrowed_readout(error) else {
        return Err(Box::new(error.clone()));
    };
    log_readout(slog::SYSTEM, TAG, message, readout)
}
fn log_readout(buffer: i32, tag: &str, message: &str, original: native_throwable_print_abi::BorrowedException)
    -> Result<(), DevicePolicyMigrationFailure> {
    let result = unsafe { slog::write_exception_utf16(buffer, 6,
        &tag.to_utf16_vec(), &message.to_utf16_vec(), original) };
    #[cfg(target_os = "android")]
    { result.map(|_| ()).map_err(|error| Box::new(slog::LogPrintFailure::into_callback_failure(error)) as DevicePolicyMigrationFailure) }
    #[cfg(not(target_os = "android"))]
    { result.map(|_| ()).map_err(|error| Box::new(CallbackFailure::new(native_log_wtf::LogPrintFailure::from(error))) as DevicePolicyMigrationFailure) }
}
