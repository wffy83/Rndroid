// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original StatusBarManagerService state, LocalServices, bar registration and callbacks.
//! The actual SystemUI Binder owns UI; this service supplies authority and recovery state.
#[cfg(native_services_image)]
use crate::native_activity_task_manager::ActivityTaskManagerLocalServiceLease;
#[cfg(not(native_services_image))]
type ActivityTaskManagerLocalServiceLease = LocalService;
#[cfg(native_services_image)]
use crate::native_activity_manager_service::ActivityManagerLocalServiceLease as ActivityManagerInternal;
#[cfg(not(native_services_image))]
use native_framework::native_activity_manager_internal_client::ActivityManagerInternal;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_statusbar::internal::{SystemBarAttributesChanged, UdfpsRefreshRateCallback};
use crate::native_statusbar::session_monitor::SessionMonitor;
use crate::native_statusbar::tile_request_tracker::TileRequestTracker;
use binder::{Interface, SpIBinder, Strong};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_handler_runtime::{CallbackFailure, Handler, HandlerError, HandlerExecutor};
use native_framework::native_local_services::LocalService;
use native_framework::native_biometric_interfaces::context_listener::IBiometricContextListener;
use native_framework::native_statusbar_interfaces::{CallFailure, service::IStatusBarService,
    session_listener::SessionListener};
use native_framework::native_instance_id::InstanceId;
use native_framework::{native_appearance_region::AppearanceRegion, native_letterbox_details::LetterboxDetails};
use native_monitor_client::Monitor;
use crate::native_notification_delegate::NotificationDelegate;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, Weak};

const MESSAGE: &str = "StatusBarManagerService";
const DISABLE_MASK: i32 = 0x07ff0000;

// The original Framework types/protocols are shared with all platform owners;
// the service has no icon DTO, shadow interface or private callback authority.
use native_framework::native_status_bar_icon::{
    register_result::{IconMap, ReferenceArray}, arrays::{AppearanceRegions, Letterboxes}};
use native_framework::native_statusbar_interfaces::status_bar::IStatusBar as StatusBar;
use crate::native_global_actions_provider::GlobalActionsListener;
mod registration;
mod disable_records;
use disable_records::DisableRecord;

struct UiState {
    appearance: i32, appearance_regions: ReferenceArray<AppearanceRegion>, transient_types: i32,
    navbar_color_managed_by_ime: bool, behavior: i32, requested_visible_types: i32,
    package_name: Option<Vec<u16>>, disabled1: i32, disabled2: i32,
    ime_vis: i32, ime_back: i32, show_ime_switcher: bool, ime_token: Option<SpIBinder>,
    letterbox_details: ReferenceArray<LetterboxDetails>,
}
impl Default for UiState {
    fn default() -> Self { Self { appearance: 0, appearance_regions: Arc::new(Mutex::new(Vec::new().into_boxed_slice())), transient_types: 0,
        navbar_color_managed_by_ime: false, behavior: 0, requested_visible_types: !8,
        package_name: Some("none".to_utf16_vec()), disabled1: 0, disabled2: 0,
        ime_vis: 0, ime_back: 0, show_ime_switcher: false, ime_token: None,
        letterbox_details: Arc::new(Mutex::new(Vec::new().into_boxed_slice())) } }
}
struct Fields {
    displays: BTreeMap<i32, UiState>, current_user: i32,
    disable_records: Vec<Arc<DisableRecord>>,
    biometric_context: Option<Strong<dyn IBiometricContextListener>>,
    udfps_refresh_rate_callback: Option<Strong<dyn UdfpsRefreshRateCallback>>,
}

