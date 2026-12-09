// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Local API-34 raw `device_config` Binder and its platform shell command implementation.

use crate::content_provider::{
    DeviceConfigCaller, DeviceConfigProviderError, NativeDeviceConfigContentProvider,
};

use native_binder_process::BinderTransactionContext;
use native_settings_provider::{DeviceConfigResetMode, DeviceConfigSyncDisabledMode, SettingValue};
use std::ffi::{c_char, c_void, CStr};
use std::fs::File;
use std::io::{self, Write};
use std::mem::ManuallyDrop;
use std::os::fd::FromRawFd;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::slice;
use std::sync::Arc;

const ROOT_UID: u32 = 0;
const SHELL_UID: u32 = 2_000;
const ROOT_PACKAGE: &str = "root";
const SHELL_PACKAGE: &str = "com.android.shell";

#[repr(C)]
struct NativeLegacyDeviceConfigCallbacks {
    context: *const c_void,
    destroy_context: unsafe extern "C" fn(*const c_void),
    shell_command:
        unsafe extern "C" fn(*const c_void, i32, i32, i32, *const *const c_char, usize) -> i32,
}

extern "C" {
    fn native_settings_provider_legacy_device_config_create(
        callbacks: *const NativeLegacyDeviceConfigCallbacks,
    ) -> *mut c_void;
    fn native_settings_provider_legacy_device_config_destroy(service: *mut c_void);
    fn native_settings_provider_legacy_device_config_acquire_binder(
        service: *mut c_void,
    ) -> *mut c_void;
}

struct LegacyContext {
    provider: NativeDeviceConfigContentProvider,
}

/// Strong owner for the local raw Binder. Dropping this handle does not invalidate an already
/// published Binder; libbinder retains the shared callback context until the final strong ref.
pub(super) struct NativeLegacyDeviceConfigService {
    handle: *mut c_void,
}

unsafe impl Send for NativeLegacyDeviceConfigService {}
unsafe impl Sync for NativeLegacyDeviceConfigService {}

impl NativeLegacyDeviceConfigService {
    pub(super) fn new(provider: NativeDeviceConfigContentProvider) -> Result<Self, String> {
        let context = Arc::into_raw(Arc::new(LegacyContext { provider })).cast::<c_void>();
        let callbacks = NativeLegacyDeviceConfigCallbacks {
            context,
            destroy_context,
            shell_command,
        };
        let handle = unsafe { native_settings_provider_legacy_device_config_create(&callbacks) };
        if handle.is_null() {
            unsafe { drop(Arc::from_raw(context.cast::<LegacyContext>())) };
            Err("could not construct local legacy device_config Binder".to_owned())
        } else {
            Ok(Self { handle })
        }
    }

    /// Acquires the libbinder/NDK view of the same local raw Binder for extension attachment and
    /// publication. Every returned `SpIBinder` owns exactly one strong reference.
    pub(super) fn acquire_binder(&self) -> Result<binder::SpIBinder, String> {
        let binder =
            unsafe { native_settings_provider_legacy_device_config_acquire_binder(self.handle) };
        if binder.is_null() {
            return Err("legacy device_config Binder is unavailable".to_owned());
        }
        unsafe {
            binder::unstable_api::new_spibinder(binder.cast::<binder::unstable_api::AIBinder>())
        }
        .ok_or_else(|| "could not retain legacy device_config Binder".to_owned())
    }
}

impl Drop for NativeLegacyDeviceConfigService {
    fn drop(&mut self) {
        unsafe { native_settings_provider_legacy_device_config_destroy(self.handle) }
    }
}

unsafe extern "C" fn destroy_context(context: *const c_void) {
    if !context.is_null() {
        drop(Arc::from_raw(context.cast::<LegacyContext>()));
    }
}

unsafe extern "C" fn shell_command(
    context: *const c_void,
    _input_fd: i32,
    output_fd: i32,
    error_fd: i32,
    argv: *const *const c_char,
    argc: usize,
) -> i32 {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let context = context
            .cast::<LegacyContext>()
            .as_ref()
            .ok_or_else(|| "legacy DeviceConfig context is null".to_owned())?;
        context.provider.require_published_for_external_call()?;
        let args = parse_args(argv, argc)?;
        let transaction = BinderTransactionContext::capture();
        let package_name = match transaction.calling_uid() {
            ROOT_UID => ROOT_PACKAGE,
            SHELL_UID => SHELL_PACKAGE,
            _ => return Err("Shell commands are only callable by ADB".to_owned()),
        };
        let caller = DeviceConfigCaller {
            pid: transaction.calling_pid(),
            uid: transaction.calling_uid(),
            package_name,
        };
        let mut output = borrowed_file(output_fd);
        let mut error = borrowed_file(error_fd);
        execute_shell(&context.provider, &caller, &args, &mut output, &mut error).map_err(
            |failure| {
                let command = args.first().map_or("null", String::as_str);
                let _ = writeln!(
                    error,
                    "\nException occurred while executing '{command}':\n{failure}"
                );
                failure
            },
        )
    }));
    match result {
        Ok(Ok(status)) => status,
        Ok(Err(_)) | Err(_) => -1,
    }
}

