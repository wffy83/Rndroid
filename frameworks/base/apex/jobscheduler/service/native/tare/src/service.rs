// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! InternalResourceService constructor/publication and reached OFF-mode phase-500 path.
//! Enabled accounting, dump/shell and listener consumers remain unfinished, never successful no-ops.
#[cfg(native_services_image)]
use native_framework::native_system_clock_client;
#[cfg(native_services_image)]
use native_framework::native_core_oj::native_decimal_parse;

#[cfg(target_os = "android")]
use native_framework::native_package_manager_internal_client;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_tare_service::{analyst::Analyst, economic_policy::CompleteEconomicPolicy,
    handler_thread::{TareHandlerThread, NullLooper}, scribe::Scribe, Result};
use crate::native_tare_service::config_observer::PhaseSources;
use binder::{Interface, SpIBinder, Status, StatusCode};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use native_framework::native_context_impl::{NativeApplicationContext, NativeContextPackageManager};
use native_handler_runtime::{Handler, TypedEventDispatcher, TypedHandler, MessageOptions,
    CallbackFailure};
use native_framework::native_local_services::LocalService;
use native_monitor_client::Monitor;
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use super::{ActionBill, AffordabilityChangeListener};
use native_package_manager_internal_client::PackageManagerInternal;
use std::{ffi::c_void, io, sync::{Arc, Mutex, Weak, atomic::{AtomicI32, AtomicBool, Ordering}}};
use native_device_config_read::{DeviceConfigInterface, NativeDeviceConfigProperties};
debug_flag!(debug_enabled, b"TARE\0", false);

