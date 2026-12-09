// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Framework NotificationAssistantService instance and public API projection.
//! No Listener state, Binder class, Handler dispatch or ranking implementation is copied.
#![allow(missing_docs)]
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_notification_listener_client::{ListenerServiceCallbacks, NativeNotificationRankingUpdate, NotificationListenerServiceEndpoint};
use binder::{unstable_api::{AIBinder, AsNative}, SpIBinder};
use native_handler_runtime::{CallbackFailure, Handler, Looper};
use crate::native_notification_assistant_sdk::{AdjustmentInput, AssistantReference, ListenerCallbacks,
    NotificationStats, RankingReference, SystemListenerReference};
use native_notification_channel_sdk::{ChannelReference, NotificationChannel};
use crate::native_notification_sdk::{BorrowedBytes, BorrowedUnits};
use native_notification_value_aidl::aidl::android::app::nativenotification::{
    NativeAdjustmentValue::NativeAdjustmentValue, NativeNotificationStatsValue::NativeNotificationStatsValue};
use native_service_context_client::ServiceContext;
use crate::native_status_bar_notification_sdk::StatusBarNotification;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

struct Callbacks(ListenerCallbacks);
unsafe impl Send for Callbacks {}
unsafe impl Sync for Callbacks {}
impl Drop for Callbacks {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.context); } }
}
fn result(failure: *mut c_void) -> Result<(), CallbackFailure> {
    if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
}
fn transfer(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Original static Listener request, independent of any Assistant/Service instance.
/// # Safety
/// `component` is null or a borrowed canonical ComponentName Reference retained
/// for this call. A non-null result transfers one original owned failure.
// API: M:android.service.notification.NotificationListenerService#requestRebind(android.content.ComponentName)
#[no_mangle]
pub unsafe extern "C" fn native_notification_listener_sdk_request_rebind(
    component: *const native_application_abi::Reference,
) -> *mut c_void {
    transfer(crate::native_notification_manager_client::request_rebind(component.as_ref()))
}
// API: M:android.service.notification.NotificationListenerService.RankingMap#getRanking(String,android.service.notification.NotificationListenerService.Ranking)
unsafe extern "C" fn retain_ranking(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<NativeNotificationRankingUpdate>());
}
// API: M:android.service.notification.NotificationListenerService.RankingMap#getRanking(String,android.service.notification.NotificationListenerService.Ranking)
unsafe extern "C" fn release_ranking(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<NativeNotificationRankingUpdate>()));
}
// API: M:android.service.notification.NotificationListenerService.RankingMap#getRanking(String,android.service.notification.NotificationListenerService.Ranking), M:android.service.notification.NotificationListenerService.Ranking#getChannel()
unsafe extern "C" fn channel_for_key(data: *const c_void, key: BorrowedUnits,
    output: *mut ChannelReference) -> bool {
    let key = if key.length == 0 { &[] } else { std::slice::from_raw_parts(key.data, key.length) };
    match (*data.cast::<NativeNotificationRankingUpdate>()).channel_for_key(key) {
        Some(channel) => { let reference = *channel.as_reference();
            (reference.retain)(reference.data); *output = reference; true }
        None => false,
    }
}
/// This table borrows the exact message's original Arc; its lifetime covers the callback.
fn ranking(map: &Option<Arc<NativeNotificationRankingUpdate>>) -> Option<RankingReference> {
    map.as_ref().map(|map| RankingReference { data: Arc::as_ptr(map).cast(),
        retain: retain_ranking, release: release_ranking, channel_for_key })
}
fn ranking_pointer(map: &Option<RankingReference>) -> *const RankingReference {
    map.as_ref().map_or(std::ptr::null(), |map| map)
}
impl ListenerServiceCallbacks for Callbacks {
    fn on_listener_connected(&self) -> Result<(), CallbackFailure> {
        result(unsafe { (self.0.connected)(self.0.context) })
    }
    fn on_listener_disconnected(&self) -> Result<(), CallbackFailure> {
        result(unsafe { (self.0.disconnected)(self.0.context) })
    }
    fn on_notification_posted(&self, sbn: Arc<StatusBarNotification>,
        map: Option<Arc<NativeNotificationRankingUpdate>>) -> Result<(), CallbackFailure> {
        let map = ranking(&map);
        result(unsafe { (self.0.posted)(self.0.context, sbn.as_reference(), ranking_pointer(&map)) })
    }
    fn on_notification_removed(&self, sbn: Arc<StatusBarNotification>,
        map: Option<Arc<NativeNotificationRankingUpdate>>, stats: Option<NativeNotificationStatsValue>,
        reason: i32) -> Result<(), CallbackFailure> {
        let map = ranking(&map);
        let stats = stats.map(|value| NotificationStats { seen: value.seen, expanded: value.expanded,
            direct_replied: value.directReplied, snoozed: value.snoozed, viewed_settings: value.viewedSettings,
            interacted: value.interacted, dismissal_surface: value.dismissalSurface,
            dismissal_sentiment: value.dismissalSentiment });
        result(unsafe { (self.0.removed)(self.0.context, sbn.as_reference(), ranking_pointer(&map),
            stats.as_ref().map_or(std::ptr::null(), |stats| stats), reason) })
    }
    fn on_notification_ranking_update(&self, map: Option<Arc<NativeNotificationRankingUpdate>>)
        -> Result<(), CallbackFailure> {
        let map = ranking(&map);
        result(unsafe { (self.0.ranking_update)(self.0.context, ranking_pointer(&map)) })
    }
    fn on_notification_enqueued(&self, sbn: Arc<StatusBarNotification>, channel: NotificationChannel,
        map: Option<Arc<NativeNotificationRankingUpdate>>) -> Result<(), CallbackFailure> {
        let map = ranking(&map);
        result(unsafe { (self.0.enqueued)(self.0.context, sbn.as_reference(), channel.as_reference(),
            ranking_pointer(&map)) })
    }
    fn on_notification_channel_modified(&self, package: Option<String>, user: Option<i32>,
        channel: Option<NotificationChannel>, modification: i32) -> Result<(), CallbackFailure> {
        result(unsafe { (self.0.channel_modified)(self.0.context, BorrowedBytes::from(package.as_deref()),
            user.is_some(), user.unwrap_or(0), channel.as_ref().map_or(std::ptr::null(), |value|
                value.as_reference()), modification) })
    }
}

