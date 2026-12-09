// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NotificationAssistantService API transport. The Service, Binder, handlers and ranking
//! snapshots remain in Framework; this crate contains only references and APP overrides.
#![allow(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_notification_assistant_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_notification_sdk;
#[cfg(not(native_framework_libcore))]
extern crate native_status_bar_notification_sdk;

use binder::{unstable_api::{new_spibinder, AIBinder}, SpIBinder};
use native_handler_runtime::CallbackFailure;
use native_notification_channel_sdk::{ChannelReference, NotificationChannel};
use crate::native_notification_sdk::{BorrowedBytes, BorrowedUnits};
use native_service_context_client::ServiceContext;
use crate::native_status_bar_notification_sdk::{SbnReference, StatusBarNotification};
use std::ffi::c_void;
use std::sync::Arc;

extern "C" {
    fn native_notification_listener_sdk_request_rebind(
        component: *const native_application_abi::Reference,
    ) -> *mut c_void;
}

/// Requests rebind for this same nullable ComponentName through the original
/// NotificationListenerService static API; no Service or Handler is constructed.
pub fn request_rebind(component: Option<&native_component_name_sdk::ComponentName>)
    -> Result<(), CallbackFailure> {
    let component = component.map_or(std::ptr::null(), |value| value.as_reference());
    let failure = unsafe { native_notification_listener_sdk_request_rebind(component) };
    if failure.is_null() { Ok(()) }
    else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RankingReference {
    pub data: *const c_void,
    pub retain: unsafe extern "C" fn(*const c_void),
    pub release: unsafe extern "C" fn(*const c_void),
    // API: M:android.service.notification.NotificationListenerService.RankingMap#getRanking(String,android.service.notification.NotificationListenerService.Ranking)
    // API: M:android.service.notification.NotificationListenerService.Ranking#getChannel()
    pub channel_for_key: unsafe extern "C" fn(*const c_void, BorrowedUnits, *mut ChannelReference) -> bool,
}
pub struct RankingMap(RankingReference);
unsafe impl Send for RankingMap {}
unsafe impl Sync for RankingMap {}
impl RankingMap {
    unsafe fn retain_borrowed(reference: &RankingReference) -> Self {
        (reference.retain)(reference.data);
        Self(*reference)
    }
    pub fn channel_for_key(&self, key: &[u16]) -> Option<NotificationChannel> {
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe {
            (self.0.channel_for_key)(self.0.data, BorrowedUnits::from(Some(key)), output.as_mut_ptr())
                .then(|| NotificationChannel::from_owned_reference(output.assume_init()))
        }
    }
}
impl Clone for RankingMap {
    fn clone(&self) -> Self { unsafe { Self::retain_borrowed(&self.0) } }
}
impl Drop for RankingMap {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.data); } }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NotificationStats {
    pub seen: bool,
    pub expanded: bool,
    pub direct_replied: bool,
    pub snoozed: bool,
    pub viewed_settings: bool,
    pub interacted: bool,
    pub dismissal_surface: i32,
    pub dismissal_sentiment: i32,
}

