// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Local API-34 raw `settings` Binder shell and dump boundary.

use crate::content_provider::{DeviceConfigPermissionAuthority, NativeSettingsContentProvider};
use native_binder_process::{BinderCallingIdentity, BinderTransactionContext};
use native_content_types::ContentAttribution;
use native_settings_provider::{SettingsResetMode, SettingsTable};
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
const USER_ALL: i32 = -1;
const USER_CURRENT: i32 = -2;
const USER_NULL: i32 = -10_000;
const DUMP_PERMISSION: &str = "android.permission.DUMP";

/// AMS's live current-user projection used only by the raw Settings shell command.
pub trait SettingsShellCurrentUserAuthority: Send + Sync + 'static {
    /// Returns ActivityManager's committed current foreground user.
    fn current_user_id(&self) -> Result<i32, String>;
}

/// UserManager's live user-existence projection used by the raw Settings shell command.
pub trait SettingsShellUserAuthority: Send + Sync + 'static {
    /// Mirrors `UserManager.getUserInfo(userId) != null`, including partial users.
    fn user_exists(&self, user_id: i32) -> Result<bool, String>;
}

/// Live non-Settings dependencies required only by the raw `settings` Binder.
pub struct NativeSettingsServiceDependencies {
    /// AMS current-user authority used by `--user current` and the omitted-user default.
    pub current_user: Arc<dyn SettingsShellCurrentUserAuthority>,
    /// UserManager live existence check performed before every shell operation.
    pub users: Arc<dyn SettingsShellUserAuthority>,
}

#[repr(C)]
struct NativeLegacySettingsCallbacks {
    context: *const c_void,
    destroy_context: unsafe extern "C" fn(*const c_void),
    shell_command:
        unsafe extern "C" fn(*const c_void, i32, i32, i32, *const *const c_char, usize) -> i32,
    dump: unsafe extern "C" fn(*const c_void, i32, *const *const c_char, usize) -> i32,
}

extern "C" {
    fn native_settings_provider_legacy_settings_create(
        callbacks: *const NativeLegacySettingsCallbacks,
    ) -> *mut c_void;
    fn native_settings_provider_legacy_settings_destroy(service: *mut c_void);
    fn native_settings_provider_legacy_settings_acquire_binder(service: *mut c_void)
        -> *mut c_void;
}

struct LegacyContext {
    provider: Arc<NativeSettingsContentProvider>,
    permissions: Arc<dyn DeviceConfigPermissionAuthority>,
    current_user: Arc<dyn SettingsShellCurrentUserAuthority>,
    users: Arc<dyn SettingsShellUserAuthority>,
}

/// Strong owner for the local raw `settings` Binder and its shared callback context.
pub(super) struct NativeLegacySettingsService {
    handle: *mut c_void,
}

unsafe impl Send for NativeLegacySettingsService {}
unsafe impl Sync for NativeLegacySettingsService {}

impl NativeLegacySettingsService {
    pub(super) fn new(
        provider: Arc<NativeSettingsContentProvider>,
        permissions: Arc<dyn DeviceConfigPermissionAuthority>,
        current_user: Arc<dyn SettingsShellCurrentUserAuthority>,
        users: Arc<dyn SettingsShellUserAuthority>,
    ) -> Result<Self, String> {
        // Like SettingsService's constructor, retain the provider without reading its registry.
        // ActivityThread's local transport preflight precedes onCreate; external callbacks below
        // remain gated on initialization and enforce the original caller permissions.
        let context = Arc::into_raw(Arc::new(LegacyContext {
            provider,
            permissions,
            current_user,
            users,
        }))
        .cast::<c_void>();
        let callbacks = NativeLegacySettingsCallbacks {
            context,
            destroy_context,
            shell_command,
            dump,
        };
        let handle = unsafe { native_settings_provider_legacy_settings_create(&callbacks) };
        if handle.is_null() {
            unsafe { drop(Arc::from_raw(context.cast::<LegacyContext>())) };
            Err("could not construct local raw settings Binder".to_owned())
        } else {
            Ok(Self { handle })
        }
    }