/// The original StatusBarManagerService instance. Same LocalServices publication and
/// actual Binder receiver retain this object, not independent status-bar state.
/// Holding: bar / outward / actual IStatusBar peer / replacement or death;
/// bar_death / member with inward Weak<Self> / original recipient / process end;
/// icons / member / original shared Frame descriptors / removal or replacement;
/// global_action_listener / outward / actual policy listener / replacement or process end;
/// fields.udfps/biometric / outward / same original callback interfaces / replacement.
pub struct StatusBarManagerService {
    context: Arc<NativeApplicationContext>, handler: Handler, lock: Monitor,
    weak_self: Weak<Self>, sys_ui_token: SpIBinder,
    fields: Mutex<Fields>, bar: Mutex<Option<Strong<dyn StatusBar>>>,
    icons_monitor: Monitor, icons: IconMap,
    bar_death: native_framework::native_binder_death::BinderDeathRecipient,
    global_action_listener: Mutex<Option<Arc<dyn GlobalActionsListener>>>,
    notification_delegate: Mutex<Option<Arc<dyn NotificationDelegate>>>,
    activity_task_manager: Mutex<Option<ActivityTaskManagerLocalServiceLease>>,
    package_manager: Mutex<Option<LocalService>>, activity_manager: Mutex<Option<ActivityManagerInternal>>,
    tile_request_tracker: Mutex<Option<Arc<TileRequestTracker>>>,
    session_monitor: Mutex<Option<Arc<SessionMonitor>>>,
}
impl StatusBarManagerService {
    pub(crate) fn show_recent_apps(&self, from_alt_tab: bool) -> Result<(), CallbackFailure> {
        if let Some(bar) = self.bar() {
            ignore_remote(bar.showRecentApps(from_alt_tab))?;
        }
        Ok(())
    }

    pub(crate) fn hide_recent_apps(&self, from_alt_tab: bool, from_home: bool) -> Result<(), CallbackFailure> {
        if let Some(bar) = self.bar() {
            ignore_remote(bar.hideRecentApps(from_alt_tab, from_home))?;
        }
        Ok(())
    }

    pub(crate) fn toggle_recent_apps(&self) -> Result<(), CallbackFailure> {
        if let Some(bar) = self.bar() {
            ignore_remote(bar.toggleRecentApps())?;
        }
        Ok(())
    }

    pub(crate) fn preload_recent_apps(&self) -> Result<(), CallbackFailure> {
        if let Some(bar) = self.bar() {
            ignore_remote(bar.preloadRecentApps())?;
        }
        Ok(())
    }

    pub(crate) fn cancel_preload_recent_apps(&self) -> Result<(), CallbackFailure> {
        if let Some(bar) = self.bar() {
            ignore_remote(bar.cancelPreloadRecentApps())?;
        }
        Ok(())
    }