/// Callbacks are synchronous borrows; retaining arguments retains their original objects.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ListenerCallbacks {
    pub context: *const c_void,
    pub retain: unsafe extern "C" fn(*const c_void),
    pub release: unsafe extern "C" fn(*const c_void),
    // API: M:android.service.notification.NotificationListenerService#onListenerConnected()
    pub connected: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    // API: M:android.service.notification.NotificationListenerService#onListenerDisconnected()
    pub disconnected: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    // API: M:android.service.notification.NotificationListenerService#onNotificationPosted(android.service.notification.StatusBarNotification,android.service.notification.NotificationListenerService.RankingMap)
    pub posted: unsafe extern "C" fn(*const c_void, *const SbnReference, *const RankingReference) -> *mut c_void,
    // API: M:android.service.notification.NotificationListenerService#onNotificationRemoved(android.service.notification.StatusBarNotification,android.service.notification.NotificationListenerService.RankingMap,android.service.notification.NotificationStats,int)
    pub removed: unsafe extern "C" fn(*const c_void, *const SbnReference, *const RankingReference,
        *const NotificationStats, i32) -> *mut c_void,
    // API: M:android.service.notification.NotificationListenerService#onNotificationRankingUpdate(android.service.notification.NotificationListenerService.RankingMap)
    pub ranking_update: unsafe extern "C" fn(*const c_void, *const RankingReference) -> *mut c_void,
    // API: M:android.service.notification.NotificationAssistantService#onNotificationEnqueued(android.service.notification.StatusBarNotification,android.app.NotificationChannel,android.service.notification.NotificationListenerService.RankingMap)
    pub enqueued: unsafe extern "C" fn(*const c_void, *const SbnReference, *const ChannelReference,
        *const RankingReference) -> *mut c_void,
    // API: M:android.service.notification.NotificationListenerService#onNotificationChannelModified(String,android.os.UserHandle,android.app.NotificationChannel,int)
    pub channel_modified: unsafe extern "C" fn(*const c_void, BorrowedBytes, bool, i32,
        *const ChannelReference, i32) -> *mut c_void,
}
pub trait ListenerServiceCallbacks: Send + Sync + 'static {
    fn on_listener_connected(&self) -> Result<(), CallbackFailure>;
    fn on_listener_disconnected(&self) -> Result<(), CallbackFailure>;
    fn on_notification_posted(&self, sbn: Arc<StatusBarNotification>, ranking: Option<Arc<RankingMap>>)
        -> Result<(), CallbackFailure>;
    fn on_notification_removed(&self, sbn: Arc<StatusBarNotification>, ranking: Option<Arc<RankingMap>>,
        stats: Option<NotificationStats>, reason: i32) -> Result<(), CallbackFailure>;
    fn on_notification_ranking_update(&self, ranking: Option<Arc<RankingMap>>) -> Result<(), CallbackFailure>;
    fn on_notification_enqueued(&self, sbn: Arc<StatusBarNotification>, channel: NotificationChannel,
        ranking: Option<Arc<RankingMap>>) -> Result<(), CallbackFailure>;
    fn on_notification_channel_modified(&self, _package: Option<String>, _user: Option<i32>,
        _channel: Option<NotificationChannel>, _modification: i32) -> Result<(), CallbackFailure> { Ok(()) }
}
struct CallbackContext(Arc<dyn ListenerServiceCallbacks>);
fn callback_table(callbacks: Arc<dyn ListenerServiceCallbacks>) -> ListenerCallbacks {
    ListenerCallbacks {
        context: Arc::into_raw(Arc::new(CallbackContext(callbacks))).cast(),
        retain: retain_callbacks, release: release_callbacks, connected, disconnected, posted,
        removed, ranking_update, enqueued, channel_modified,
    }
}
// API: M:android.content.ContextWrapper#attachBaseContext(android.content.Context)
unsafe extern "C" fn retain_callbacks(context: *const c_void) {
    Arc::increment_strong_count(context.cast::<CallbackContext>());
}
// API: M:android.content.ContextWrapper#attachBaseContext(android.content.Context)
unsafe extern "C" fn release_callbacks(context: *const c_void) {
    drop(Arc::from_raw(context.cast::<CallbackContext>()));
}
fn transfer(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
unsafe fn ranking(reference: *const RankingReference) -> Option<Arc<RankingMap>> {
    reference.as_ref().map(|reference| Arc::new(RankingMap::retain_borrowed(reference)))
}
// API: M:android.service.notification.NotificationListenerService#onListenerConnected()
unsafe extern "C" fn connected(context: *const c_void) -> *mut c_void {
    transfer((*context.cast::<CallbackContext>()).0.on_listener_connected())
}
// API: M:android.service.notification.NotificationListenerService#onListenerDisconnected()
unsafe extern "C" fn disconnected(context: *const c_void) -> *mut c_void {
    transfer((*context.cast::<CallbackContext>()).0.on_listener_disconnected())
}
// API: M:android.service.notification.NotificationListenerService#onNotificationPosted(android.service.notification.StatusBarNotification,android.service.notification.NotificationListenerService.RankingMap)
unsafe extern "C" fn posted(context: *const c_void, sbn: *const SbnReference,
    map: *const RankingReference) -> *mut c_void {
    transfer((*context.cast::<CallbackContext>()).0.on_notification_posted(
        Arc::new(StatusBarNotification::retain_borrowed(&*sbn)), ranking(map)))
}
// API: M:android.service.notification.NotificationListenerService#onNotificationRemoved(android.service.notification.StatusBarNotification,android.service.notification.NotificationListenerService.RankingMap,android.service.notification.NotificationStats,int)
unsafe extern "C" fn removed(context: *const c_void, sbn: *const SbnReference,
    map: *const RankingReference, stats: *const NotificationStats, reason: i32) -> *mut c_void {
    transfer((*context.cast::<CallbackContext>()).0.on_notification_removed(
        Arc::new(StatusBarNotification::retain_borrowed(&*sbn)), ranking(map), stats.as_ref().copied(), reason))
}
// API: M:android.service.notification.NotificationListenerService#onNotificationRankingUpdate(android.service.notification.NotificationListenerService.RankingMap)
unsafe extern "C" fn ranking_update(context: *const c_void, map: *const RankingReference) -> *mut c_void {
    transfer((*context.cast::<CallbackContext>()).0.on_notification_ranking_update(ranking(map)))
}
// API: M:android.service.notification.NotificationAssistantService#onNotificationEnqueued(android.service.notification.StatusBarNotification,android.app.NotificationChannel,android.service.notification.NotificationListenerService.RankingMap)
unsafe extern "C" fn enqueued(context: *const c_void, sbn: *const SbnReference,
    channel: *const ChannelReference, map: *const RankingReference) -> *mut c_void {
    transfer((*context.cast::<CallbackContext>()).0.on_notification_enqueued(
        Arc::new(StatusBarNotification::retain_borrowed(&*sbn)),
        NotificationChannel::retain_borrowed(&*channel), ranking(map)))
}
// API: M:android.service.notification.NotificationListenerService#onNotificationChannelModified(String,android.os.UserHandle,android.app.NotificationChannel,int)
unsafe extern "C" fn channel_modified(context: *const c_void, package: BorrowedBytes,
    user_present: bool, user: i32, channel: *const ChannelReference, modification: i32) -> *mut c_void {
    transfer((*context.cast::<CallbackContext>()).0.on_notification_channel_modified(package.owned(),
        user_present.then_some(user), channel.as_ref().map(|reference|
            NotificationChannel::retain_borrowed(reference)), modification))
}

/// APP's Adjustment argument; original encoding and manager transaction stay in Framework.
pub struct Adjustment {
    pub package_name: String,
    pub key: Vec<u16>,
    pub signal_keys: Option<Vec<String>>,
    pub explanation: Option<Vec<u16>>,
    pub user_id: i32,
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AdjustmentView {
    pub package_name: BorrowedBytes,
    pub key: BorrowedUnits,
    pub signals_present: bool,
    pub signal_keys: *const BorrowedBytes,
    pub signal_keys_len: usize,
    pub explanation: BorrowedUnits,
    pub user_id: i32,
}
/// The actual APP component class-name is read synchronously after the original bound
/// check and Service.mBase.getOpPackageName. Framework combines and assigns the issuer.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct AdjustmentInput {
    pub value: AdjustmentView,
    pub class_context: *mut c_void,
    pub class_name: unsafe extern "C" fn(*mut c_void, *mut BorrowedBytes) -> *mut c_void,
}
struct Issuer<F> { expression: Option<F>, value: Option<String> }
// API: M:android.service.notification.NotificationAssistantService#adjustNotification(android.service.notification.Adjustment)
unsafe extern "C" fn issuer<F: FnOnce() -> Result<String, CallbackFailure>>(
    context: *mut c_void, output: *mut BorrowedBytes) -> *mut c_void {
    let slot = &mut *context.cast::<Issuer<F>>();
    match slot.expression.take().expect("synchronous original issuer expression")() {
        Ok(value) => { slot.value = Some(value); *output = BorrowedBytes::from(slot.value.as_deref());
            std::ptr::null_mut() }
        Err(error) => error.into_owned_handle(),
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct AssistantReference {
    pub data: *const c_void,
    pub retain: unsafe extern "C" fn(*const c_void),
    pub release: unsafe extern "C" fn(*const c_void),
    // API: M:android.content.ContextWrapper#attachBaseContext(android.content.Context)
    pub attach: unsafe extern "C" fn(*const c_void, *const ServiceContext, *const ListenerCallbacks) -> *mut c_void,
    // API: M:android.service.notification.NotificationAssistantService#onBind(android.content.Intent)
    pub bind: unsafe extern "C" fn(*const c_void, *mut *mut AIBinder) -> *mut c_void,
    // API: M:android.app.Service#onDestroy()
    pub destroy: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    // API: M:android.service.notification.NotificationAssistantService#adjustNotification(android.service.notification.Adjustment)
    pub adjust: unsafe extern "C" fn(*const c_void, *const AdjustmentInput) -> *mut c_void,
}
pub struct NotificationAssistantEndpoint(AssistantReference);
impl Default for NotificationAssistantEndpoint {
    fn default() -> Self { Self::new() }
}
unsafe impl Send for NotificationAssistantEndpoint {}
unsafe impl Sync for NotificationAssistantEndpoint {}
fn result(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
impl NotificationAssistantEndpoint {
    pub fn new() -> Self { Self(unsafe { native_notification_assistant_sdk_new() }) }
    pub fn attach_base_context(&self, context: &ServiceContext, callbacks: Arc<dyn ListenerServiceCallbacks>)
        -> Result<(), CallbackFailure> {
        let callbacks = callback_table(callbacks);
        let failure = unsafe { (self.0.attach)(self.0.data, context, &callbacks) };
        unsafe { (callbacks.release)(callbacks.context); }
        result(failure)
    }
    pub fn on_bind(&self) -> Result<SpIBinder, CallbackFailure> {
        let mut binder = std::ptr::null_mut();
        result(unsafe { (self.0.bind)(self.0.data, &mut binder) })?;
        Ok(unsafe { new_spibinder(binder) }.expect("nonnull original Assistant wrapper"))
    }
    pub fn on_destroy(&self) -> Result<(), CallbackFailure> {
        result(unsafe { (self.0.destroy)(self.0.data) })
    }
    pub fn adjust_notification<F: FnOnce() -> Result<String, CallbackFailure>>(&self, adjustment: Adjustment,
        component_class_name: F) -> Result<(), CallbackFailure> {
        let signal_keys: Vec<BorrowedBytes> = adjustment.signal_keys.as_ref().map(|keys|
            keys.iter().map(|key| BorrowedBytes::from(Some(key))).collect()).unwrap_or_default();
        let mut slot = Issuer { expression: Some(component_class_name), value: None };
        let input = AdjustmentInput {
            value: AdjustmentView {
                package_name: BorrowedBytes::from(Some(&adjustment.package_name)),
                key: BorrowedUnits::from(Some(&adjustment.key)),
                signals_present: adjustment.signal_keys.is_some(),
                signal_keys: signal_keys.as_ptr(), signal_keys_len: signal_keys.len(),
                explanation: BorrowedUnits::from(adjustment.explanation.as_deref()), user_id: adjustment.user_id,
            },
            class_context: (&mut slot as *mut Issuer<F>).cast(), class_name: issuer::<F>,
        };
        result(unsafe { (self.0.adjust)(self.0.data, &input) })
    }
}
impl Clone for NotificationAssistantEndpoint {
    fn clone(&self) -> Self { unsafe { (self.0.retain)(self.0.data); } Self(self.0) }
}
impl Drop for NotificationAssistantEndpoint {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.data); } }
}
extern "C" {
    // API: C:android.service.notification.NotificationAssistantService#<init>()
    fn native_notification_assistant_sdk_new() -> AssistantReference;
}

/// Same original registerAsSystemService result, bound to this actual Listener instance.
#[repr(C)]
pub struct SystemListenerReference {
    pub object: native_application_abi::Reference,
    // API: M:android.service.notification.NotificationListenerService#unregisterAsSystemService()
    pub unregister: unsafe extern "C" fn(*const c_void) -> *mut c_void,
    // API: M:android.service.notification.NotificationListenerService#getActiveNotifications()
    pub active: unsafe extern "C" fn(*const c_void, *mut c_void,
        unsafe extern "C" fn(*mut c_void, *const SbnReference) -> *mut c_void) -> *mut c_void,
    // API: M:android.service.notification.NotificationListenerService#getCurrentRanking()
    pub ranking: unsafe extern "C" fn(*const c_void, *mut RankingReference) -> bool,
}

pub struct SystemListener(SystemListenerReference);

impl SystemListener {
    /// Original registerAsSystemService on the actual SystemUI context and MAIN.
    pub fn register(
        context: &native_application_abi::Context,
        source: &native_application_abi::SourceBinding,
        component: &native_component_name_sdk::ComponentName,
        user: i32,
        callbacks: Arc<dyn ListenerServiceCallbacks>,
    ) -> Result<Self, CallbackFailure> {
        let callbacks = callback_table(callbacks);
        let mut output = std::mem::MaybeUninit::uninit();
        let failure = unsafe { native_notification_listener_sdk_register_system(
            context, source, component.as_reference(), user, &callbacks, output.as_mut_ptr()) };
        unsafe { (callbacks.release)(callbacks.context); }
        result(failure)?;
        Ok(Self(unsafe { output.assume_init() }))
    }

    pub fn get_active_notifications(&self) -> Result<Vec<Arc<StatusBarNotification>>, CallbackFailure> {
        let mut rows: Vec<Arc<StatusBarNotification>> = Vec::new();
        // API: M:android.service.notification.NotificationListenerService#getActiveNotifications()
        unsafe extern "C" fn receive(output: *mut c_void, sbn: *const SbnReference) -> *mut c_void {
            let rows = &mut *output.cast::<Vec<Arc<StatusBarNotification>>>();
            rows.push(Arc::new(StatusBarNotification::retain_borrowed(&*sbn)));
            std::ptr::null_mut()
        }
        result(unsafe { (self.0.active)(self.0.object.as_ptr(), (&mut rows as *mut Vec<_>).cast(), receive) })?;
        Ok(rows)
    }

    pub fn current_ranking(&self) -> Option<Arc<RankingMap>> {
        let mut output = std::mem::MaybeUninit::uninit();
        unsafe { (self.0.ranking)(self.0.object.as_ptr(), output.as_mut_ptr())
            .then(|| Arc::new(RankingMap(output.assume_init()))) }
    }

    pub fn unregister(&self) -> Result<(), CallbackFailure> {
        result(unsafe { (self.0.unregister)(self.0.object.as_ptr()) })
    }
}

extern "C" {
    fn native_notification_listener_sdk_register_system(
        context: *const native_application_abi::Context,
        source: *const native_application_abi::SourceBinding,
        component: *const native_application_abi::Reference,
        user: i32,
        callbacks: *const ListenerCallbacks,
        output: *mut SystemListenerReference,
    ) -> *mut c_void;
}