#[derive(Default)]
struct Fields {
    handler: Option<Handler>,
    battery: Option<LocalService>,
    package_manager: Option<Arc<NativeContextPackageManager>>,
    package_manager_internal: Option<PackageManagerInternal>,
    economy_stub: Option<SpIBinder>,
    analyst: Option<Arc<Analyst>>,
    scribe: Option<Arc<Scribe>>,
    policy: Option<CompleteEconomicPolicy>,
    agent: Option<Arc<crate::native_tare_service::agent::Agent>>,
    config_observer: Option<Arc<crate::native_tare_service::config_observer::ConfigObserver>>,
    app_ops_service: Option<SpIBinder>,
    device_idle_controller: Option<SpIBinder>,
    default_target_background_battery_life_hours: i32,
    target_background_battery_life_hours: i32,
    current_battery_level: i32,
}
pub struct InternalResourceService {
    self_ref: Weak<Self>,
    pub(crate) context: NativeApplicationContext,
    pub(crate) lock: Arc<Monitor>,
    fields: Mutex<Fields>,
    enabled_mode: AtomicI32,
    boot_phase: AtomicI32,
    has_battery: AtomicBool,
    exempt_list_loaded: AtomicBool,
    // mStateChangeListeners has its own original monitor, separate from IRS.mLock.
    state_listener_monitor: Monitor,
    state_listeners: Mutex<std::collections::BTreeMap<i32, Vec<TareStateChangeListener>>>,
    state_listener_handler: Mutex<Option<TypedHandler<StateListenerEvent>>>,
    package_uid_monitor: Monitor,
    package_uids: Mutex<std::collections::BTreeMap<(i32, String), i32>>,
}
struct StateListenerEvent { policy: i32, listener: TareStateChangeListener }
struct StateListenerDispatcher(Weak<InternalResourceService>);
impl TypedEventDispatcher<StateListenerEvent> for StateListenerDispatcher {
    fn dispatch(&self, _: StateListenerEvent) { unreachable!("IRS listener dispatch is fallible") }
    fn try_dispatch(&self, event: StateListenerEvent) -> std::result::Result<(), CallbackFailure> {
        // The published IRS retains the same owner for process lifetime. A queued reference
        // also keeps its listener alive independently of the registration list.
        let owner = self.0.upgrade().expect("published IRS is retained");
        event.listener.on_changed(owner.policy_enabled_mode(event.policy))
    }
}
impl InternalResourceService {
    /// Runs the original constructor. LocalService publication is its final operation;
    /// Binder publication is deliberately left to onStart, not confused with phase readiness.
    pub fn construct(context: NativeApplicationContext, phase_sources: PhaseSources)
        -> Result<Arc<Self>> {
        let _ = debug_enabled();
        let service = Arc::new_cyclic(|weak| Self { self_ref: weak.clone(), context,
            lock: Arc::new(Monitor::new()),
            fields: Mutex::new(Fields::default()), enabled_mode: AtomicI32::new(0),
            boot_phase: AtomicI32::new(0), has_battery: AtomicBool::new(true),
            exempt_list_loaded: AtomicBool::new(false), state_listener_monitor: Monitor::new(),
            state_listeners: Mutex::new(std::collections::BTreeMap::new()),
            state_listener_handler: Mutex::new(None), package_uid_monitor: Monitor::new(),
            package_uids: Mutex::new(std::collections::BTreeMap::new()) });
        let queue = TareHandlerThread::get()?.looper().ok_or_else(||
            io::Error::new(io::ErrorKind::Other, NullLooper("new IrsHandler(getLooper())")))?;
        service.fields.lock().expect("IRS fields").handler = Some(queue.create_handler(false, false));
        let handler = service.fields.lock().expect("IRS fields").handler.clone().expect("IrsHandler assigned");
        *service.state_listener_handler.lock().expect("IRS listener Handler") =
            Some(handler.typed(Arc::new(StateListenerDispatcher(Arc::downgrade(&service)))));
        let battery = LocalService::get("android.os.BatteryManagerInternal");
        service.fields.lock().expect("IRS fields").battery = battery;
        let packages = service.context.package_manager()?.map(Arc::new);
        service.fields.lock().expect("IRS fields").package_manager = packages.clone();
        let packages_internal = PackageManagerInternal::get();
        service.fields.lock().expect("IRS fields").package_manager_internal = packages_internal;
        let stub = Binder::new(EconomyManagerStub(Arc::downgrade(&service))).as_binder();
        service.fields.lock().expect("IRS fields").economy_stub = Some(stub);
        let analyst = Arc::new(Analyst::new()?);
        service.fields.lock().expect("IRS fields").analyst = Some(analyst.clone());
        let scribe = Arc::new(Scribe::new(analyst.clone())?);
        service.fields.lock().expect("IRS fields").scribe = Some(scribe.clone());
        let policy = CompleteEconomicPolicy::new(&service)?;
        service.fields.lock().expect("IRS fields").policy = Some(policy);
        let agent = crate::native_tare_service::agent::Agent::new(&service, scribe, analyst)?;
        service.fields.lock().expect("IRS fields").agent = Some(Arc::new(agent));
        let handler = service.fields.lock().expect("IRS fields").handler.clone().expect("IrsHandler assigned");
        let observer = crate::native_tare_service::config_observer::ConfigObserver::new(handler,
            &service.context, phase_sources)?;
        service.fields.lock().expect("IRS fields").config_observer = Some(observer);
        // Original nullable PackageManager is dereferenced HERE, not at the earlier assignment.
        let packages = packages.ok_or_else(|| io::Error::new(io::ErrorKind::Other,
            "NullPointerException: PackageManager.hasSystemFeature(FEATURE_WATCH)"))?;
        let hours = if packages.has_system_feature(Some("android.hardware.type.watch"), 0)? { 100 } else { 40 };
        {
            let mut fields = service.fields.lock().expect("IRS fields");
            fields.default_target_background_battery_life_hours = hours;
            fields.target_background_battery_life_hours = hours;
        }
        if native_framework::native_local_services::add_typed_service(NAME, service.clone()) != 0 {
            return Err(native_framework::native_local_services::DuplicateService.into());
        }
        Ok(service)
    }
    pub(crate) fn enabled_mode(&self) -> i32 { self.enabled_mode.load(Ordering::SeqCst) }
    pub(crate) fn is_system(&self, user: i32, package: &str) -> std::result::Result<bool, CallbackFailure> {
        if package == "android" { return Ok(true); }
        let _cache_monitor = self.package_uid_monitor.enter();
        let key = (user, package.to_owned());
        let cached = self.package_uids.lock().expect("IRS package UID cache").get(&key).copied();
        let uid = match cached {
            Some(uid) => uid,
            None => {
                let packages = self.fields.lock().expect("IRS fields").package_manager_internal.clone();
                let packages = packages.ok_or_else(|| CallbackFailure::new(
                    Status::new_exception_str(binder::ExceptionCode::NULL_POINTER,
                        Some("PackageManagerInternal.getPackageUid"))))?;
                let uid = packages.package_uid(&package.to_utf16_vec(), 0, user)
                    .map_err(CallbackFailure::new)?;
                self.package_uids.lock().expect("IRS package UID cache").insert(key, uid);
                uid
            }
        };
        Ok(uid >= 0 && uid % 100_000 < 10_000)
    }
    pub(crate) fn validate_affordability_bill(&self, bill: &ActionBill)
        -> std::result::Result<(), CallbackFailure> {
        for index in 0..bill.len() {
            let id = bill.action(index).expect("immutable bill index").action_id;
            let action = self.fields.lock().expect("IRS fields").policy.as_mut()
                .expect("policy constructed").action(id);
            if action.is_none() {
                if id & (3 << 28) == 0 {
                    return Err(CallbackFailure::new(Status::new_exception_str(
                        binder::ExceptionCode::ILLEGAL_ARGUMENT,
                        Some(&format!("Invalid action id: {id}")))));
                }
                extern "C" { fn __android_log_buf_write(buffer: i32, priority: i32, tag: *const std::ffi::c_char,
                    text: *const std::ffi::c_char) -> i32; }
                let message = std::ffi::CString::new(format!("Tracking disabled policy's action? {id}"))
                    .expect("numeric warning");
                // Slog.w uses LOG_ID_SYSTEM, not Log's default main buffer.
                unsafe { __android_log_buf_write(3, 5, b"TARE-Agent\0".as_ptr().cast(), message.as_ptr()); }
            }
        }
        Ok(())
    }
    fn note_instantaneous_event(&self, user: i32, package: &str, event: i32,
        tag: Option<&str>) -> std::result::Result<(), CallbackFailure> {
        // AOSP tests the volatile mode before entering mLock; OFF performs no package lookup.
        if self.enabled_mode() == 0 { return Ok(()); }
        let _guard = self.lock.enter();
        let agent = self.fields.lock().expect("IRS fields").agent.as_ref()
            .expect("Agent constructed").clone();
        agent.note_instantaneous_event(self, user, package, event, tag)
    }

