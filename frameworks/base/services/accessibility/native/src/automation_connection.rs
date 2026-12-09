// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The original service-connection Binder shared by ordinary services and UiAutomation.
use super::{super::{Caller, INTERACTION_DESCRIPTOR, ServiceEvents, State}, AccessibilityManagerService, EventConfig, Result};
use crate::native_accessibility_service::window_manager::window_observer::ReportedWindow;
use binder::{Interface, SpIBinder, Status, StatusCode, binder_impl::{
    Binder, BorrowedParcel, InterfaceClass, FIRST_CALL_TRANSACTION, FLAG_ONEWAY, Remotable, Serialize,
    TransactionCode,
}};
use native_framework::{
    native_binder_death::{failure::status_to_callback_failure, proxy},
    native_binder_failure_sdk::{enforce_no_data_avail, recover_callback_failure},
    native_binder_process::{BinderCallingIdentity, calling_pid},
    native_bundle_object::BundleReference,
    native_graphics_region_client::Region,
    native_framework_binder_dispatch_client::{self as trace_dispatch, Endpoint, Transaction},
    native_locale_list::{parcel as locale_parcel},
    native_locale_list_client::LocaleList,
    native_package_client::ServiceResolveInfo,
    native_spannable::PlainText,
    native_text_utils::parcel::write_char_sequence,
    native_system_clock_client::uptime_millis,
};
use std::{ffi::c_void, sync::{Arc, LazyLock, Once, Weak}};

#[path = "service_resolve_parcel.rs"]
mod service_resolve_parcel;

static COMPONENT_CLASS: LazyLock<Vec<u16>> = LazyLock::new(|| "android.content.ComponentName".encode_utf16().collect());
static WINDOW_INFO_CLASS: LazyLock<Vec<u16>> = LazyLock::new(||
    "android.view.accessibility.AccessibilityWindowInfo".encode_utf16().collect());
const CAPABILITY_RETRIEVE_CONTENT: i32 = 1;
const FLAG_INCLUDE_NOT_IMPORTANT: i32 = 2;
const FLAG_REPORT_IDS: i32 = 0x10;
const FLAG_RETRIEVE_WINDOWS: i32 = 0x40;
const ACTIVE_WINDOW: i32 = i32::MAX;
const ANY_WINDOW: i32 = -2;
const WAIT_WINDOWS_MS: i64 = 5_000;
const USER_ACTIVITY_ACCESSIBILITY: i32 = 3;
const ACTION_CLICK: i32 = 0x10;
const ACTION_LONG_CLICK: i32 = 0x20;
const ACTION_ACCESSIBILITY_FOCUS: i32 = 0x40;
const ACTION_CLEAR_ACCESSIBILITY_FOCUS: i32 = 0x80;

struct ServiceConnection {
    manager: Weak<AccessibilityManagerService>,
    id: i32,
}

pub(in super::super) fn create_binder(manager: &Arc<AccessibilityManagerService>, id: i32) -> SpIBinder {
    Binder::new(ServiceConnection { manager: Arc::downgrade(manager), id }).as_binder()
}

fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    macro_rules! selected {
        ($($offset:literal => $name:literal),+ $(,)?) => {
            match code.checked_sub(FIRST_CALL_TRANSACTION)? {
                $($offset => ($name, concat!("AIDL::java::IAccessibilityServiceConnection::", $name, "::server")),)+
                _ => return None,
            }
        };
    }
    let (method_name, trace_name) = selected! {
        0 => "setServiceInfo",
        1 => "setAttributionTag",
        2 => "findAccessibilityNodeInfoByAccessibilityId",
        3 => "findAccessibilityNodeInfosByText",
        4 => "findAccessibilityNodeInfosByViewId",
        5 => "findFocus",
        6 => "focusSearch",
        7 => "performAccessibilityAction",
        8 => "getWindow",
        9 => "getWindows",
        10 => "getServiceInfo",
        13 => "disableSelf",
    };
    Some(Endpoint { binder_class: "com.android.server.accessibility.AbstractAccessibilityServiceConnection",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}

extern "C" fn before_header(code: u32, _: *const c_void, _: *mut c_void,
    flags: u32, _: *mut c_void) -> *mut c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry| trace_dispatch::preopen(entry, flags))
}

