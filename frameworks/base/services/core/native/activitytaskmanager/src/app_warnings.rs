// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/wm/AppWarnings.java
// Copyright (C) 2018 The Android Open Source Project

//! `AppWarnings`' synchronous constructor recovery on the ATMS initialization path.
//! Dialog delivery and delayed writes remain distinct later operations.

use crate::native_activity_task_manager::{ActivityTaskManagerAuthority, ActivityTaskManagerError};
use native_framework::native_activity_thread_runtime::NativeApplicationContext;
use native_framework::native_atomic_file::open_atomic_read;
use native_framework::native_handler_runtime::{CallbackFailure, Handler};
use native_framework::native_handler_runtime_owner::{self as handler_owner, RustMessageDispatcher};
use native_framework::native_message_client::Message;
use native_framework::SystemConfigFileCommitEventLogger;
use native_framework::native_xml::{Event, ResolvedReader};
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

const CONFIG_FILE: &str = "packages-warnings.xml";
const TAG: &str = "AppWarnings";
const MSG_HIDE_UNSUPPORTED_DISPLAY_SIZE_DIALOG: i32 = 2;

// A live dialog is owned by AppWarnings on android.ui. There is no ActivityRecord/show
// producer in the current default-display boot prefix, but a later producer must install its
// actual dialog here before it can be dismissed by a density change.
trait UnsupportedDisplaySizeDialog: Send + Sync {
    fn dismiss(&self) -> Result<(), CallbackFailure>;
}

struct UiMessageDispatcher {
    // Only each escaping Message retains AppWarnings strongly. The inward UiHandler
    // binding must not turn AppWarnings -> Handler -> AppWarnings into a permanent ring.
    owner: Mutex<Weak<AppWarnings>>,
}

impl RustMessageDispatcher for UiMessageDispatcher {
    fn class_name(&self) -> &'static str { "com.android.server.wm.AppWarnings$UiHandler" }

    unsafe fn handle_message(&self, raw: *const std::ffi::c_void)
        -> Result<(), handler_owner::CallbackFailure> {
        let message = Message::from_borrowed(raw);
        let owner = self.owner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(|| handler_owner::CallbackFailure::new(io::Error::new(
                io::ErrorKind::Other, "queued AppWarnings.UiHandler lost its enclosing owner")))?;
        let result = match message.scalars().what {
            MSG_HIDE_UNSUPPORTED_DISPLAY_SIZE_DIALOG =>
                owner.hide_unsupported_display_size_dialog_ui_thread(),
            // The current density-change producer issues only MSG_HIDE. Existing positive
            // warning-dialog paths remain explicitly unpaired, rather than becoming no-ops.
            1 | 3 | 4 | 5 | 6 => Err(CallbackFailure::new(io::Error::new(
                io::ErrorKind::Unsupported, "AppWarnings positive dialog receiver is not paired"))),
            _ => Ok(()),
        };
        result.map_err(|failure| handler_owner::CallbackFailure::from_owned_runtime_handle(
            failure.into_owned_handle()))
    }
}

/// ATMS's original per-package warning flags and Handler identities.
#[allow(dead_code)] // The full ATMS.initialize composition is not yet published.
pub(in crate::native_activity_task_manager) struct AppWarnings {
    // The ATMS owner retains AppWarnings. A weak back-reference preserves the Java object's
    // identity without making the Native owner graph permanently cyclic.
    atm: Mutex<Weak<ActivityTaskManagerAuthority>>,
    ui_context: NativeApplicationContext,
    config_handler: Handler,
    ui_handler: Handler,
    ui_dispatcher: Arc<UiMessageDispatcher>,
    unsupported_display_size_dialog: Mutex<Option<Arc<dyn UnsupportedDisplaySizeDialog>>>,
    file: PathBuf,
    commit_logger: SystemConfigFileCommitEventLogger,
    package_flags: Mutex<HashMap<String, i32>>,
    always_show_compile_sdk: Mutex<HashSet<native_framework::native_intent::ComponentName>>,
}