    pub(crate) fn set_udfps_refresh_rate_callback(&self, callback: Strong<dyn UdfpsRefreshRateCallback>)
        -> Result<(), CallbackFailure> {
        {
            let _monitor = self.lock.enter();
            let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .udfps_refresh_rate_callback.replace(callback.clone());
            drop(retired);
        }
        if let Some(bar) = self.bar() { ignore_remote(bar.setUdfpsRefreshRateCallback(Some(callback.as_binder())))?; }
        Ok(())
    }
    /// Original Stub identity retaining this same constructor object, for its ServiceManager
    /// publication. The constructor itself does not publish the service Binder early.
    pub fn service_binder(self: &Arc<Self>) -> Strong<dyn IStatusBarService> {
        native_framework::native_statusbar_interfaces::service::BnStatusBarService::new_binder(
            StatusBarServiceBinder(Arc::clone(self)), binder::BinderFeatures::default())
    }
    /// Original instance initializers, LocalServices publication, default display,
    /// same Context Display listener, three nullable LocalServices, Tile tracker
    /// receiver, then SessionMonitor. Failure preserves accepted prior publication.
    pub fn new(context: Arc<NativeApplicationContext>) -> Result<Arc<Self>, CallbackFailure> {
        let handler = Handler::new_current()?;
        let sys_ui_token = native_framework::native_framework_binder_client::new_binder_token()
            .map_err(CallbackFailure::new)?;
        let owner = Arc::new_cyclic(|weak: &Weak<Self>| Self { context, handler, lock: Monitor::new(),
            weak_self: weak.clone(), sys_ui_token,
            fields: Mutex::new(Fields { displays: BTreeMap::new(), current_user: 0,
                disable_records: Vec::new(), biometric_context: None, udfps_refresh_rate_callback: None }),
            bar: Mutex::new(None), icons_monitor: Monitor::new(), icons: IconMap::new_empty(),
            bar_death: {
                let owner = weak.clone();
                native_framework::native_binder_death::BinderDeathRecipient::new_fallible(move |_| {
                    owner.upgrade().expect("published StatusBar LocalService owner").bar_died()
                })
            }, global_action_listener: Mutex::new(None),
            notification_delegate: Mutex::new(None), activity_task_manager: Mutex::new(None),
            package_manager: Mutex::new(None), activity_manager: Mutex::new(None),
            tile_request_tracker: Mutex::new(None), session_monitor: Mutex::new(None) });
        if native_framework::native_local_services::add_typed_service(
            crate::native_statusbar::internal::NAME, owner.clone()) != 0 {
            return Err(native_framework::native_throwable_sdk::illegal_state_message(
                Some(&"Overriding service registration".to_utf16_vec())));
        }
        owner.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .displays.insert(0, UiState::default());
        let display_manager = owner.context.display_manager()
            .map_err(native_framework::native_display_manager_global::creation_failure)?;
        display_manager.register_display_listener(owner.clone(), &owner.handler)
            .map_err(native_framework::native_display_manager_global::display_query_failure)?;
        #[cfg(native_services_image)]
        let activity_task_manager = ActivityTaskManagerLocalServiceLease::get();
        #[cfg(not(native_services_image))]
        let activity_task_manager = LocalService::get("com.android.server.wm.ActivityTaskManagerInternal");
        *owner.activity_task_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = activity_task_manager;
        *owner.package_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            = LocalService::get("android.content.pm.PackageManagerInternal");
        *owner.activity_manager.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            = ActivityManagerInternal::get();
        let tracker = TileRequestTracker::new(owner.context.clone())?;
        *owner.tile_request_tracker.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(tracker);
        *owner.session_monitor.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            = Some(Arc::new(SessionMonitor::new(owner.context.clone())));
        Ok(owner)
    }
    fn enforce(&self, permission: &str) -> Result<(), CallbackFailure> {
        self.context.enforce_calling_or_self_permission(permission, Some(MESSAGE))
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)
    }
    fn bar(&self) -> Option<Strong<dyn StatusBar>> {
        self.bar.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    pub(crate) fn app_transition_pending(&self, display: i32) -> Result<(), CallbackFailure> {
        if let Some(bar) = self.bar() { ignore_remote(bar.appTransitionPending(display))?; }
        Ok(())
    }
    pub(crate) fn app_transition_cancelled(&self, display: i32) -> Result<(), CallbackFailure> {
        if let Some(bar) = self.bar() { ignore_remote(bar.appTransitionCancelled(display))?; }
        Ok(())
    }
    pub(crate) fn app_transition_starting(&self, display: i32, start_time: i64, duration: i64)
        -> Result<(), CallbackFailure> {
        if let Some(bar) = self.bar() { ignore_remote(bar.appTransitionStarting(display, start_time, duration))?; }
        Ok(())
    }
    pub(crate) fn app_transition_finished(&self, display: i32) -> Result<(), CallbackFailure> {
        self.enforce("android.permission.STATUS_BAR_SERVICE")?;
        if let Some(bar) = self.bar() { ignore_remote(bar.appTransitionFinished(display))?; }
        Ok(())
    }
    fn sessions(&self) -> Result<Arc<SessionMonitor>, CallbackFailure> {
        self.session_monitor.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)
    }
    fn post(&self, callback: impl FnOnce() -> Result<(), CallbackFailure> + Send + 'static)
        -> Result<(), CallbackFailure> {
        match HandlerExecutor::new(&self.handler).execute_fallible(callback) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(HandlerError::CallbackFailed(failure)) => Err(failure),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }
    fn root(&self) -> Arc<Self> {
        self.weak_self.upgrade().expect("same caller LocalServices/Binder service root")
    }
    pub(crate) fn set_notification_delegate(&self, delegate: Arc<dyn NotificationDelegate>) {
        let retired = self.notification_delegate.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(delegate);
        drop(retired);
    }
    pub(crate) fn set_icon_visibility(&self, slot: &str, visible: bool) -> Result<(), CallbackFailure> {
        self.enforce("android.permission.STATUS_BAR")?;
        let _monitor = self.icons_monitor.enter();
        let key = native_framework::native_java_lang_string_sdk::from_chars(Some(&slot.to_utf16_vec()))?;
        let icon = self.icons.get(Some(&key))?;
        let Some(icon) = icon else { return Ok(()); };
        if icon.object().visible() != visible {
            icon.object().set_visible(visible);
            if let Some(bar) = self.bar() { ignore_remote(bar.setIcon(Some(slot.to_utf16_vec()), Some(icon)))?; }
        }
        Ok(())
    }
    pub(crate) fn set_window_state(&self, display: i32, window: i32, state: i32) -> Result<(), CallbackFailure> {
        if let Some(bar) = self.bar() { ignore_remote(bar.setWindowState(display, window, state))?; }
        Ok(())
    }
    pub(crate) fn set_top_app_hides_status_bar(&self, hides: bool) -> Result<(), CallbackFailure> {
        if let Some(bar) = self.bar() { ignore_remote(bar.setTopAppHidesStatusBar(hides))?; }
        Ok(())
    }
    pub(crate) fn set_disable_flags(&self, display: i32, flags: i32, cause: Option<&[u16]>)
        -> Result<(), CallbackFailure> {
        self.enforce("android.permission.STATUS_BAR_SERVICE")?;
        let unknown = flags & !DISABLE_MASK;
        if unknown != 0 {
            let original = native_framework::native_throwable_sdk::runtime_exception_message(None);
            let readout = native_framework::native_throwable_sdk::borrowed_readout(&original)
                .ok_or_else(|| original.clone())?;
            unsafe { native_framework::native_log_output::write_exception_utf16(
                native_framework::native_log_output::SYSTEM, 6,
                &"StatusBarManagerService".to_utf16_vec(),
                &format!("Unknown disable flags: 0x{unknown:x}").to_utf16_vec(),
                readout) }.map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)?;
        }
        let _monitor = self.lock.enter();
        let user = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).current_user;
        self.disable_locked(display, user, flags, &self.sys_ui_token, cause, false)
    }
    pub(crate) fn on_system_bar_attributes_changed(&self, request: &SystemBarAttributesChanged<'_>) -> Result<(), CallbackFailure> {
        // Original LocalService does not enter mLock here. The field guard only
        // protects translated memory, and never spans an outward Binder call.
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = fields.displays.entry(request.display_id).or_default();
            state.appearance = request.appearance;
            let regions = std::mem::replace(&mut state.appearance_regions, request.appearance_regions.clone());
            state.navbar_color_managed_by_ime = request.navbar_color_managed_by_ime;
            state.behavior = request.behavior; state.requested_visible_types = request.requested_visible_types;
            let package = std::mem::replace(&mut state.package_name, request.focused_app.map(<[u16]>::to_vec));
            let letterbox = std::mem::replace(&mut state.letterbox_details, request.letterbox_details.clone());
            (regions, package, letterbox)
        };
        drop(retired);
        if let Some(bar) = self.bar() { ignore_remote(bar.onSystemBarAttributesChanged(request.display_id, request.appearance,
            Some(AppearanceRegions(request.appearance_regions.clone())), request.navbar_color_managed_by_ime,
            request.behavior, request.requested_visible_types, request.focused_app.map(<[u16]>::to_vec),
            Some(Letterboxes(request.letterbox_details.clone()))))?; }
        Ok(())
    }
    pub(crate) fn abort_transient(&self, display: i32, types: i32) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .displays.entry(display).or_default().transient_types &= !types;
        if let Some(bar) = self.bar() { ignore_remote(bar.abortTransient(display, types))?; }
        Ok(())
    }
    pub(crate) fn on_proposed_rotation_changed(&self, rotation: i32, valid: bool) -> Result<(), CallbackFailure> {
        if let Some(bar) = self.bar() { ignore_remote(bar.onProposedRotationChanged(rotation, valid))?; }
        Ok(())
    }
    pub(crate) fn set_ime_window_status(&self, display: i32, token: Option<&SpIBinder>, vis: i32,
        back: i32, show_switcher: bool) -> Result<(), CallbackFailure> {
        self.enforce("android.permission.STATUS_BAR")?;
        let _monitor = self.lock.enter();
        let retired = {
            let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let state = fields.displays.entry(display).or_default();
            state.ime_vis = vis; state.ime_back = back; state.show_ime_switcher = show_switcher;
            std::mem::replace(&mut state.ime_token, token.cloned())
        };
        drop(retired);
        let owner = self.root(); let token = token.cloned();
        self.post(move || { if let Some(bar) = owner.bar() {
            ignore_remote(bar.setImeWindowStatus(display, token, vis, back, show_switcher))?;
        } Ok(()) })
    }
}