/// ContextWrapper.mBase and the original attach-time Handler fields. Partial attach keeps
/// preceding assignments, just as ContextWrapper -> Listener -> Assistant attach does.
#[derive(Default)]
struct Attached {
    context: Option<ServiceContext>,
    listener_handler: Option<Handler>,
    endpoint: Option<Arc<NotificationListenerServiceEndpoint>>,
}
struct Assistant { attached: Mutex<Attached> }
impl Assistant {
    fn endpoint(&self) -> Result<Arc<NotificationListenerServiceEndpoint>, CallbackFailure> {
        self.attached.lock().unwrap_or_else(|error| error.into_inner()).endpoint.clone()
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other,
                "NotificationAssistantService invoked before attachBaseContext")))
    }
}
// API: C:android.service.notification.NotificationAssistantService#<init>()
unsafe extern "C" fn retain(data: *const c_void) { Arc::increment_strong_count(data.cast::<Assistant>()); }
// API: C:android.service.notification.NotificationAssistantService#<init>()
unsafe extern "C" fn release(data: *const c_void) { drop(Arc::from_raw(data.cast::<Assistant>())); }
// API: M:android.content.ContextWrapper#attachBaseContext(android.content.Context)
unsafe extern "C" fn attach(data: *const c_void, context: *const ServiceContext,
    callbacks: *const ListenerCallbacks) -> *mut c_void {
    let assistant = &*data.cast::<Assistant>();
    transfer((|| {
        let mut attached = assistant.attached.lock().unwrap_or_else(|error| error.into_inner());
        if attached.context.is_some() {
            return Err(native_throwable_sdk::illegal_state_message(Some(
                &"Base context already set".to_utf16_vec())));
        }
        // ContextWrapper.attachBaseContext assigns mBase before either Handler constructor.
        attached.context = Some((*context).clone());
        let listener_handler = Looper::main_handler().ok_or_else(||
            native_throwable_sdk::null_pointer_message(Some(
                &"looper must not be null".to_utf16_vec())))?;
        attached.listener_handler = Some(listener_handler.clone());
        let assistant_handler = Looper::main_handler().ok_or_else(||
            native_throwable_sdk::null_pointer_message(Some(
                &"looper must not be null".to_utf16_vec())))?;
        let callbacks = *callbacks;
        (callbacks.retain)(callbacks.context);
        attached.endpoint = Some(Arc::new(NotificationListenerServiceEndpoint::new(
            listener_handler, assistant_handler, (*context).clone(), Arc::new(Callbacks(callbacks)))));
        Ok(())
    })())
}
// API: M:android.service.notification.NotificationAssistantService#onBind(android.content.Intent)
unsafe extern "C" fn bind(data: *const c_void, output: *mut *mut AIBinder) -> *mut c_void {
    transfer((|| {
        let endpoint = (*data.cast::<Assistant>()).endpoint()?;
        let mut binder: SpIBinder = endpoint.on_bind();
        *output = binder.as_native_mut();
        AIBinder_incStrong(*output);
        Ok(())
    })())
}
// API: M:android.app.Service#onDestroy()
unsafe extern "C" fn destroy(data: *const c_void) -> *mut c_void {
    let endpoint = (*data.cast::<Assistant>()).attached.lock()
        .unwrap_or_else(|error| error.into_inner()).endpoint.clone();
    transfer(endpoint.map_or(Ok(()), |endpoint| endpoint.on_destroy()))
}
// API: M:android.service.notification.NotificationAssistantService#adjustNotification(android.service.notification.Adjustment)
unsafe extern "C" fn adjust(data: *const c_void, input: *const AdjustmentInput) -> *mut c_void {
    transfer((|| {
        let endpoint = (*data.cast::<Assistant>()).endpoint()?;
        let input = &*input;
        endpoint.adjust_notification(|| {
            let value = &input.value;
            let signal_keys = if value.signals_present {
                let keys = if value.signal_keys_len == 0 { &[] } else {
                    std::slice::from_raw_parts(value.signal_keys, value.signal_keys_len)
                };
                Some(keys.iter().map(|key| key.owned()).collect())
            } else { None };
            Ok(NativeAdjustmentValue { packageName: value.package_name.owned().expect("Adjustment package"),
                keyUtf16: value.key.owned().expect("Adjustment key"), signalKeys: signal_keys,
                explanationUtf16: value.explanation.owned(), userId: value.user_id, issuer: None })
        }, || {
            // NAS.java512–514: this Service.getOpPackageName delegates to its own mBase,
            // not the Application's separately attached base, even if packages match.
            // This closure is invoked only after Endpoint's original isBound check.
            let context = (*data.cast::<Assistant>()).attached.lock()
                .unwrap_or_else(|error| error.into_inner()).context.clone()
                .expect("original attached Service base Context");
            let service_context = &*context.reference.as_ptr()
                .cast::<crate::native_context_impl::NativeApplicationContext>();
            let package = service_context.op_package_name()
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            let mut value = BorrowedBytes::from(None);
            result((input.class_name)(input.class_context, &mut value))?;
            let class_name = value.owned().expect("original actual APP component class-name");
            Ok(format!("{package}/{class_name}"))
        })
    })())
}
extern "C" { fn AIBinder_incStrong(binder: *mut AIBinder); }
/// Original no-argument NotificationAssistantService constructor; no APP owner body is linked.
// API: C:android.service.notification.NotificationAssistantService#<init>()
#[cfg(target_os = "android")]
#[no_mangle]
pub extern "C" fn native_notification_assistant_sdk_new() -> AssistantReference {
    AssistantReference { data: Arc::into_raw(Arc::new(Assistant { attached: Mutex::new(Attached::default()) })).cast(),
        retain, release, attach, bind, destroy, adjust }
}

