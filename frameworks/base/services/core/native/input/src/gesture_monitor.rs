// Copyright (C) 2022 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original GestureMonitorSpyWindow and InputMonitorHost. State belongs to the
//! same InputManagerService; mature Dispatcher and SurfaceFlinger remain owners.
use super::service_constructor::InputManagerService;
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{Interface, SpIBinder, StatusCode};
use native_framework::{native_binder_death::{self, BinderDeathRecipient},
    native_framework_input_channel::InputChannel,
    native_handler_runtime::CallbackFailure,
    native_input_application_handle::InputApplicationHandle,
    native_input_monitor::{Host, InputMonitorHost},
    native_input_window_handle::InputWindowHandle,
    native_surface_control_client::{SurfaceControl, Transaction}};
use once_cell::sync::OnceCell;
use std::sync::{Arc, Mutex, Once, Weak};

/// Same registered anonymous DeathRecipient and its captured channel. A remote
/// registration roots this object through obituary return; a local Binder does
/// not acquire an invented registration root. No explicit unlink is added.
pub(super) struct MonitorDeath {
    service: Weak<InputManagerService>,
    channel: Arc<InputChannel>,
    recipient: OnceCell<BinderDeathRecipient>,
}
impl MonitorDeath {
    pub(super) fn new(service: &Arc<InputManagerService>, channel: Arc<InputChannel>) -> Arc<Self> {
        let value = Arc::new(Self { service: Arc::downgrade(service), channel,
            recipient: OnceCell::new() });
        let weak = Arc::downgrade(&value);
        let recipient = BinderDeathRecipient::new_fallible(move |_| {
            let value = weak.upgrade().ok_or_else(retired)?;
            let service = value.service.upgrade().ok_or_else(retired)?;
            // Original lambda gets the SAME channel's then-current token.
            service.remove_spy_window_gesture_monitor(value.channel.token().as_ref())
        });
        assert!(value.recipient.set(recipient).is_ok(), "original final recipient");
        value
    }
    pub(super) fn link(self: &Arc<Self>, token: &SpIBinder)
        -> Result<(), native_binder_death::DeathLinkError> {
        self.recipient.get().expect("original recipient").link_rooted(token, self)
    }
}

pub(super) struct GestureMonitorSpyWindow {
    _monitor_token: SpIBinder,
    client_channel: Arc<InputChannel>,
    input_surface: Arc<SurfaceControl>,
    // Original same application/window handles live with this monitor. The
    // short borrow protects their native projection; no callback runs under it.
    _application: Arc<InputApplicationHandle>,
    _window: Mutex<InputWindowHandle>,
}
impl GestureMonitorSpyWindow {
    pub(super) fn new(token: SpIBinder, name: &[u16], display: i32, pid: i32, uid: i32,
        surface: Arc<SurfaceControl>, channel: Arc<InputChannel>)
        -> Result<Arc<Self>, CallbackFailure> {
        // Original InputConstants default is signed int multiplication of the
        // same process-shared Build.HW_TIMEOUT_MULTIPLIER snapshot.
        let timeout = 5000i32.wrapping_mul(
            native_framework::native_build_time::hw_timeout_multiplier().map_err(CallbackFailure::new)?) as i64;
        let application = Arc::new(InputApplicationHandle::new(None, Some(name.to_vec()), timeout));
        let mut window = InputWindowHandle::new(Some(application.clone()), display);
        window.name = Some(name.to_vec());
        window.token = channel.token();
        window.layout_params_type = 2015; // TYPE_SECURE_SYSTEM_OVERLAY
        window.dispatching_timeout_millis = timeout;
        window.owner_pid = pid;
        window.owner_uid = uid;
        window.scale_factor = 1.0;
        window.replace_touchable_region_with_crop = true;
        window.touchable_region_surface_control = None;
        // InputConfig.aidl: NOT_FOCUSABLE | SPY | TRUSTED_OVERLAY.
        window.input_config = (1 << 2) | (1 << 14) | (1 << 8);
        let mut transaction = Transaction::new();
        transaction.set_input_window_info(&surface, &window)?;
        transaction.set_layer(&surface, i32::MAX)?;
        transaction.set_position(&surface, 0.0, 0.0)?;
        transaction.set_crop(&surface, None)?;
        transaction.show(&surface)?;
        transaction.apply();
        Ok(Arc::new(Self { _monitor_token: token, client_channel: channel,
            input_surface: surface, _application: application, _window: Mutex::new(window) }))
    }
    pub(super) fn remove(&self) -> Result<(), CallbackFailure> {
        let mut transaction = Transaction::new();
        transaction.hide(&self.input_surface)?;
        transaction.remove(&self.input_surface)?;
        transaction.apply();
        self.client_channel.dispose();
        Ok(())
    }
}
pub(super) struct MonitorRecord {
    pub(super) window: Arc<GestureMonitorSpyWindow>,
    pub(super) _death: Arc<MonitorDeath>,
}

