// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original SystemUIService and SystemUISecondaryUserService startup.

use crate::system_ui_application::SystemUIApplication;
use native_application_abi::{Reference, SourceBinding};
use native_binder_constructor_sdk::binder_internal::{self, ProxyLimitListener};
use native_context_sdk::Context;
use native_handler_runtime::{CallbackFailure, Handler};
use native_intent_sdk::Intent;
use std::{ffi::c_void, ptr};
use std::sync::{Arc, Weak};

pub const SYSTEM_UI_SERVICE: &str = "com.android.systemui.SystemUIService";
pub const SECONDARY_USER_SERVICE: &str = "com.android.systemui.SystemUISecondaryUserService";
pub const AUXILIARY_DUMP_SERVICE: &str = "com.android.systemui.dump.SystemUIAuxiliaryDumpService";

/// The original non-scoped constructor inputs. Provider invocation creates a
/// fresh Service and obtains the original scoped/lazy dependencies for it.
pub struct SystemUIServiceDependencies {
    pub main_handler: Handler,
    pub(crate) dump_handler: Arc<crate::dump_handler::DumpHandler>,
    pub(crate) broadcasts: Arc<crate::broadcast_dispatcher::BroadcastDispatcher>,
    pub(crate) log_buffer_freezer: Arc<crate::log_buffer_freezer::LogBufferFreezer>,
    pub(crate) basic_ui_validation: bool,
}

pub type SystemUIServiceProvider = Arc<dyn Fn() -> Result<SystemUIServiceDependencies, CallbackFailure>
    + Send + Sync>;

/// A loan to the one Application supplied to Service.attach by ActivityThread.
/// The resident Service has an inward edge; each lifecycle call has the host's
/// independent source pin and checks that it still addresses the same APP.
#[derive(Clone)]
pub(crate) struct ServiceApplication {
    pub application: Weak<SystemUIApplication>,
    pub allocation_identity: usize,
}

impl ServiceApplication {
    pub(crate) fn get(&self, call: &native_service_context_client::image::ServiceCall<'_>)
        -> Result<(Arc<SystemUIApplication>, SourceBinding), CallbackFailure> {
        let source = call.source.filter(|source| !source.reference().as_ptr().is_null())
            .ok_or_else(retired_application)?;
        let source_root = source.rooted().ok_or_else(retired_application)?;
        let outer = call.application.ok_or_else(retired_application)?;
        if source.allocation_identity() != self.allocation_identity
            || outer.as_ptr() != source_root.as_ptr() {
            return Err(retired_application());
        }
        let application = self.application.upgrade().ok_or_else(retired_application)?;
        Ok((application, source.clone()))
    }
}

fn retired_application() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
        "SystemUI Service lost its attached SystemUIApplication"))
}

pub(crate) struct SystemUIService {
    dependencies: SystemUIServiceDependencies,
}

impl SystemUIService {
    pub(crate) fn new(dependencies: SystemUIServiceDependencies) -> Self { Self { dependencies } }

    pub(crate) fn on_create(&self, application: &SystemUIApplication, context: &Context,
        source: &SourceBinding)
        -> Result<(), CallbackFailure> {
        use crate::application_resource_ids::CONFIG_SHOWNOTIFICATIONFORUNKNOWNBATTERYSTATE;

        // Service.onCreate is the inherited empty body. The Application is
        // already attached and published and retains its existing CoreStartables.
        application.start_services_if_needed()?;
        self.dependencies.log_buffer_freezer.attach(&self.dependencies.broadcasts)?;
        self.dependencies.dump_handler.init()?;
        let resources = context.context_resources()
            .map_err(|error| error.into_callback_failure())?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if resources.boolean(CONFIG_SHOWNOTIFICATIONFORUNKNOWNBATTERYSTATE)
            .map_err(|error| error.into_callback_failure())? {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "BatteryStateNotifier requires notification posting")));
        }
        if native_build_time::is_debuggable().map_err(CallbackFailure::new)?
            && native_system_properties_read_sdk::get_boolean("debug.crash_sysui", false)? {
            return Err(native_throwable_sdk::runtime_exception_message(None));
        }
        if native_build_time::is_debuggable().map_err(CallbackFailure::new)? {
            enable_proxy_warning(&self.dependencies.main_handler, source)?;
        }
        // The separate bugreport service is outside the SystemUI window and input
        // validation. Production still starts it through the original AMS policy.
        if self.dependencies.basic_ui_validation { return Ok(()); }
        let class: Vec<u16> = AUXILIARY_DUMP_SERVICE.encode_utf16().collect();
        let application_context = context.application_context()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let intent = Intent::new_context_class(Some(&class), || {
            Ok(Some(native_context_sdk::Context::from(&application_context).package_name().encode_utf16().collect()))
        })?;
        context.start_service_as_user(&intent, 0)?;
        Ok(())
    }
}

fn enable_proxy_warning(handler: &Handler, source: &SourceBinding) -> Result<(), CallbackFailure> {
    binder_internal::set_proxy_count_enabled(true)?;
    binder_internal::set_proxy_count_watermarks(1000, 900)?;
    let listener = ProxyLimitListener {
        object: unsafe { native_application_abi::SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(Arc::new(ProxyWarning)).cast(),
            retain_proxy_warning, release_proxy_warning,
        )) },
        on_limit_reached: log_proxy_warning,
    };
    unsafe { binder_internal::set_proxy_count_callback(Some((&listener, source)), handler) }
}

struct ProxyWarning;

// API: M:com.android.internal.os.BinderInternal#setBinderProxyCountCallback(com.android.internal.os.BinderInternal.BinderProxyLimitListener,android.os.Handler)
unsafe extern "C" fn retain_proxy_warning(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<ProxyWarning>()) };
}

// API: M:com.android.internal.os.BinderInternal#setBinderProxyCountCallback(com.android.internal.os.BinderInternal.BinderProxyLimitListener,android.os.Handler)
unsafe extern "C" fn release_proxy_warning(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<ProxyWarning>()) });
}

// API: M:com.android.internal.os.BinderInternal#setBinderProxyCountCallback(com.android.internal.os.BinderInternal.BinderProxyLimitListener,android.os.Handler)
unsafe extern "C" fn log_proxy_warning(_data: *const c_void, uid: i32) -> *mut c_void {
    let tag: Vec<u16> = "SystemUIService".encode_utf16().collect();
    let own_uid = unsafe { libc::getuid() };
    let message: Vec<u16> = format!("uid {uid} sent too many Binder proxies to uid {own_uid}")
        .encode_utf16().collect();
    native_log_output::warning_nullable(native_log_output::SYSTEM, Some(&tag), Some(&message))
        .err().map_or(ptr::null_mut(), CallbackFailure::into_owned_handle)
}