impl AppWarnings {
    /// Constructs the two distinct async Handlers, AtomicFile commit state, then reads XML
    /// synchronously on the caller exactly at ATMS.initialize's AppWarnings slot.
    pub(in crate::native_activity_task_manager) fn construct(
        ui_context: NativeApplicationContext, task_handler: &Handler, ui_thread_handler: &Handler,
        system_dir: &Path) -> io::Result<Self> {
        let config_handler = task_handler.queue().create_handler(true, false);
        let ui_dispatcher = Arc::new(UiMessageDispatcher { owner: Mutex::new(Weak::new()) });
        // Original UiHandler(looper): one async Handler with no Handler.Callback, on the
        // same UiThread queue. The named subclass now receives the actual shared Message.
        let ui_handler = unsafe { Handler::from_owned_native_handle(
            handler_owner::new_rust_message_handler_on_owned_queue(
                ui_thread_handler.queue().into_owned_native_handle(), true,
                ui_dispatcher.clone())) };
        let file = system_dir.join(CONFIG_FILE);
        let commit_logger = SystemConfigFileCommitEventLogger::new("warnings-config".to_owned());
        let package_flags = read_package_flags(&file)?;
        Ok(Self { atm: Mutex::new(Weak::new()), ui_context, config_handler, ui_handler,
            ui_dispatcher, unsupported_display_size_dialog: Mutex::new(None), file,
            commit_logger, package_flags: Mutex::new(package_flags),
            always_show_compile_sdk: Mutex::new(HashSet::new()) })
    }

    pub(in crate::native_activity_task_manager) fn bind_atm(self: &Arc<Self>, atm: Weak<ActivityTaskManagerAuthority>) {
        *self.atm.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = atm;
        // ATMS binds its freshly constructed Arc before publishing the authority. No UI
        // message is sent during construction/XML recovery; density callbacks start later.
        *self.ui_dispatcher.owner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            = Arc::downgrade(self);
    }

    /// Original ActivityTaskManagerService.alwaysShowUnsupportedCompileSdkWarning.
    /// The set is this AppWarnings instance's real mutable member, not a fixed empty gate.
    #[allow(dead_code)] // The original test/platform writer is outside selected Home launch.
    pub(in crate::native_activity_task_manager) fn always_show_unsupported_compile_sdk_warning(&self,
        component: native_framework::native_intent::ComponentName) {
        self.always_show_compile_sdk.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).insert(component);
    }

    /// Original four onStartActivity checks, evaluated in order on the same info/config.
    #[cfg(target_os = "android")]
    pub(in crate::native_activity_task_manager) fn on_start_activity(&self,
        activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>) -> Result<(), CallbackFailure> {
        use native_framework::{native_build_version as build, native_system_properties};
        fn unpaired(dialog: &str) -> CallbackFailure {
            CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                format!("AppWarnings {dialog} positive UI receiver is not paired")))
        }
        let info = activity.activity_info();
        // AppWarnings125: don't read either platform VERSION field before both guards.
        if info.application_compile_sdk_version != 0 {
            if let Some(codename) = info.application_compile_sdk_codename.as_deref() {
                let component = native_framework::native_intent::ComponentName::new(
                    &info.package_name, &info.class_name);
                let marked = self.always_show_compile_sdk.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).contains(&component);
                if marked {
                    let platform_sdk = build::sdk_int()?;
                    let platform_codename = build::codename()?;
                    let compile_preview = codename != "REL";
                    let platform_preview = !platform_codename.iter().copied().eq("REL".encode_utf16());
                    if (compile_preview && info.application_compile_sdk_version < platform_sdk)
                        || (platform_preview && platform_sdk < info.application_compile_sdk_version)
                        || (compile_preview && platform_preview
                            && platform_sdk == info.application_compile_sdk_version
                            && !platform_codename.iter().copied().eq(codename.encode_utf16())) {
                        return Err(unpaired("unsupported compile SDK"));
                    }
                }
            }
        }
        self.show_unsupported_display_size_dialog_if_needed(info.application_requires_smallest_width_dp)?;
        if info.target_sdk_version < build::min_supported_target_sdk_int()? {
            return Err(unpaired("deprecated target SDK"));
        }
        if info.application_cpu_abi_override { return Ok(()); }
        if native_system_properties::get_boolean("debug.wm.disable_deprecated_abi_dialog", false)
            .map_err(CallbackFailure::new)? { return Ok(()); }
        let only_32 = info.application_primary_cpu_abi.as_deref().map_or(false, |abi|
            info.application_secondary_cpu_abi.is_none() && !abi.contains("64"));
        // Read the original mutable Build array, not Runtime's independent boot facts.
        let supported = native_framework::native_build_time_owner::fields()?.supported_abis.clone();
        let device_64 = {
            let values = supported.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            values.iter().any(|abi| abi.windows(2).any(|pair| pair == [54, 52]))
        };
        if device_64 && only_32 { return Err(unpaired("deprecated ABI")); }
        Ok(())
    }

    pub(in crate::native_activity_task_manager) fn on_resume_activity(&self, activity: &Arc<dyn crate::native_activity_task_manager::ActivityTaskStarterRecord>)
        -> Result<(), CallbackFailure> {
        self.show_unsupported_display_size_dialog_if_needed(activity.activity_info().application_requires_smallest_width_dp)
    }

    fn show_unsupported_display_size_dialog_if_needed(&self, required_width: i32)
        -> Result<(), CallbackFailure> {
        let atm = self.atm.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .upgrade().ok_or_else(|| CallbackFailure::new(io::Error::new(io::ErrorKind::Other,
                "AppWarnings.mAtm released")))?;
        let global = atm.global_configuration_for_record()?;
        let stable_density = native_framework::native_display_metrics::stable_density();
        if global.density_dpi != stable_density && required_width > global.smallest_screen_width_dp {
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "AppWarnings unsupported display size positive UI receiver is not paired")));
        }
        Ok(())
    }

    /// The synchronous half of `onDensityChanged`: remove the old UI message and enqueue a
    /// new one on this AppWarnings object's async android.ui Handler. The message retains
    /// the same AppWarnings identity until the UI callback finishes.
    pub(in crate::native_activity_task_manager) fn on_density_changed(self: &Arc<Self>) -> Result<(), ActivityTaskManagerError> {
        self.ui_handler.remove_messages(MSG_HIDE_UNSUPPORTED_DISPLAY_SIZE_DIALOG);
        // sendEmptyMessage obtains the original Message: callback/obj remain null and
        // arg1/arg2 remain its real obtain defaults. Only the sender writes what.
        let message = Message::obtain();
        message.set_what(MSG_HIDE_UNSUPPORTED_DISPLAY_SIZE_DIALOG);
        let result = unsafe {
            let target = handler_owner::handler_with_source_lease(
                self.ui_handler.clone().into_owned_native_handle(),
                native_framework::native_application_abi::SourceLease::Rust(self.clone()));
            native_framework::native_message::send_to_handler_delayed(message.as_raw(), target, 0)
        };
        // sendEmptyMessage's false result is ignored. A real failure keeps the same carrier
        // and this Message/owner through its final readout and release RETURN.
        result.map(|_| ()).map_err(|failure| ActivityTaskManagerError::ConfigurationOriginal(
            unsafe { CallbackFailure::from_owned_handle(failure) }))
    }

    fn hide_unsupported_display_size_dialog_ui_thread(&self)
        -> Result<(), CallbackFailure> {
        // Java reads the field without holding a monitor across Dialog.dismiss(), whose
        // window-removal callbacks may reenter AppWarnings on this same UI thread. Keep the
        // original dialog alive locally, then perform Java's post-dismiss null assignment.
        let current = self.unsupported_display_size_dialog.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        if let Some(current) = current {
            current.dismiss()?;
            *self.unsupported_display_size_dialog.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        }
        Ok(())
    }
}