    fn note_ongoing_event_started(&self, user: i32, package: &str, event: i32,
        tag: Option<&str>) -> std::result::Result<(), CallbackFailure> {
        if self.enabled_mode() == 0 { return Ok(()); }
        let _guard = self.lock.enter();
        // Start samples elapsedRealtime inside IRS.mLock, before selecting mAgent.
        let elapsed = native_system_clock_client::elapsed_realtime();
        let agent = self.fields.lock().expect("IRS fields").agent.as_ref()
            .expect("Agent constructed").clone();
        agent.note_ongoing_event(self, user, package, event, tag, elapsed)
    }

    fn note_ongoing_event_stopped(&self, user: i32, package: &str, event: i32,
        tag: Option<&str>) -> std::result::Result<(), CallbackFailure> {
        if self.enabled_mode() == 0 { return Ok(()); }
        // Stop samples elapsed time and wall time before taking IRS.mLock.
        let elapsed = native_system_clock_client::elapsed_realtime();
        let now = crate::native_tare_service::utils::current_time_millis();
        let _guard = self.lock.enter();
        let agent = self.fields.lock().expect("IRS fields").agent.as_ref()
            .expect("Agent constructed").clone();
        agent.stop_ongoing_action(self, user, package, event, tag, elapsed, now)
    }