fn parse_args(argv: *const *const c_char, argc: usize) -> Result<Vec<String>, String> {
    if argc == 0 {
        return Ok(Vec::new());
    }
    if argv.is_null() {
        return Err("legacy DeviceConfig argv is null".to_owned());
    }
    unsafe { slice::from_raw_parts(argv, argc) }
        .iter()
        .map(|argument| {
            if argument.is_null() {
                return Err("legacy DeviceConfig argument is null".to_owned());
            }
            unsafe { CStr::from_ptr(*argument) }
                .to_str()
                .map(str::to_owned)
                .map_err(|_| "legacy DeviceConfig argument is not UTF-8".to_owned())
        })
        .collect()
}

fn borrowed_file(fd: i32) -> ManuallyDrop<File> {
    // libbinder owns the transaction FDs; the callback may write/flush but must not close them.
    ManuallyDrop::new(unsafe { File::from_raw_fd(fd) })
}

fn execute_shell(
    provider: &NativeDeviceConfigContentProvider,
    caller: &DeviceConfigCaller<'_>,
    args: &[String],
    output: &mut File,
    error: &mut File,
) -> Result<i32, String> {
    let Some(command) = args.first() else {
        print_help(output).map_err(io_error)?;
        return Ok(-1);
    };
    if command == "help" || command == "-h" {
        print_help(output).map_err(io_error)?;
        return Ok(-1);
    }

    let result = match command.to_ascii_lowercase().as_str() {
        "get" if args.len() == 3 => {
            let value = provider
                .get(caller, &args[1], &args[2])
                .map_err(provider_error)?;
            writeln!(output, "{}", format_setting_value(value)).map_err(io_error)?;
            0
        }
        "put" if args.len() == 4 || args.len() == 5 => {
            let make_default = if args.len() == 5 {
                if !args[4].eq_ignore_ascii_case("default") {
                    writeln!(error, "Bad arguments").map_err(io_error)?;
                    return Ok(-1);
                }
                true
            } else {
                false
            };
            provider
                .put(caller, &args[1], &args[2], Some(&args[3]), make_default)
                .map_err(provider_error)?;
            0
        }
        "delete" if args.len() == 3 => {
            let (success, _) = provider
                .delete(caller, &args[1], &args[2])
                .map_err(provider_error)?;
            if success {
                writeln!(output, "Successfully deleted {} from {}", args[2], args[1])
                    .map_err(io_error)?;
            } else {
                writeln!(output, "Failed to delete {} from {}", args[2], args[1])
                    .map_err(io_error)?;
            }
            0
        }
        "list" if args.len() <= 2 => {
            if let Some(namespace) = args.get(1) {
                let properties = provider
                    .list_namespace(caller, namespace)
                    .map_err(provider_error)?;
                for (name, value) in properties.values() {
                    writeln!(output, "{name}={}", nullable(value.as_deref())).map_err(io_error)?;
                }
            } else {
                for (name, value) in provider.list_all(caller).map_err(provider_error)? {
                    writeln!(output, "{name}={}", nullable(value.as_deref())).map_err(io_error)?;
                }
            }
            0
        }
        "reset" if args.len() == 2 || args.len() == 3 => {
            let mode = match args[1].to_ascii_lowercase().as_str() {
                "untrusted_defaults" => DeviceConfigResetMode::UntrustedDefaults,
                "untrusted_clear" => DeviceConfigResetMode::UntrustedChanges,
                "trusted_defaults" => DeviceConfigResetMode::TrustedDefaults,
                _ => {
                    writeln!(error, "Invalid reset mode: {}", args[1]).map_err(io_error)?;
                    return Ok(-1);
                }
            };
            provider
                .reset(caller, mode, args.get(2).map(String::as_str))
                .map_err(provider_error)?;
            0
        }
        "set_sync_disabled_for_tests" if args.len() == 2 => {
            let mode = match args[1].to_ascii_lowercase().as_str() {
                "none" => DeviceConfigSyncDisabledMode::None,
                "persistent" => DeviceConfigSyncDisabledMode::Persistent,
                "until_reboot" => DeviceConfigSyncDisabledMode::UntilReboot,
                _ => {
                    writeln!(error, "Invalid sync disabled mode: {}", args[1]).map_err(io_error)?;
                    return Ok(-1);
                }
            };
            provider
                .set_sync_disabled_mode(caller, mode)
                .map_err(provider_error)?;
            0
        }
        "get_sync_disabled_for_tests" if args.len() == 1 => {
            let mode = provider
                .get_sync_disabled_mode(caller)
                .map_err(provider_error)?;
            writeln!(
                output,
                "{}",
                match mode {
                    DeviceConfigSyncDisabledMode::None => "none",
                    DeviceConfigSyncDisabledMode::Persistent => "persistent",
                    DeviceConfigSyncDisabledMode::UntilReboot => "until_reboot",
                }
            )
            .map_err(io_error)?;
            0
        }
        known
            if matches!(
                known,
                "get"
                    | "put"
                    | "delete"
                    | "list"
                    | "reset"
                    | "set_sync_disabled_for_tests"
                    | "get_sync_disabled_for_tests"
            ) =>
        {
            let too_many = matches!(known, "get" | "delete" | "list" | "reset")
                && args.len()
                    > match known {
                        "list" => 2,
                        "reset" => 3,
                        _ => 3,
                    };
            writeln!(
                error,
                "{}",
                if too_many {
                    "Too many arguments"
                } else {
                    "Bad arguments"
                }
            )
            .map_err(io_error)?;
            -1
        }
        _ => {
            writeln!(error, "Invalid command: {command}").map_err(io_error)?;
            -1
        }
    };
    output.flush().map_err(io_error)?;
    error.flush().map_err(io_error)?;
    Ok(result)
}