impl Remotable for ServiceConnection {
    fn get_descriptor() -> &'static str { "android.accessibilityservice.IAccessibilityServiceConnection" }

    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            trace_dispatch::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        unsafe { CLASS.expect("IAccessibilityServiceConnection Binder class") }
    }

    fn on_dump(&self, _: &std::fs::File, _: &[&std::ffi::CStr]) -> std::result::Result<(), StatusCode> {
        Ok(())
    }

    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
        -> std::result::Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else { return Err(StatusCode::UNKNOWN_TRANSACTION); };
        let mut transaction = Transaction::enter(entry)?;
        if let Err(original) = self.dispatch(code - FIRST_CALL_TRANSACTION, data, reply) {
            match unsafe { recover_callback_failure(transaction.platform_session(), original, reply) } {
                Ok(result) => result?,
                Err(original) => std::panic::panic_any(original),
            }
        }
        transaction.finish(data, reply);
        Ok(())
    }
}

impl ServiceConnection {
    fn dispatch(&self, offset: u32, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
        -> Result<()> {
        let manager = self.manager.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        match offset {
            0 => {
                let config = (proxy::read_int(data) != 0).then(|| ServiceInfo::read(data)).transpose()?;
                enforce_no_data_avail(data)?;
                let _monitor = manager.monitor.enter();
                if let Some(config) = config {
                    let current = manager.current_user();
                    if !self.has_current_user_access(&manager, current)? { return write(reply, &Status::ok()); }
                    let mut state = manager.state.lock();
                    if let Some((info, events)) = self.info_and_events(&mut state, current) {
                        info.update_dynamic(config);
                        events.update_config(info.event_config());
                        drop(state);
                        manager.service_connections_changed(current)?;
                    }
                }
                write(reply, &Status::ok())
            }
            1 => {
                let tag = proxy::read_string16_original(data)?.map(|text| String::from_utf16_lossy(&text));
                enforce_no_data_avail(data)?;
                let _monitor = manager.monitor.enter();
                let current = manager.current_user();
                if self.has_current_user_access(&manager, current)? {
                    if let Some(service) = manager.state.lock().user(current).connections.iter_mut()
                        .find(|service| service.id == self.id && service.events().is_some()) {
                        service.attribution_tag = tag;
                    }
                }
                write(reply, &Status::ok())
            }
            2..=6 => {
                let request = NodeQuery::read(offset, data)?;
                let packages = self.forward_query(&manager, request)?;
                write(reply, &Status::ok())?;
                proxy::write_string16_array(reply, packages.as_deref())
            }
            7 => {
                let sent = self.perform_action(&manager, ActionRequest::read(data)?)?;
                write(reply, &Status::ok())?;
                write(reply, &i32::from(sent))
            }
            8 => {
                let id = proxy::read_int(data);
                enforce_no_data_avail(data)?;
                let _monitor = manager.monitor.enter();
                let user = manager.current_user();
                let window = if self.has_current_user_access(&manager, user)? && self.observes_windows(&manager) {
                    self.await_windows(&manager, manager.windows.display_id_for_id_locked(user, id)?)?;
                    if self.observes_windows(&manager) && manager.check_connection_access(self.id)? {
                        manager.windows.window_locked(user, id)
                    } else { None }
                } else { None };
                write(reply, &Status::ok())?;
                write(reply, &i32::from(window.is_some()))?;
                if let Some(window) = window { write_window(&window, self.id, reply)?; }
                Ok(())
            }
            9 => {
                enforce_no_data_avail(data)?;
                let _monitor = manager.monitor.enter();
                let windows = self.window_lists(&manager)?;
                write(reply, &Status::ok())?;
                write(reply, &i32::from(windows.is_some()))?;
                if let Some(windows) = windows {
                    write_count(reply, windows.len())?;
                    for (display, windows) in windows {
                        write_count(reply, windows.len())?;
                        for window in windows {
                            string(reply, Some(&WINDOW_INFO_CLASS))?;
                            write_window(&window, self.id, reply)?;
                        }
                        write(reply, &display)?;
                    }
                }
                Ok(())
            }
            10 => {
                enforce_no_data_avail(data)?;
                let info = {
                    let _monitor = manager.monitor.enter();
                    let state = manager.state.lock();
                    state.automation.as_ref().filter(|s| s.id == self.id)
                        .map(|s| (s.info.clone(), None))
                        .or_else(|| state.users.get(&state.current_user)?.connections.iter()
                            .find(|service| service.id == self.id)
                            .map(|service| (service.info.clone(), Some(service.installed.resolve.clone()))))
                };
                write(reply, &Status::ok())?;
                write(reply, &i32::from(info.is_some()))?;
                if let Some((info, resolve)) = info { info.write(reply, resolve.as_deref())?; }
                Ok(())
            }
            13 => {
                enforce_no_data_avail(data)?;
                let _monitor = manager.monitor.enter();
                let user = manager.current_user();
                if self.has_current_user_access(&manager, user)? { manager.disable_registered_service(user, self.id)?; }
                write(reply, &Status::ok())
            }
            _ => unreachable!("selected IAccessibilityServiceConnection transaction"),
        }
    }

    fn has_current_user_access(&self, manager: &AccessibilityManagerService, user: i32) -> Result<bool> {
        if manager.state.lock().automation.as_ref().is_some_and(|session| session.live_id() == Some(self.id)) {
            return Ok(true);
        }
        manager.security.has_service_user_access(Caller::capture(), user)
    }

    fn info_and_events<'a>(&self, state: &'a mut State, user: i32)
        -> Option<(&'a mut ServiceInfo, &'a Arc<ServiceEvents>)> {
        if let Some(session) = state.automation.as_mut().filter(|session| session.id == self.id) {
            return Some((&mut session.info, session.events.as_ref()?));
        }
        let service = state.users.get_mut(&user)?.connections.iter_mut().find(|service| service.id == self.id)?;
        service.info_and_events()
    }