impl native_framework::native_display_manager_client::DisplayListener for StatusBarManagerService {
    fn on_display_added(&self, _: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_display_changed(&self, _: i32) -> Result<(), CallbackFailure> { Ok(()) }
    fn on_display_removed(&self, display: i32) -> Result<(), CallbackFailure> {
        let _monitor = self.lock.enter();
        let retired = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .displays.remove(&display);
        drop(retired); Ok(())
    }
}
fn ignore_remote(result: Result<(), CallbackFailure>) -> Result<(), CallbackFailure> {
    match result {
        Ok(()) => Ok(()),
        Err(error) if native_framework::native_binder_death::is_remote_callback_failure(&error) => Ok(()),
        Err(error) => Err(error),
    }
}

/// The original IStatusBarService Stub delegates to this same constructor instance.
pub struct StatusBarServiceBinder(pub Arc<StatusBarManagerService>);
impl Interface for StatusBarServiceBinder {}
impl Drop for StatusBarManagerService {
    fn drop(&mut self) {
        let fields = self.fields.get_mut().unwrap_or_else(std::sync::PoisonError::into_inner);
        for record in &fields.disable_records {
            record.retire();
        }
    }
}
impl IStatusBarService for StatusBarServiceBinder {
    fn disable_public(&self, what: i32, token: Option<&SpIBinder>, package: Option<&[u16]>,
        user: Option<i32>, secondary: bool) -> Result<(), CallFailure> {
        self.0.disable_public(what, token, package, user, secondary).map_err(CallFailure::local)
    }
    fn register_status_bar(&self, callbacks: Option<Strong<dyn StatusBar>>)
        -> Result<Option<native_framework::native_status_bar_icon::register_result::RegisterStatusBarResult>, CallFailure> {
        self.0.register_status_bar(callbacks).map(Some).map_err(CallFailure::local)
    }
    fn set_udfps_refresh_rate_callback(&self, callback: Option<Strong<dyn UdfpsRefreshRateCallback>>)
        -> Result<(), CallFailure> {
        self.0.send_udfps_refresh_rate_callback(callback).map_err(CallFailure::local)
    }
    fn set_biometic_context_listener(&self, listener: Option<Strong<dyn IBiometricContextListener>>)
        -> Result<(), CallFailure> {
        self.0.set_biometic_context_listener(listener).map_err(CallFailure::local)
    }
    fn register_session_listener(&self, flags: i32, listener: Option<SessionListener>) -> Result<(), CallFailure> {
        self.0.sessions().and_then(|sessions| sessions.register(flags, listener)).map_err(CallFailure::local)
    }
    fn unregister_session_listener(&self, flags: i32, listener: Option<SessionListener>) -> Result<(), CallFailure> {
        self.0.sessions().map(|sessions| sessions.unregister(flags, listener)).map_err(CallFailure::local)
    }
    fn on_session_started(&self, kind: i32, id: Option<Arc<InstanceId>>) -> Result<(), CallFailure> {
        self.0.sessions().and_then(|sessions| sessions.notify(kind, id, true)).map_err(CallFailure::local)
    }
    fn on_session_ended(&self, kind: i32, id: Option<Arc<InstanceId>>) -> Result<(), CallFailure> {
        self.0.sessions().and_then(|sessions| sessions.notify(kind, id, false)).map_err(CallFailure::local)
    }
}