fn format_setting_value(value: SettingValue) -> String {
    match value {
        SettingValue::Absent | SettingValue::Present(None) => "null".to_owned(),
        SettingValue::Present(Some(value)) => value,
    }
}

fn nullable(value: Option<&str>) -> &str {
    value.unwrap_or("null")
}

fn provider_error(error: DeviceConfigProviderError) -> String {
    error.to_string()
}

fn io_error(error: io::Error) -> String {
    error.to_string()
}

fn print_help(output: &mut File) -> io::Result<()> {
    writeln!(output, "Device Config (device_config) commands:")?;
    writeln!(output, "  help")?;
    writeln!(output, "      Print this help text.")?;
    writeln!(output, "  get NAMESPACE KEY")?;
    writeln!(
        output,
        "      Retrieve the current value of KEY from the given NAMESPACE."
    )?;
    writeln!(output, "  put NAMESPACE KEY VALUE [default]")?;
    writeln!(
        output,
        "      Change the contents of KEY to VALUE for the given NAMESPACE."
    )?;
    writeln!(output, "      {{default}} to set as the default value.")?;
    writeln!(output, "  delete NAMESPACE KEY")?;
    writeln!(
        output,
        "      Delete the entry for KEY for the given NAMESPACE."
    )?;
    writeln!(output, "  list [NAMESPACE]")?;
    writeln!(
        output,
        "      Print all keys and values defined, optionally for the given NAMESPACE."
    )?;
    writeln!(output, "  reset RESET_MODE [NAMESPACE]")?;
    writeln!(
        output,
        "      Reset all flag values, optionally for a NAMESPACE, according to RESET_MODE."
    )?;
    writeln!(
        output,
        "      RESET_MODE is one of {{untrusted_defaults, untrusted_clear, trusted_defaults}}"
    )?;
    writeln!(
        output,
        "      NAMESPACE limits which flags are reset if provided, otherwise all flags are reset"
    )?;
    writeln!(output, "  set_sync_disabled_for_tests SYNC_DISABLED_MODE")?;
    writeln!(output, "      Modifies bulk property setting behavior for tests. When in one of the disabled modes this ensures that config isn't overwritten.")?;
    writeln!(output, "      SYNC_DISABLED_MODE is one of:")?;
    writeln!(
        output,
        "        none: Sync is not disabled. A reboot may be required to restart syncing."
    )?;
    writeln!(
        output,
        "        persistent: Sync is disabled, this state will survive a reboot."
    )?;
    writeln!(
        output,
        "        until_reboot: Sync is disabled until the next reboot."
    )?;
    writeln!(output, "  get_sync_disabled_for_tests")?;
    writeln!(
        output,
        "      Prints one of the SYNC_DISABLED_MODE values, see set_sync_disabled_for_tests"
    )
}