    fn observes_windows(&self, manager: &AccessibilityManagerService) -> bool {
        let mut state = manager.state.lock();
        let user = state.current_user;
        self.info_and_events(&mut state, user).is_some_and(|(_, events)| events.observes_windows())
    }

    fn await_windows(&self, manager: &AccessibilityManagerService, display: i32) -> Result<()> {
        let monitor = manager.monitor.enter();
        let start = uptime_millis();
        while self.observes_windows(manager) && !manager.windows.windows_ready_locked(display) {
            let remaining = WAIT_WINDOWS_MS - (uptime_millis() - start) as i64;
            if remaining <= 0 { break; }
            match monitor.wait(remaining, 0) {
                Ok(()) | Err(native_monitor_client::WaitError::Interrupted) => {},
                Err(error) => return Err(native_framework::native_handler_runtime::CallbackFailure::new(error)),
            }
        }
        Ok(())
    }

    fn window_lists(&self, manager: &AccessibilityManagerService) -> Result<Option<Vec<(i32, Vec<ReportedWindow>)>>> {
        if !self.has_current_user_access(manager, manager.current_user())? || !self.observes_windows(manager) {
            return Ok(None);
        }
        let displays = manager.windows.tracked_display_ids_locked(true, true);
        for &id in &displays { self.await_windows(manager, id)?; }
        if !self.observes_windows(manager) || !manager.check_connection_access(self.id)? { return Ok(None); }
        Ok(Some(displays.into_iter().filter_map(|id| manager.windows.windows_locked(id)
            .map(|windows| (id, windows))).collect()))
    }