struct SystemRegistration {
    endpoint: NotificationListenerServiceEndpoint,
    token: SpIBinder,
    user: i32,
    registered: Mutex<bool>,
}

impl SystemRegistration {
    fn unregister(&self) -> Result<(), CallbackFailure> {
        let mut registered = self.registered.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !*registered { return Ok(()) }
        self.endpoint.manager()?.unregister_listener(&self.token, self.user)?;
        self.endpoint.retire_system_registration();
        *registered = false;
        Ok(())
    }
}

impl Drop for SystemRegistration {
    fn drop(&mut self) {
        if let Err(error) = self.unregister() {
            crate::native_log_output::warning(crate::native_log_output::MAIN, "NotificationListenerService",
                &format!("Unable to unregister system notification listener: {error}"));
        }
    }
}

// API: M:android.service.notification.NotificationListenerService#registerAsSystemService(android.content.Context,android.content.ComponentName,int)
unsafe extern "C" fn retain_system(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<SystemRegistration>());
}
// API: M:android.service.notification.NotificationListenerService#registerAsSystemService(android.content.Context,android.content.ComponentName,int)
unsafe extern "C" fn release_system(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<SystemRegistration>()));
}
// API: M:android.service.notification.NotificationListenerService#unregisterAsSystemService()
unsafe extern "C" fn unregister_system(data: *const c_void) -> *mut c_void {
    transfer((*data.cast::<SystemRegistration>()).unregister())
}
// API: M:android.service.notification.NotificationListenerService#getCurrentRanking()
unsafe extern "C" fn current_system_ranking(data: *const c_void, output: *mut RankingReference) -> bool {
    let current = (*data.cast::<SystemRegistration>()).endpoint.current_ranking();
    let Some(ranking) = ranking(&current) else { return false };
    (ranking.retain)(ranking.data);
    output.write(ranking);
    true
}
// API: M:android.service.notification.NotificationListenerService#getActiveNotifications()
unsafe extern "C" fn system_active_notifications(
    data: *const c_void,
    output: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const crate::native_status_bar_notification_sdk::SbnReference) -> *mut c_void,
) -> *mut c_void {
    transfer((|| {
        let registration = &*data.cast::<SystemRegistration>();
        if !registration.endpoint.is_connected() { return Ok(()) }
        let snapshots = registration.endpoint.manager()?.active_notifications(&registration.token, None, 0);
        let snapshots = match snapshots {
            Ok(snapshots) => snapshots.unwrap_or_default(),
            Err(error) if native_binder_death::is_remote_callback_failure(&error) => {
                crate::native_log_output::warning(crate::native_log_output::MAIN, "NotificationListenerService",
                    &format!("Unable to contact notification manager: {error}"));
                return Ok(());
            }
            Err(error) => return Err(error),
        };
        for entry in snapshots {
            let reference = crate::native_status_bar_notification::sdk_reference(entry.received_notification()?);
            let value = result(receive(output, &reference));
            (reference.release)(reference.data);
            value?;
        }
        Ok(())
    })())
}