fn read_package_flags(path: &Path) -> io::Result<HashMap<String, i32>> {
    let stream = match open_atomic_read(path) {
        Ok(stream) => stream,
        // The original fis is still null, so even an IOException is not logged here.
        Err(error) if native_framework::native_atomic_file::is_io_error(&error) => return Ok(HashMap::new()),
        Err(error) => return Err(error),
    };
    let mut flags = HashMap::new();
    let parsed = ResolvedReader::from_input_stream(stream)
        .and_then(|mut reader| parse_package_flags(&mut reader, &mut flags));
    if let Err(error) = parsed {
        // AppWarnings catches XmlPullParserException and IOException, but not the
        // WindowManager provider's broader NullPointer/IllegalState catch list.
        let caught = match native_framework::native_xml::is_sniff_io_error(&error) {
            Some(is_io) => is_io,
            None => error.kind() != io::ErrorKind::OutOfMemory
                && native_framework::native_atomic_file::is_io_error(&error),
        };
        if !caught { return Err(error); }
        native_framework::native_log_output::warning_record(native_framework::native_log_output::SYSTEM, TAG,
            &format!("Error reading package metadata: {error}"));
        // The Java catch does not clear mPackageFlags after a malformed suffix.
    }
    Ok(flags)
}

fn parse_package_flags(reader: &mut ResolvedReader,
    flags: &mut HashMap<String, i32>) -> io::Result<()> {
    let root = loop {
        match reader.next_event()? {
            Event::Start(element) => break element.name == "packages",
            Event::EndDocument => return Ok(()),
            Event::End { .. } | Event::Text(_) => {},
        }
    };
    if !root { return Ok(()); }
    loop {
        match reader.next_event()? {
            Event::Start(element) if element.depth == 2 && element.name == "package" => {
                if let Some(name) = element.string("name") {
                    flags.insert(name, element.integer("flags", 0));
                }
            }
            Event::EndDocument => return Ok(()),
            Event::Start(_) | Event::End { .. } | Event::Text(_) => {},
        }
    }
}