    fn forward_query(&self, manager: &AccessibilityManagerService, request: NodeQuery)
        -> Result<Option<Vec<Option<Vec<u16>>>>> {
        let caller = Caller::capture();
        let pid = calling_pid();
        let (remote, flags, region, transform, token) = {
            let _monitor = manager.monitor.enter();
            let user = manager.current_user();
            if !self.has_current_user_access(manager, user)? { return Ok(None); }
            let flags = {
                let mut state = manager.state.lock();
                let Some((info, events)) = self.info_and_events(&mut state, user)
                    .filter(|(info, _)| info.can_retrieve())
                    else { return Ok(None); };
                if matches!(&request.operation, NodeOperation::ById | NodeOperation::ByText(_) | NodeOperation::ByViewId(_))
                    && !info.uses_cache {
                    info.uses_cache = true;
                    events.update_config(info.event_config());
                }
                info.fetch_flags() | request.flags
            };
            let window = match (request.window, &request.operation) {
                (ANY_WINDOW, NodeOperation::FindFocus(kind)) => manager.windows.focused_window_id_locked(*kind),
                (ACTIVE_WINDOW, operation) if !matches!(operation, NodeOperation::FindFocus(_)) =>
                    manager.windows.active_window_id(user)?,
                _ => request.window,
            };
            if !manager.can_retrieve_window(caller, user, window)? { return Ok(None); }
            let Some(remote) = manager.windows.connection_locked(user, window) else { return Ok(None); };
            if !manager.check_connection_access(self.id)? { return Ok(None); }
            let mut region = Region::new();
            let partial = manager.windows.compute_partial_interactive_region_locked(user, window, &mut region);
            (remote, flags, partial.then_some(region), manager.windows.window_transform_locked(user, window),
                manager.windows.token_locked(user, window))
        };
        let (matrix, magnification) = match transform {
            Some(transform) => transform,
            None => manager.wm.accessibility_window_transform(token.as_ref())?,
        };
        let _identity = BinderCallingIdentity::clear();
        let sent = native_binder_failure_sdk::transact_with_descriptor(&remote.remote, &INTERACTION_DESCRIPTOR,
            FIRST_CALL_TRANSACTION + request.operation.offset(), FLAG_ONEWAY, false, |mut data| {
                write(&mut data, &request.node)?;
                match &request.operation {
                    NodeOperation::ById => {},
                    NodeOperation::ByText(text) | NodeOperation::ByViewId(text) => string(&mut data, text.as_deref())?,
                    NodeOperation::FindFocus(kind) | NodeOperation::FocusSearch(kind) => write(&mut data, kind)?,
                }
                write(&mut data, &i32::from(region.is_some()))?;
                if let Some(region) = &region { region.write_to_parcel(&mut data)?; }
                write(&mut data, &request.interaction)?;
                write(&mut data, &request.callback)?;
                write(&mut data, &flags)?;
                write(&mut data, &pid)?;
                write(&mut data, &request.thread)?;
                write(&mut data, &1_i32)?;
                for component in magnification { write(&mut data, &component)?; }
                write(&mut data, matrix.as_slice())?;
                if matches!(request.operation, NodeOperation::ById) {
                    write(&mut data, &i32::from(request.arguments.is_some()))?;
                    if let Some(args) = &request.arguments { args.write_to_parcel(&mut data, 0)?; }
                }
                Ok(())
            });
        match sent {
            Ok(_) => Ok(Some(manager.security.valid_reported_packages(remote.uid, remote.package))),
            Err(error) if error.remote_exception => Ok(None),
            Err(error) => Err(error.failure),
        }
    }