    fn affordability_listener(&self, user: i32, package: &str,
        listener: AffordabilityChangeListener, bill: ActionBill, register: bool)
        -> std::result::Result<(), CallbackFailure> {
        if register && !self.has_battery.load(Ordering::SeqCst) { return Ok(()); }
        if self.is_system(user, package)? { return Ok(()); }
        let _guard = self.lock.enter();
        let agent = self.fields.lock().expect("IRS fields").agent.as_ref()
            .expect("Agent constructed").clone();
        agent.affordability_listener(self, user, package, listener, bill, register)
    }
    fn policy_enabled_mode(&self, policy: i32) -> i32 {
        let _guard = self.lock.enter();
        let ids = self.fields.lock().expect("IRS fields").policy.as_ref()
            .expect("policy assigned before publication").enabled_ids;
        if ids & policy == policy { self.enabled_mode() } else { 0 }
    }

    fn register_tare_state_listener(&self, listener: TareStateChangeListener,
        policy: i32) -> std::result::Result<(), CallbackFailure> {
        if !self.has_battery.load(Ordering::SeqCst) { return Ok(()); }
        let _monitor = self.state_listener_monitor.enter();
        let added = {
            let mut listeners = self.state_listeners.lock().expect("IRS state listeners");
            let entries = listeners.entry(policy).or_default();
            if entries.iter().any(|entry| entry.same_object(&listener)) { false }
            else { entries.push(listener.clone()); true }
        };
        if added {
            let handler = self.state_listener_handler.lock().expect("IRS listener Handler")
                .as_ref().expect("IrsHandler assigned before publication").clone();
            // Original sendToTarget ignores queue-closed false. Retain the added listener;
            // registration has no rollback and mode is read only when message 4 executes.
            match handler.send(StateListenerEvent { policy, listener },
                MessageOptions { what: 4, ..MessageOptions::default() }) {
                Ok(()) | Err(native_handler_runtime::HandlerError::QueueClosed) => {},
                Err(native_handler_runtime::HandlerError::CallbackFailed(error)) => return Err(error),
                Err(error) => return Err(CallbackFailure::new(error)),
            }
        }
        Ok(())
    }

    fn config_observer(&self) -> Arc<crate::native_tare_service::config_observer::ConfigObserver> {
        self.fields.lock().expect("IRS fields").config_observer.as_ref()
            .expect("ConfigObserver constructed before publication").clone()
    }

    pub(crate) fn update_tare_enabled_status(&self) -> Result<()> {
        let observer = self.config_observer();
        let mode_dc = observer.device_config().get_int("tare", "enable_tare_mode", 0)?;
        let configured = if self.has_battery.load(Ordering::SeqCst) {
            observer.settings().enabled_mode(mode_dc)?
        } else { 0 };
        let mode = if matches!(configured, 0..=2) { configured } else { 0 };
        let previous = self.enabled_mode.swap(mode, Ordering::SeqCst);
        if previous != mode {
            // The original setupEverything/tearDownEverything runs before the Handler notice.
            // Neither accounting branch is part of the reached OFF configuration yet.
            if previous == 0 || mode == 0 {
                return Err(format!("TARE enabled-mode transition {previous}->{mode} requires original setup/teardown").into());
            }
            return Err("TARE enabled-mode listener notification is not implemented".into());
        }
        Ok(())
    }