/// Original direct listener registration on the caller's real SystemUI application Context.
/// # Safety
/// The attached Context, component and source are live same-cohort borrows. The tables
/// refer to resident code, and output is writable for one system listener reference.
// API: M:android.service.notification.NotificationListenerService#registerAsSystemService(android.content.Context,android.content.ComponentName,int)
#[no_mangle]
pub unsafe extern "C" fn native_notification_listener_sdk_register_system(
    context: *const native_application_abi::Context,
    source: *const native_application_abi::SourceBinding,
    component: *const native_application_abi::Reference,
    user: i32,
    callbacks: *const ListenerCallbacks,
    output: *mut SystemListenerReference,
) -> *mut c_void {
    transfer((|| {
        let _application = (*source).rooted().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let component = crate::native_intent::component_reference::ComponentReference::
            from_borrowed_reference(&*component)?.as_utf16_component()?;
        let main = Looper::main_handler().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let callbacks = *callbacks;
        (callbacks.retain)(callbacks.context);
        let endpoint = NotificationListenerServiceEndpoint::new_system(main, (*context).clone(),
            (*source).clone(), Arc::new(Callbacks(callbacks)));
        let token = endpoint.on_bind();
        endpoint.manager()?.register_listener(token.clone(), component, user)?;
        let owner = Arc::new(SystemRegistration { endpoint, token, user, registered: Mutex::new(true) });
        output.write(SystemListenerReference {
            object: unsafe { native_application_abi::Reference::from_raw_parts( Arc::into_raw(owner).cast(),
                retain_system, release_system ) },
            unregister: unregister_system, active: system_active_notifications,
            ranking: current_system_ranking,
        });
        Ok(())
    })())
}