    fn perform_action(&self, manager: &AccessibilityManagerService, request: ActionRequest) -> Result<bool> {
        let caller = Caller::capture();
        let pid = calling_pid();
        let (remote, flags, window_token, outside) = {
            let _monitor = manager.monitor.enter();
            let user = manager.current_user();
            if !self.has_current_user_access(manager, user)? { return Ok(false); }
            let flags = {
                let mut state = manager.state.lock();
                let Some((info, _)) = self.info_and_events(&mut state, user)
                    .filter(|(info, _)| info.can_retrieve())
                    else { return Ok(false); };
                info.fetch_flags()
            };
            let window = if request.window == ACTIVE_WINDOW { manager.windows.active_window_id(user)? }
                else { request.window };
            if !manager.can_retrieve_window(caller, user, window)? { return Ok(false); }
            let Some(connection) = manager.windows.connection_locked(user, window) else { return Ok(false); };
            if !manager.check_connection_access(self.id)? { return Ok(false); }
            let token = if matches!(request.action, ACTION_ACCESSIBILITY_FOCUS | ACTION_CLEAR_ACCESSIBILITY_FOCUS) {
                None
            } else {
                manager.windows.token_locked(user, window)
            };
            let outside = if matches!(request.action, ACTION_CLICK | ACTION_LONG_CLICK) {
                manager.windows.outside_touch_windows_locked(window).into_iter().filter_map(|id|
                    manager.windows.connection_locked(user, id)).collect()
            } else { Vec::new() };
            (connection.remote, flags, token, outside)
        };

        let _identity = BinderCallingIdentity::clear();
        let power = manager.context.power_manager().map_err(status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        power.user_activity_with_event(uptime_millis() as i64, USER_ACTIVITY_ACCESSIBILITY, 0)
            .map_err(status_to_callback_failure)?;
        for observer in outside {
            let sent = native_binder_failure_sdk::transact_with_descriptor(&observer.remote, &INTERACTION_DESCRIPTOR,
                FIRST_CALL_TRANSACTION + 7, FLAG_ONEWAY, false, |_| Ok(()));
            if let Err(error) = sent {
                if !error.remote_exception { return Err(error.failure); }
            }
        }
        if let Some(token) = window_token { manager.wm.request_window_focus(&token)?; }
        let sent = native_binder_failure_sdk::transact_with_descriptor(&remote, &INTERACTION_DESCRIPTOR,
            FIRST_CALL_TRANSACTION + 5, FLAG_ONEWAY, false, |mut data| {
                write(&mut data, &request.node)?;
                write(&mut data, &request.action)?;
                write(&mut data, &i32::from(request.arguments.is_some()))?;
                if let Some(args) = &request.arguments { args.write_to_parcel(&mut data, 0)?; }
                write(&mut data, &request.interaction)?;
                write(&mut data, &request.callback)?;
                write(&mut data, &flags)?;
                write(&mut data, &pid)?;
                write(&mut data, &request.thread)
            });
        match sent {
            Ok(_) => Ok(true),
            Err(error) if error.remote_exception => Ok(false),
            Err(error) => Err(error.failure),
        }
    }
}

struct ActionRequest {
    window: i32,
    node: i64,
    action: i32,
    arguments: Option<BundleReference>,
    interaction: i32,
    callback: Option<SpIBinder>,
    thread: i64,
}

impl ActionRequest {
    fn read(data: &BorrowedParcel<'_>) -> Result<Self> {
        let window = proxy::read_int(data);
        let node = proxy::read_long(data);
        let action = proxy::read_int(data);
        let arguments = if proxy::read_int(data) != 0 { BundleReference::read_nullable(data)? } else { None };
        let interaction = proxy::read_int(data);
        let callback = proxy::read_strong_binder(data);
        let thread = proxy::read_long(data);
        enforce_no_data_avail(data)?;
        Ok(Self { window, node, action, arguments, interaction, callback, thread })
    }
}

enum NodeOperation {
    ById,
    ByViewId(Option<Vec<u16>>),
    ByText(Option<Vec<u16>>),
    FindFocus(i32),
    FocusSearch(i32),
}

impl NodeOperation {
    fn offset(&self) -> u32 {
        match self { Self::ById => 0, Self::ByViewId(_) => 1, Self::ByText(_) => 2,
            Self::FindFocus(_) => 3, Self::FocusSearch(_) => 4 }
    }
}

struct NodeQuery {
    window: i32,
    node: i64,
    operation: NodeOperation,
    interaction: i32,
    callback: Option<SpIBinder>,
    flags: i32,
    thread: i64,
    arguments: Option<BundleReference>,
}

impl NodeQuery {
    fn read(offset: u32, data: &BorrowedParcel<'_>) -> Result<Self> {
        let window = proxy::read_int(data);
        let node = proxy::read_long(data);
        let operation = match offset {
            3 => NodeOperation::ByText(proxy::read_string16_original(data)?),
            4 => NodeOperation::ByViewId(proxy::read_string16_original(data)?),
            5 => NodeOperation::FindFocus(proxy::read_int(data)),
            6 => NodeOperation::FocusSearch(proxy::read_int(data)),
            _ => NodeOperation::ById,
        };
        let interaction = proxy::read_int(data);
        let callback = proxy::read_strong_binder(data);
        let flags = if offset == 2 { proxy::read_int(data) } else { 0 };
        let thread = proxy::read_long(data);
        let arguments = if offset == 2 && proxy::read_int(data) != 0 {
            BundleReference::read_nullable(data)?
        } else { None };
        enforce_no_data_avail(data)?;
        Ok(Self { window, node, operation, interaction, callback, flags, thread, arguments })
    }
}

#[derive(Clone)]
pub(in super::super) struct ServiceInfo {
    event_types: i32,
    packages: Option<Vec<Option<Vec<u16>>>>,
    feedback: i32,
    notification_timeout: i64,
    noninteractive_timeout: i32,
    interactive_timeout: i32,
    flags: i32,
    crashed: i32,
    component: Option<(Option<Vec<u16>>, Option<Vec<u16>>)>,
    settings_activity: Option<Vec<u16>>,
    capabilities: i32,
    summary_res: i32,
    summary: Option<Vec<u16>>,
    description_res: i32,
    animation_res: i32,
    html_res: i32,
    description: Option<Vec<u16>>,
    tool: bool,
    tile: Option<Vec<u16>>,
    intro_res: i32,
    motion_sources: i32,
    uses_cache: bool,
    target_sdk: Option<i32>,
}

#[path = "service_info_manifest.rs"]
mod service_info_manifest;

impl ServiceInfo {
    pub(in super::super) fn read(data: &BorrowedParcel<'_>) -> Result<Self> {
        use proxy::{read_int as int, read_long as long, read_string16_original as string};
        let event_types = int(data);
        let packages = proxy::create_string16_array_classified(data)?;
        let feedback = int(data);
        let notification_timeout = long(data);
        let noninteractive_timeout = int(data);
        let interactive_timeout = int(data);
        let flags = int(data);
        let crashed = int(data);
        let component = if let Some(class) = string(data)? {
            if class != *COMPONENT_CLASS { return Err(bad_info("Invalid ComponentName class")); }
            Some((string(data)?, string(data)?))
        } else { None };
        native_framework::native_accessibility_manager::consume_resolve_info(data)?;
        Ok(Self { event_types, packages, feedback, notification_timeout, noninteractive_timeout,
            interactive_timeout, flags, crashed, component, settings_activity: string(data)?,
            capabilities: int(data), summary_res: int(data), summary: string(data)?,
            description_res: int(data), animation_res: int(data), html_res: int(data),
            description: string(data)?, tool: int(data) != 0, tile: string(data)?,
            intro_res: int(data), motion_sources: int(data), uses_cache: false, target_sdk: None })
    }