    pub(crate) fn on_tare_properties_changed(&self,
        properties: NativeDeviceConfigProperties) -> Result<()> {
        let observer = self.config_observer();
        let mut policy_updated = false;
        let _guard = self.lock.enter();
        for (name, value) in &properties.properties {
            match name.as_str() {
                "enable_tare_mode" => self.update_tare_enabled_status()?,
                "enable_tip3" => observer.enable_tip3.store(
                    value.as_deref().map_or(true, |value| value.eq_ignore_ascii_case("true")),
                    Ordering::SeqCst),
                "target_bg_battery_life_hrs" => {
                    let default = self.fields.lock().expect("IRS fields")
                        .default_target_background_battery_life_hours;
                    let hours = value.as_ref().and_then(|value| native_decimal_parse::i32_from_utf16(
                        &value.to_utf16_vec())).unwrap_or(default);
                    self.fields.lock().expect("IRS fields").target_background_battery_life_hours = hours;
                    return Err("TARE target stock-level adjustment is not implemented".into());
                }
                name if !policy_updated && (name.starts_with("am") || name.starts_with("js")
                    || name.starts_with("enable_policy")) => {
                    self.update_tare_economic_policy()?;
                    policy_updated = true;
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub(crate) fn on_tare_settings_changed(&self, uri: &str) -> Result<()> {
        match uri {
            "content://settings/global/enable_tare" => self.update_tare_enabled_status(),
            "content://settings/global/tare_alarm_manager_constants"
            | "content://settings/global/tare_job_scheduler_constants" =>
                self.update_tare_economic_policy(),
            _ => Ok(()),
        }
    }

    fn update_tare_economic_policy(&self) -> Result<()> {
        let _guard = self.lock.enter();
        if self.enabled_mode() != 0 {
            return Err("TARE enabled policy reconfiguration is not implemented".into());
        }
        // In OFF mode the original tears down an un-set-up policy and reconstructs defaults.
        let owner = self.self_ref.upgrade().expect("published IRS retains its owner");
        let policy = CompleteEconomicPolicy::new(&owner)?;
        let old = self.fields.lock().expect("IRS fields").policy.replace(policy);
        drop(old);
        Ok(())
    }
}
const NAME: &str = "com.android.server.tare.EconomyManagerInternal";

/// Original callback dispatched on the IRS Handler.
pub(crate) trait TareStateChangeCallback: Send + Sync {
    fn on_tare_enabled_mode_changed(&self, mode: i32) -> std::result::Result<(), CallbackFailure>;
}

/// A distinct listener object, including when two listeners use the same callback.
#[derive(Clone)]
pub(crate) struct TareStateChangeListener(Arc<Arc<dyn TareStateChangeCallback>>);

impl TareStateChangeListener {
    pub(crate) fn new(callback: Arc<dyn TareStateChangeCallback>) -> Self { Self(Arc::new(callback)) }

    fn same_object(&self, other: &Self) -> bool { Arc::ptr_eq(&self.0, &other.0) }

    fn on_changed(&self, mode: i32) -> std::result::Result<(), CallbackFailure> {
        self.0.on_tare_enabled_mode_changed(mode)
    }
}

/// The registered local interface for this exact InternalResourceService.
pub(crate) struct EconomyManagerInternal(Arc<InternalResourceService>);

impl EconomyManagerInternal {
    pub(crate) fn get() -> Option<Self> {
        native_framework::native_local_services::get_typed_service(NAME)
            .map(|owner| Self(owner.downcast::<InternalResourceService>()
                .expect("EconomyManagerInternal registered by InternalResourceService")))
    }

    pub(crate) fn get_enabled_mode(&self) -> i32 { self.0.enabled_mode() }
    pub(crate) fn get_policy_enabled_mode(&self, policy: i32) -> i32 {
        self.0.policy_enabled_mode(policy)
    }

    pub(crate) fn note_instantaneous_event(&self, user: i32, package: &str, event: i32,
        tag: Option<&str>) -> std::result::Result<(), CallbackFailure> {
        self.0.note_instantaneous_event(user, package, event, tag)
    }

    pub(crate) fn note_ongoing_event_started(&self, user: i32, package: &str, event: i32,
        tag: Option<&str>) -> std::result::Result<(), CallbackFailure> {
        self.0.note_ongoing_event_started(user, package, event, tag)
    }

    pub(crate) fn note_ongoing_event_stopped(&self, user: i32, package: &str, event: i32,
        tag: Option<&str>) -> std::result::Result<(), CallbackFailure> {
        self.0.note_ongoing_event_stopped(user, package, event, tag)
    }

    pub(crate) fn register_affordability_change_listener(&self, user: i32, package: &str,
        listener: &AffordabilityChangeListener, bill: &ActionBill) -> std::result::Result<(), CallbackFailure> {
        self.0.affordability_listener(user, package, listener.clone(), bill.clone(), true)
    }

    pub(crate) fn unregister_affordability_change_listener(&self, user: i32, package: &str,
        listener: &AffordabilityChangeListener, bill: &ActionBill) -> std::result::Result<(), CallbackFailure> {
        self.0.affordability_listener(user, package, listener.clone(), bill.clone(), false)
    }

    pub(crate) fn register_tare_state_change_listener(&self, listener: &TareStateChangeListener,
        policy: i32) -> std::result::Result<(), CallbackFailure> {
        self.0.register_tare_state_listener(listener.clone(), policy)
    }
}

impl crate::native_system_service::SystemService for InternalResourceService {
    fn name(&self) -> &'static str { "com.android.server.tare.InternalResourceService" }
    fn on_start(&self) -> std::result::Result<(), String> {
        let binder = self.fields.lock().expect("IRS fields").economy_stub.clone().expect("EconomyManagerStub assigned");
        native_framework::native_framework_service_manager::add_service("tare", binder).map_err(|error| error.to_string())
    }
    fn on_boot_phase(&self, phase: i32) -> std::result::Result<(), String> {
        self.boot_phase.store(phase, Ordering::SeqCst); // Original assignment precedes switch.
        match phase {
            500 => {
                let app_ops = native_framework::native_framework_service_manager::get_service("appops")
                    .map_err(|error| error.to_string())?;
                self.fields.lock().expect("IRS fields").app_ops_service = app_ops;
                let device_idle = native_framework::native_framework_service_manager::get_service("deviceidle")
                    .map_err(|error| error.to_string())?;
                self.fields.lock().expect("IRS fields").device_idle_controller = device_idle;
                self.config_observer().start(self.self_ref.upgrade()
                    .expect("published IRS retains its owner"))
                    .map_err(|error| error.to_string())?;
                if self.enabled_mode() == 0 { Ok(()) } else {
                    Err("TARE enabled phase500 listener setup is not implemented".into())
                }
            }
            600 | 1000 if self.enabled_mode() == 0 => Ok(()),
            600 | 1000 => Err(format!("TARE enabled phase {phase} is not implemented")),
            _ => Ok(()),
        }
    }
}
// A private weak back-reference avoids an unrooted cycle on early constructor failure.
// Before this Binder is published, original static modifiers and LocalServices retain IRS.
// They never remove it during the process lifetime. No weak callback is substituted for an
// externally retainable object that may outlive those original roots.
struct EconomyManagerStub(Weak<InternalResourceService>);
fn endpoint() -> Endpoint {
    Endpoint { binder_class: "com.android.server.tare.InternalResourceService$EconomyManagerStub",
        method_name: "getEnabledMode", transaction_code: 1,
        trace_name: Some("AIDL::java::IEconomyManager::getEnabledMode::server") }
}
extern "C" fn before_header(code: u32, _: *const c_void, _: *mut c_void, flags: u32, _: *mut c_void) -> *mut c_void {
    if code == 1 { native_framework::native_framework_binder_dispatch_client::preopen(endpoint(), flags) }
    else { std::ptr::null_mut() }
}
impl Remotable for EconomyManagerStub {
    fn get_descriptor() -> &'static str { "android.app.tare.IEconomyManager" }
    fn get_class() -> InterfaceClass {
        static INIT: std::sync::Once = std::sync::Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("EconomyManagerStub class") }
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
        -> std::result::Result<(), StatusCode> {
        if code != 1 { return Err(StatusCode::UNKNOWN_TRANSACTION); }
        let mut dispatch = Transaction::enter(endpoint())?;
        let result = (|| {
            let service = self.0.upgrade().ok_or(StatusCode::UNKNOWN_ERROR)?;
            let mode = service.enabled_mode();
            // Original no-argument AIDL: no permission check, identity clear or EOF check.
            reply.write(&Status::ok())?;
            reply.write(&mode)
        })();
        dispatch.finish(data, reply);
        result
    }
    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> std::result::Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_ERROR) // Original permission/dump/shell path remains unfinished.
    }
}