    pub(super) fn acquire_binder(&self) -> Result<binder::SpIBinder, String> {
        let binder =
            unsafe { native_settings_provider_legacy_settings_acquire_binder(self.handle) };
        if binder.is_null() {
            return Err("raw settings Binder is unavailable".to_owned());
        }
        unsafe {
            binder::unstable_api::new_spibinder(binder.cast::<binder::unstable_api::AIBinder>())
        }
        .ok_or_else(|| "could not retain raw settings Binder".to_owned())
    }
}

impl Drop for NativeLegacySettingsService {
    fn drop(&mut self) {
        unsafe { native_settings_provider_legacy_settings_destroy(self.handle) }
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
            .ok_or_else(|| "raw settings context is null".to_owned())?;
        context.provider.require_published_for_external_call()?;
        let arguments = parse_args(argv, argc)?;
        let transaction = BinderTransactionContext::capture();
        let package_name = calling_package(transaction.calling_uid())?;
        let attribution = ContentAttribution {
            calling_pid: transaction.calling_pid(),
            calling_uid: transaction.calling_uid(),
            calling_package: package_name.to_owned(),
            attribution_tag: None,
            #[cfg(target_os = "android")]
            attribution_source: None,
        };
        let mut output = borrowed_file(output_fd);
        let mut error = borrowed_file(error_fd);
        execute_shell(context, &attribution, &arguments, &mut output, &mut error).map_err(
            |failure| {
                let command = arguments.first().map_or("null", String::as_str);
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

unsafe extern "C" fn dump(
    context: *const c_void,
    output_fd: i32,
    argv: *const *const c_char,
    argc: usize,
) -> i32 {
    let result = catch_unwind(AssertUnwindSafe(|| {
        let context = context
            .cast::<LegacyContext>()
            .as_ref()
            .ok_or_else(|| "raw settings context is null".to_owned())?;
        context.provider.require_published_for_external_call()?;
        let arguments = parse_args(argv, argc)?;
        let transaction = BinderTransactionContext::capture();
        let mut output = borrowed_file(output_fd);
        let allowed = context
            .permissions
            .check_permission(
                DUMP_PERMISSION,
                transaction.calling_pid(),
                transaction.calling_uid(),
            )
            .map_err(|detail| format!("DUMP permission authority failed: {detail}"))?;
        if !allowed {
            writeln!(
                output,
                "Permission Denial: can't dump SettingsProvider from from pid={}, uid={} without permission {}",
                transaction.calling_pid(),
                transaction.calling_uid(),
                DUMP_PERMISSION
            )
            .map_err(io_error)?;
            return Ok(());
        }
        let mut proto = false;
        for argument in &arguments {
            if argument.is_empty() || !argument.starts_with('-') {
                break;
            }
            match argument.as_str() {
                "-h" => {
                    print_dump_help(&mut output).map_err(io_error)?;
                    return Ok(());
                }
                "--proto" => proto = true,
                unknown => {
                    writeln!(output, "Unknown argument: {unknown}; use -h for help")
                        .map_err(io_error)?;
                }
            }
        }
        output.flush().map_err(io_error)?;
        let _identity = BinderCallingIdentity::clear();
        context.provider.ensure_dump_ready()?;
        if proto {
            context.provider.dump_proto(output_fd)
        } else {
            context.provider.dump_text(output_fd)
        }
    }));
    match result {
        Ok(Ok(())) => 0,
        Ok(Err(_)) | Err(_) => -1,
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum CommandVerb {
    Get,
    Put,
    Delete,
    List,
    Reset,
}

struct ParsedCommand {
    verb: CommandVerb,
    user_id: i32,
    table: SettingsTable,
    key: Option<String>,
    value: Option<String>,
    tag: Option<String>,
    reset_mode: Option<SettingsResetMode>,
    make_default: bool,
}

fn execute_shell(
    context: &LegacyContext,
    attribution: &ContentAttribution,
    arguments: &[String],
    output: &mut File,
    error: &mut File,
) -> Result<i32, String> {
    if arguments.is_empty() || matches!(arguments.first().map(String::as_str), Some("help" | "-h"))
    {
        print_shell_help(output).map_err(io_error)?;
        return Ok(-1);
    }
    let Some(command) = parse_command(arguments, error)? else {
        return Ok(-1);
    };
    let user_id = if command.user_id == USER_NULL || command.user_id == USER_CURRENT {
        context.current_user.current_user_id()?
    } else {
        command.user_id
    };
    if user_id < 0 || !context.users.user_exists(user_id)? {
        writeln!(error, "Invalid user: {user_id}").map_err(io_error)?;
        return Ok(-1);
    }
    match command.verb {
        CommandVerb::Get => {
            let value = context
                .provider
                .shell_get(
                    attribution,
                    user_id,
                    command.table,
                    command.key.as_deref().expect("validated get key"),
                )
                .map_err(|error| error.to_string())?;
            writeln!(output, "{}", value.as_deref().unwrap_or("null")).map_err(io_error)?;
        }
        CommandVerb::Put => {
            let mut make_default = command.make_default;
            if command.table == SettingsTable::System && make_default {
                write!(
                    output,
                    "Ignored makeDefault - doesn't apply to system settings"
                )
                .map_err(io_error)?;
                make_default = false;
            }
            context
                .provider
                .shell_put(
                    attribution,
                    user_id,
                    command.table,
                    command.key.as_deref().expect("validated put key"),
                    command.value.as_deref().expect("validated put value"),
                    command.tag.as_deref(),
                    make_default,
                )
                .map_err(|error| error.to_string())?;
        }
        CommandVerb::Delete => {
            let rows = context
                .provider
                .shell_delete(
                    attribution,
                    user_id,
                    command.table,
                    command.key.as_deref().expect("validated delete key"),
                )
                .map_err(|error| error.to_string())?;
            writeln!(output, "Deleted {rows} rows").map_err(io_error)?;
        }
        CommandVerb::List => {
            for line in context
                .provider
                .shell_list(attribution, user_id, command.table)
                .map_err(|error| error.to_string())?
            {
                writeln!(output, "{line}").map_err(io_error)?;
            }
        }
        CommandVerb::Reset => {
            if command.table == SettingsTable::System {
                writeln!(error, "Invalid table; no reset performed").map_err(io_error)?;
            } else {
                context
                    .provider
                    .shell_reset(
                        attribution,
                        user_id,
                        command.table,
                        command.reset_mode.expect("validated reset mode"),
                        command.tag.as_deref(),
                    )
                    .map_err(|error| error.to_string())?;
            }
        }
    }
    output.flush().map_err(io_error)?;
    error.flush().map_err(io_error)?;
    Ok(0)
}

fn parse_command(arguments: &[String], error: &mut File) -> Result<Option<ParsedCommand>, String> {
    let mut user_id = USER_NULL;
    let mut verb = None;
    let mut table = None;
    let mut key = None;
    let mut value = None;
    let mut tag = None;
    let mut reset_mode = None;
    let mut make_default = false;
    let mut valid = false;
    let mut index = 0;
    while index < arguments.len() {
        let argument = &arguments[index];
        if argument == "--user" {
            if user_id != USER_NULL {
                writeln!(error, "Invalid user: --user specified more than once")
                    .map_err(io_error)?;
                break;
            }
            let Some(value) = arguments.get(index + 1) else {
                return Err("Argument expected after --user".to_owned());
            };
            user_id = parse_user(value)?;
            if user_id == USER_ALL {
                writeln!(error, "Invalid user: all").map_err(io_error)?;
                return Ok(None);
            }
            index += 2;
        } else if verb.is_none() {
            let Some(parsed) = parse_verb(argument) else {
                writeln!(error, "Invalid command: {argument}").map_err(io_error)?;
                return Ok(None);
            };
            verb = Some(parsed);
            index += 1;
        } else if table.is_none() {
            let Some(parsed) = parse_table(argument) else {
                writeln!(error, "Invalid namespace '{argument}'").map_err(io_error)?;
                return Ok(None);
            };
            table = Some(parsed);
            index += 1;
            if verb == Some(CommandVerb::List) {
                valid = true;
                break;
            }
        } else if verb == Some(CommandVerb::Reset) {
            if let Some(mode) = parse_reset_mode(argument) {
                reset_mode = Some(mode);
                index += 1;
                if index == arguments.len() {
                    valid = true;
                } else {
                    writeln!(error, "Too many arguments").map_err(io_error)?;
                    return Ok(None);
                }
            } else {
                reset_mode = Some(SettingsResetMode::PackageDefaults);
                index += 1;
                if index == arguments.len() {
                    valid = true;
                } else {
                    tag = Some(arguments[index].clone());
                    index += 1;
                    if index == arguments.len() {
                        valid = true;
                    } else {
                        writeln!(error, "Too many arguments").map_err(io_error)?;
                        return Ok(None);
                    }
                }
            }
            break;
        } else if matches!(verb, Some(CommandVerb::Get | CommandVerb::Delete)) {
            key = Some(argument.clone());
            index += 1;
            if index == arguments.len() {
                valid = true;
            } else {
                writeln!(error, "Too many arguments").map_err(io_error)?;
                return Ok(None);
            }
            break;
        } else if key.is_none() {
            key = Some(argument.clone());
            index += 1;
        } else if value.is_none() {
            value = Some(argument.clone());
            valid = true;
            index += 1;
        } else if tag.is_none() {
            tag = Some(argument.clone());
            index += 1;
            if argument.eq_ignore_ascii_case("default") {
                tag = None;
                make_default = true;
                if index != arguments.len() {
                    writeln!(error, "Too many arguments").map_err(io_error)?;
                    return Ok(None);
                }
                valid = true;
                break;
            }
            if index == arguments.len() {
                valid = true;
                break;
            }
        } else {
            if !argument.eq_ignore_ascii_case("default") {
                writeln!(error, "Argument expected to be 'default'").map_err(io_error)?;
                return Ok(None);
            }
            make_default = true;
            index += 1;
            if index == arguments.len() {
                valid = true;
            } else {
                writeln!(error, "Too many arguments").map_err(io_error)?;
                return Ok(None);
            }
            break;
        }
    }
    if !valid {
        writeln!(error, "Bad arguments").map_err(io_error)?;
        return Ok(None);
    }
    Ok(Some(ParsedCommand {
        verb: verb.expect("valid command has a verb"),
        user_id,
        table: table.expect("valid command has a table"),
        key,
        value,
        tag,
        reset_mode,
        make_default,
    }))
}

fn parse_verb(value: &str) -> Option<CommandVerb> {
    if value.eq_ignore_ascii_case("get") {
        Some(CommandVerb::Get)
    } else if value.eq_ignore_ascii_case("put") {
        Some(CommandVerb::Put)
    } else if value.eq_ignore_ascii_case("delete") {
        Some(CommandVerb::Delete)
    } else if value.eq_ignore_ascii_case("list") {
        Some(CommandVerb::List)
    } else if value.eq_ignore_ascii_case("reset") {
        Some(CommandVerb::Reset)
    } else {
        None
    }
}

fn parse_table(value: &str) -> Option<SettingsTable> {
    if value.eq_ignore_ascii_case("system") {
        Some(SettingsTable::System)
    } else if value.eq_ignore_ascii_case("secure") {
        Some(SettingsTable::Secure)
    } else if value.eq_ignore_ascii_case("global") {
        Some(SettingsTable::Global)
    } else {
        None
    }
}

fn parse_reset_mode(value: &str) -> Option<SettingsResetMode> {
    if value.eq_ignore_ascii_case("untrusted_defaults") {
        Some(SettingsResetMode::UntrustedDefaults)
    } else if value.eq_ignore_ascii_case("untrusted_clear") {
        Some(SettingsResetMode::UntrustedChanges)
    } else if value.eq_ignore_ascii_case("trusted_defaults") {
        Some(SettingsResetMode::TrustedDefaults)
    } else {
        None
    }
}

fn parse_user(value: &str) -> Result<i32, String> {
    match value {
        "all" => Ok(USER_ALL),
        "current" | "cur" => Ok(USER_CURRENT),
        _ => value
            .parse::<i32>()
            .map_err(|_| format!("Bad user number: {value}")),
    }
}

fn calling_package(uid: u32) -> Result<&'static str, String> {
    match uid {
        ROOT_UID => Ok(ROOT_PACKAGE),
        SHELL_UID => Ok(SHELL_PACKAGE),
        _ => Err("Shell commands are only callable by ADB".to_owned()),
    }
}

fn parse_args(argv: *const *const c_char, argc: usize) -> Result<Vec<String>, String> {
    if argc == 0 {
        return Ok(Vec::new());
    }
    if argv.is_null() {
        return Err("raw settings argv is null".to_owned());
    }
    unsafe { slice::from_raw_parts(argv, argc) }
        .iter()
        .map(|argument| {
            if argument.is_null() {
                return Err("raw settings argument is null".to_owned());
            }
            unsafe { CStr::from_ptr(*argument) }
                .to_str()
                .map(str::to_owned)
                .map_err(|_| "raw settings argument is not UTF-8".to_owned())
        })
        .collect()
}

fn borrowed_file(fd: i32) -> ManuallyDrop<File> {
    ManuallyDrop::new(unsafe { File::from_raw_fd(fd) })
}

fn io_error(error: io::Error) -> String {
    error.to_string()
}

fn print_dump_help(output: &mut File) -> io::Result<()> {
    writeln!(output, "Settings provider dump options:")?;
    writeln!(output, "  [-h] [--proto]")?;
    writeln!(output, "  -h: print this help.")?;
    writeln!(output, "  --proto: dump as protobuf.")
}

fn print_shell_help(output: &mut File) -> io::Result<()> {
    writeln!(output, "Settings provider (settings) commands:")?;
    writeln!(output, "  help")?;
    writeln!(output, "      Print this help text.")?;
    writeln!(output, "  get [--user <USER_ID> | current] NAMESPACE KEY")?;
    writeln!(output, "      Retrieve the current value of KEY.")?;
    writeln!(
        output,
        "  put [--user <USER_ID> | current] NAMESPACE KEY VALUE [TAG] [default]"
    )?;
    writeln!(output, "      Change the contents of KEY to VALUE.")?;
    writeln!(output, "      TAG to associate with the setting.")?;
    writeln!(output, "      {{default}} to set as the default, case-insensitive only for global/secure namespace")?;
    writeln!(
        output,
        "  delete [--user <USER_ID> | current] NAMESPACE KEY"
    )?;
    writeln!(output, "      Delete the entry for KEY.")?;
    writeln!(
        output,
        "  reset [--user <USER_ID> | current] NAMESPACE {{PACKAGE_NAME | RESET_MODE}}"
    )?;
    writeln!(
        output,
        "      Reset the global/secure table for a package with mode."
    )?;
    writeln!(output, "      RESET_MODE is one of {{untrusted_defaults, untrusted_clear, trusted_defaults}}, case-insensitive")?;
    writeln!(output, "  list [--user <USER_ID> | current] NAMESPACE")?;
    writeln!(output, "      Print all defined keys.")?;
    writeln!(
        output,
        "      NAMESPACE is one of {{system, secure, global}}, case-insensitive"
    )
}