    pub(in super::super) fn write(&self, data: &mut BorrowedParcel<'_>,
        resolve: Option<&ServiceResolveInfo>) -> Result<()> {
        write(data, &self.event_types)?;
        proxy::write_string16_array(data, self.packages.as_deref())?;
        write(data, &self.feedback)?;
        write(data, &self.notification_timeout)?;
        for value in [self.noninteractive_timeout, self.interactive_timeout, self.flags, self.crashed] {
            write(data, &value)?;
        }
        string(data, self.component.as_ref().map(|_| COMPONENT_CLASS.as_slice()))?;
        if let Some((package, class)) = &self.component {
            string(data, package.as_deref())?;
            string(data, class.as_deref())?;
        }
        service_resolve_parcel::write_nullable(data, resolve)?;
        string(data, self.settings_activity.as_deref())?;
        write(data, &self.capabilities)?;
        write(data, &self.summary_res)?;
        string(data, self.summary.as_deref())?;
        for value in [self.description_res, self.animation_res, self.html_res] { write(data, &value)?; }
        string(data, self.description.as_deref())?;
        write(data, &i32::from(self.tool))?;
        string(data, self.tile.as_deref())?;
        write(data, &self.intro_res)?;
        write(data, &self.motion_sources)
    }

    pub(super) fn set_automation_component(&mut self) {
        self.component = Some((Some("com.android.server.accessibility".encode_utf16().collect()),
            Some("UiAutomation".encode_utf16().collect())));
    }