struct MonitorHost {
    service: Arc<InputManagerService>,
    token: Option<SpIBinder>,
}
impl InputMonitorHost for MonitorHost {
    fn pilfer_pointers(&self) -> Result<(), CallbackFailure> {
        self.service.pilfer_monitor_pointers(self.token.as_ref());
        Ok(())
    }
    fn dispose(&self) -> Result<(), CallbackFailure> {
        self.service.remove_spy_window_gesture_monitor(self.token.as_ref())
    }
}
struct MonitorHostBinder { implementation: Arc<MonitorHost> }
impl Interface for MonitorHostBinder {}
pub(super) fn host(service: Arc<InputManagerService>, token: Option<SpIBinder>) -> Host {
    let implementation = Arc::new(MonitorHost { service, token });
    let binder = Binder::new(MonitorHostBinder { implementation: implementation.clone() }).as_binder();
    Host::from_local(binder, implementation)
}
fn endpoint(code: u32) -> Option<native_framework::native_framework_binder_dispatch_client::Endpoint> {
    let (method, trace) = match code {
        1 => ("pilferPointers", "AIDL::java::IInputMonitorHost::pilferPointers::server"),
        2 => ("dispose", "AIDL::java::IInputMonitorHost::dispose::server"),
        _ => return None,
    };
    Some(native_framework::native_framework_binder_dispatch_client::Endpoint {
        binder_class: "com.android.server.input.InputManagerService$InputMonitorHost",
        method_name: method, transaction_code: code as i32, trace_name: Some(trace),
    })
}
// Resident C++ ingress replaces JavaBBinder's onTransact -> Binder.execTransact
// call at the same original pre-interface-header transaction scope.
// ABI-INTEROP: JavaBBinder
extern "C" fn before_header(code: u32, _: *const std::ffi::c_void, _: *mut std::ffi::c_void,
    flags: u32, _: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |endpoint|
        native_framework::native_framework_binder_dispatch_client::preopen(endpoint, flags))
}
impl Remotable for MonitorHostBinder {
    fn on_dump(&self, _file: &std::fs::File, _args: &[&std::ffi::CStr])
        -> Result<(), StatusCode> {
        // InputMonitorHost has no dump override; Binder.dump(fd, writer, args)
        // is the original empty default body (Binder.java:1049), not IMS.dump.
        Ok(())
    }
    fn get_descriptor() -> &'static str { "android.view.IInputMonitorHost" }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("original InputMonitorHost class") }
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let entry = endpoint(code).ok_or(StatusCode::UNKNOWN_TRANSACTION)?;
        let mut dispatch = native_framework::native_framework_binder_dispatch_client::Transaction::enter(entry)?;
        // These original generated oneway methods have no arguments and do
        // not call enforceNoDataAvail or write a reply status.
        let result = match code {
            1 => self.implementation.pilfer_pointers(),
            2 => self.implementation.dispose(),
            _ => unreachable!("original endpoint checked"),
        };
        let result = match result {
            Ok(()) => Ok(()),
            Err(original) => dispatch.recover_service_failure(
                &native_binder_death::failure::callback_failure_to_status(original), reply),
        };
        dispatch.finish(data, reply);
        result
    }
}
fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::BrokenPipe,
        "NativeBoundary: original gesture-monitor death owner retired"))
}