    pub(in super::super) fn matches_feedback(&self, mask: i32) -> bool {
        mask == -1 || mask & self.feedback != 0
    }

    fn update_dynamic(&mut self, source: Self) {
        self.event_types = source.event_types;
        self.packages = source.packages;
        self.feedback = source.feedback;
        self.notification_timeout = source.notification_timeout;
        self.noninteractive_timeout = source.noninteractive_timeout;
        self.interactive_timeout = source.interactive_timeout;
        const REQUEST_ACCESSIBILITY_BUTTON: i32 = 0x100;
        self.flags = if self.target_sdk.is_none_or(|sdk| sdk > 29) {
            (source.flags & !REQUEST_ACCESSIBILITY_BUTTON) | (self.flags & REQUEST_ACCESSIBILITY_BUTTON)
        } else { source.flags };
        self.motion_sources = source.motion_sources;
    }

    fn can_retrieve(&self) -> bool { self.capabilities & CAPABILITY_RETRIEVE_CONTENT != 0 }

    fn includes_not_important(&self) -> bool {
        self.target_sdk.is_none_or(|sdk| sdk >= 16) && self.flags & FLAG_INCLUDE_NOT_IMPORTANT != 0
    }

    fn fetch_flags(&self) -> i32 {
        (i32::from(self.includes_not_important()) * 0x80)
            | (i32::from(self.flags & FLAG_REPORT_IDS != 0) * 0x100)
            | (i32::from(self.tool) * 0x200)
    }

    pub(in super::super) fn set_crashed(&mut self, crashed: bool) { self.crashed = i32::from(crashed); }

    pub(in super::super) fn event_config(&self) -> EventConfig {
        EventConfig { event_types: self.event_types,
            package_names: self.packages.iter().flatten().filter_map(Clone::clone).collect(),
            timeout: self.notification_timeout.max(0) as u64, is_tool: self.tool,
            include_not_important: self.includes_not_important(), uses_cache: self.uses_cache,
            can_retrieve: self.can_retrieve(), retrieve_interactive_windows: self.flags & FLAG_RETRIEVE_WINDOWS != 0,
            default_service: self.flags & 1 != 0, ime_session_callback: None }
    }
}

fn write_window(window: &ReportedWindow, connection: i32, data: &mut BorrowedParcel<'_>) -> Result<()> {
    let properties = i32::from(window.active) | (i32::from(window.focused) << 1)
        | (i32::from(window.accessibility_focused) << 2) | (i32::from(window.in_picture_in_picture) << 3);
    for value in [window.display, window.kind, window.layer, properties, window.id,
        window.parent.unwrap_or(-1), window.task] { write(data, &value)?; }
    window.region.write_to_parcel(data)?;
    let title = window.title.clone().map(PlainText::from_owned);
    write_char_sequence(title.as_ref(), data, 0)?;
    write(data, &window.anchor)?;
    write(data, &window.transition_time_millis)?;
    write_count(data, window.children.len())?;
    for child in &window.children { write(data, child)?; }
    write(data, &connection)?;
    let locales = window.locales.clone().unwrap_or_else(LocaleList::empty);
    locale_parcel::write_typed(Some(&locales), Some(data), 0)
}

fn write<T: Serialize + ?Sized>(data: &mut BorrowedParcel<'_>, value: &T) -> Result<()> {
    data.write(value).map_err(|status| status_to_callback_failure(status.into()))
}

fn write_count(data: &mut BorrowedParcel<'_>, len: usize) -> Result<()> {
    write(data, &i32::try_from(len).map_err(|_| native_throwable_sdk::out_of_memory_failure())?)
}

fn string(data: &mut BorrowedParcel<'_>, value: Option<&[u16]>) -> Result<()> {
    proxy::write_string16(data, value).map_err(status_to_callback_failure)
}

fn bad_info(message: &str) -> native_framework::native_handler_runtime::CallbackFailure {
    proxy::bad_parcelable_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}
