// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NotificationManagerService.NotificationListeners, including its requested-filter policy and
//! ManagedServices binding list. NotificationAssistants injects the same ManagedServiceInfo as
//! a guest; the two original approval/service authorities remain distinct.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{ExceptionCode, SpIBinder, Status, Strong};
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_intent::{Intent, Utf16ComponentName};
use native_framework::native_notification_channel::NotificationChannel;
use crate::native_managed_services::{
    approvals::{ApprovalLevel, ApprovalState},
    BindingOwner, Config, ContextFields, ManagedServiceInfo, PolicyReadError, ServiceList,
    UserProfiles, XmlHooks,
};
use native_framework::native_notification_listener_client::{INotificationListener, NativeNotificationRankingUpdate};
use native_framework::native_notification_manager_client::ActiveNotification;
use native_framework::native_status_bar_notification::StatusBarNotification;
use native_framework::native_xml::{Event, PullReader, TypedElement};
use parking_lot::ReentrantMutex;
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use crate::notification_manager_service::notification_record::NotificationRecord;
use crate::notification_manager_service::{adjustment_ingress::AdjustmentRecords, notification_lists::NotificationLists};
use crate::notification_manager_service::sbn_holder::StatusBarNotificationHolder;

mod ids {
    include!(concat!(
        env!("OUT_DIR"),
        "/notification_listener_resource_ids.rs"
    ));
}

pub type ServiceInfo = ManagedServiceInfo<dyn INotificationListener>;

/// Construction can fail both at inherited Context/Handler setup and at the subclass's
/// original UserManager static mode query. Retain the latter's DeadSystem/remote classification
/// and producer Status rather than flattening it into a diagnostic String.
#[derive(Debug)]
pub enum ListenerInitError {
    Inherited(Status),
    HeadlessMode(native_framework::native_user_manager::ModeError),
}
impl std::fmt::Display for ListenerInitError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Inherited(status) => {
                write!(out, "NotificationListeners inherited init: {status}")
            }
            Self::HeadlessMode(kind) => {
                write!(out, "NotificationListeners headless mode: {kind:?}")
            }
        }
    }
}
impl std::error::Error for ListenerInitError {}

/// The NMS outer instance's existing mNotificationList, URI grants and listener-hints effects.
/// The callback is invoked under the exact mNotificationLock that NMS supplied to this owner.
/// It must generate a typed RankingUpdate from the real list, then perform URI grant in that
/// order; an unavailable non-empty Ranking producer is an error, never an empty replacement.
pub(in crate::notification_manager_service) trait ListenerEffects: Send + Sync {
    fn prepare_connected_locked(
        &self,
        info: &ServiceInfo,
    ) -> Result<NativeNotificationRankingUpdate, CallbackFailure>;
    /// Original updateUriPermissions(false), removeDisabledHints and conditional hint/effect
    /// updates in that order. URI grant helper owns its original catch(Exception) internally.
    fn on_removed_locked(&self, info: &ServiceInfo);
    /// Original lockdown gate precedes SBN and service-list evaluation.
    fn is_in_lockdown_locked(&self, user: i32) -> Result<bool, CallbackFailure>;
    /// Visibility/type/profile authority remains NMS, over the live Record and ServiceInfo.
    fn is_visible_locked(
        &self,
        record: &Arc<Mutex<NotificationRecord>>,
        info: &ServiceInfo,
    ) -> Result<bool, CallbackFailure>;
    fn make_ranking_update_locked(
        &self,
        info: &ServiceInfo,
    ) -> Result<NativeNotificationRankingUpdate, CallbackFailure>;
    /// Original updateUriPermissions followed by PMI.grantImplicitAccess, before trim/queue.
    fn grant_posted_access_locked(
        &self,
        record: &Arc<Mutex<NotificationRecord>>,
        old: Option<&Arc<Mutex<NotificationRecord>>>,
        info: &ServiceInfo,
    ) -> Result<(), CallbackFailure>;
    fn is_assistant_token_valid_locked(&self, token: &SpIBinder) -> bool;
    /// Channel changes use the original interaction filter, independently of Record ranking.
    fn is_channel_interaction_visible(&self, info: &ServiceInfo, user: i32) -> bool;
    /// Original BackgroundThread Handler, retaining the same Info, Channel and NMS instance
    /// until delivery. This callback must not use the NMS WorkerHandler/main queue.
    fn post_channel_changed(&self, info: Arc<ServiceInfo>, package: String, user: i32,
        channel: Arc<Mutex<NotificationChannel>>, modification: i32)
        -> Result<(), CallbackFailure>;
    /// NMS's existing WorkerHandler/main Looper, FIFO and original Handler.post quit behavior.
    fn post_listener_call(
        &self,
        call: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>,
    ) -> Result<(), CallbackFailure>;
    /// Scheduled after every removed-listener callback, even with no listeners.
    fn post_removed_uri_revoke(
        &self,
        record: Arc<Mutex<NotificationRecord>>,
    ) -> Result<(), CallbackFailure>;
    /// CompatChanges is sampled inside the asynchronous removal Runnable, not at preparation.
    fn remap_removed_reason_at_delivery(
        &self,
        uid: i32,
        reason: i32,
    ) -> Result<i32, CallbackFailure>;
}

/// NMS's call-scoped TrimCache. The original first full/light clone is reused by listener
/// identity during one posted preparation, but never retained across notifications.
pub(in crate::notification_manager_service) struct TrimCache {
    source: Arc<Mutex<StatusBarNotification>>,
    full: Option<Arc<StatusBarNotification>>,
    light: Option<Arc<StatusBarNotification>>,
}

/// One original `prepareNotifyPostedLocked` Runnable, kept in the returned list until its
/// caller chooses the Handler posting shape. The first-post tracker uses one enclosing post;
/// StrongAuth exit posts each Runnable separately.
pub(in crate::notification_manager_service) type ListenerCall = Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>;
impl TrimCache {
    pub(in crate::notification_manager_service) fn new(source: Arc<Mutex<StatusBarNotification>>) -> Self {
        Self {
            source,
            full: None,
            light: None,
        }
    }
    pub(in crate::notification_manager_service) fn for_listener(&mut self, light: bool) -> Arc<StatusBarNotification> {
        let cached = if light {
            &mut self.light
        } else {
            &mut self.full
        };
        cached
            .get_or_insert_with(|| {
                let source = self
                    .source
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                Arc::new(if light {
                    source.clone_light()
                } else {
                    source.clone_full()
                })
            })
            .clone()
    }
}

#[derive(Clone)]
struct VersionedPackage {
    package: Vec<u16>,
    version: i32,
}
#[derive(Clone)]
pub struct ListenerFilter {
    types: i32,
    disallowed: Vec<VersionedPackage>,
}
impl Default for ListenerFilter {
    fn default() -> Self {
        Self {
            types: 15,
            disallowed: Vec::new(),
        }
    }
}
impl ListenerFilter {
    pub fn allows_type(&self, kind: i32) -> bool {
        self.types & kind != 0
    }
    pub fn allows_package(&self, package: &[u16], uid: i32) -> bool {
        !self
            .disallowed
            .iter()
            .any(|value| value.package == package && value.version == uid)
    }
}
struct FilterEntry {
    component: Option<Utf16ComponentName>,
    user: i32,
    filter: ListenerFilter,
}
struct Locked {
    services: ServiceList<dyn INotificationListener>,
    /// Original mLightTrimListeners uses ManagedServiceInfo identity, not Binder/component.
    light_trim: Vec<Arc<ServiceInfo>>,
}

pub struct NotificationListeners {
    inherited: ContextFields,
    approvals: ApprovalState,
    locked: Mutex<Locked>,
    requested: Mutex<Vec<FilterEntry>>,
    /// This is NMS.mNotificationLock, shared with NotificationAssistants and NMS records.
    monitor: Arc<ReentrantMutex<()>>,
    effects: Arc<dyn ListenerEffects>,
    headless_system_user: bool,
}

impl NotificationListeners {
    /// The original subclass cleans filters after the inherited rebind check.
    pub(in crate::notification_manager_service) fn on_package_changed(self: &Arc<Self>, package: &[u16], uid: i32)
        -> Result<(), CallbackFailure> {
        BindingOwner::on_package_changed(self, package, uid)?;
        for entry in self.requested.lock().unwrap_or_else(|error| error.into_inner()).iter_mut().rev() {
            entry.filter.disallowed.retain(|denied| denied.package != package || denied.version != uid);
        }
        Ok(())
    }

    /// SystemUI's original system listener registration on this ManagedServices list.
    pub(in crate::notification_manager_service) fn register_system_service(self: &Arc<Self>, service: Strong<dyn INotificationListener>,
        component: Utf16ComponentName, user: i32, uid: i32) -> binder::Result<()> {
        let owner = Arc::downgrade(self);
        let info = {
            let _monitor = self.monitor.lock();
            self.with_services(|services| services.register_system_locked(
                service, component, user, uid, move |info| {
                    if let Some(owner) = owner.upgrade() {
                        owner.remove_dead_service(&info.service.as_binder(), info.user_id);
                    }
                })).map_err(Status::from)?
        };
        if let Some(info) = info { self.on_service_added(&info)?; }
        Ok(())
    }

    /// getActiveNotificationsFromListener's token, visibility and trim on original NMS records.
    pub(in crate::notification_manager_service) fn active_notifications(&self, lists: &NotificationLists, token: &SpIBinder,
        keys: Option<&[Option<Vec<u16>>]>, trim: i32)
        -> Result<Vec<Arc<ActiveNotification>>, CallbackFailure> {
        let _monitor = self.monitor.lock();
        let info = self.with_services(|services| {
            services.services().iter().find(|info| info.service.as_binder() == *token).cloned()
        }).ok_or_else(|| native_framework::native_binder_death::failure::status_to_callback_failure(
            Status::new_exception_str(ExceptionCode::SECURITY,
                Some("Disallowed call from unknown notification listener"))))?;
        let count = keys.map_or_else(|| lists.posted_len_locked(), |keys| keys.len());
        let mut rows = Vec::new();
        rows.try_reserve_exact(count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        for index in 0..count {
            let record = match keys {
                Some(keys) => keys[index].as_deref().and_then(|key| lists.posted_by_key_locked(key)),
                None => lists.posted_at_locked(index),
            };
            let Some(record) = record else { continue };
            if !self.effects.is_visible_locked(&record, &info)? { continue; }
            let sbn = record.lock().unwrap_or_else(std::sync::PoisonError::into_inner).sbn.clone();
            let row = if trim == 0 {
                sbn
            } else {
                let light = sbn.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone_light();
                Arc::new(Mutex::new(light))
            };
            rows.push(Arc::new(ActiveNotification::new(row)));
        }
        Ok(rows)
    }
    /// Original isListenerPackage reads actual bound ManagedServiceInfo, not policy approvals.
    pub(in crate::notification_manager_service) fn is_listener_package(&self, package: &str) -> bool {
        let _monitor = self.monitor.lock();
        self.locked.lock().unwrap_or_else(|e| e.into_inner()).services.services().iter()
            .any(|info| info.component.package_utf16().iter().copied().eq(package.encode_utf16()))
    }
    /// Original channel-change entry snapshots the actual bound service list. Nullable
    /// channels return before inspecting services; each eligible service gets a separate
    /// BackgroundThread Runnable, and its mutable Channel is serialized only at delivery.
    pub(in crate::notification_manager_service) fn notify_notification_channel_changed(&self, package: &str, user: i32,
        channel: Option<Arc<Mutex<NotificationChannel>>>, modification: i32)
        -> Result<(), CallbackFailure> {
        let Some(channel) = channel else { return Ok(()); };
        let services = {
            let _monitor = self.monitor.lock();
            self.locked.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
                .services.services().to_vec()
        };
        for info in services {
            let calling_user = native_framework::native_user_handle::get_user_id(
                native_framework::native_binder_process::calling_uid() as i32);
            if !self.enabled_and_user_matches(&info, calling_user)? {
                continue;
            }
            let calling_user = native_framework::native_user_handle::get_user_id(
                native_framework::native_binder_process::calling_uid() as i32);
            if !self.effects.is_channel_interaction_visible(&info, calling_user) {
                continue;
            }
            self.effects.post_channel_changed(info, package.to_owned(), user,
                channel.clone(), modification)?;
        }
        Ok(())
    }

    /// Original synchronous preparation under NMS.mNotificationLock. No Binder callback is
    /// made on this posting/Ranking thread. A caught Java Exception logs and returns the
    /// already prepared prefix; an Error or opaque failure does not return a Runnable list.
    pub(in crate::notification_manager_service) fn prepare_notify_posted_locked(
        &self,
        record: &Arc<Mutex<NotificationRecord>>,
        old: Option<&Arc<Mutex<NotificationRecord>>>,
        notify_all_listeners: bool,
    ) -> Result<Vec<ListenerCall>, CallbackFailure> {
        const P: i32 = 28;
        const REASON_USER_STOPPED: i32 = 6;
        let _monitor = self.monitor.lock();
        let user = record
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .sbn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .user_id;
        if self.effects.is_in_lockdown_locked(user)? {
            return Ok(Vec::new());
        }
        let source = record
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .sbn
            .clone();
        let old_source = old.map(|old| {
            old.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .sbn
                .clone()
        });
        let mut trim = TrimCache::new(source);
        let services: Vec<_> = self
            .locked
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .services
            .services()
            .to_vec();
        let mut prepared: Vec<ListenerCall> = Vec::new();
        let preparation = (|| {
            for info in services {
                let visible = self.effects.is_visible_locked(record, &info)?;
                let old_visible = old
                    .map(|old| self.effects.is_visible_locked(old, &info))
                    .transpose()?
                    .unwrap_or(false);
                if !visible && !old_visible {
                    continue;
                }
                let hidden = record
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .hidden;
                if hidden && info.target_sdk < P {
                    continue;
                }
                if !notify_all_listeners && info.target_sdk >= P {
                    continue;
                }
                let update = self.effects.make_ranking_update_locked(&info)?;
                if old_visible && !visible {
                    let old_source = old_source.as_ref().expect("visible old record has an SBN");
                    let clone = Arc::new(
                        old_source
                            .lock()
                            .unwrap_or_else(|poisoned| poisoned.into_inner())
                            .clone_light(),
                    );
                    let effects = self.effects.clone();
                    prepared.push(Box::new(move || {
                        send_removed(&*effects, &info, clone, update, None, REASON_USER_STOPPED)
                    }));
                    continue;
                }
                self.effects
                    .grant_posted_access_locked(record, old, &info)?;
                let trimmed = trim.for_listener(self.on_notification_posted_trim(&info) == 1);
                prepared.push(Box::new(move || send_posted(&info, trimmed, update)));
            }
            Ok::<(), CallbackFailure>(())
        })();
        match preparation {
            Ok(()) => Ok(prepared),
            Err(error) => {
                log_caught_preparation_exception(error, &trim.source)?;
                Ok(prepared)
            }
        }
    }

    /// `notifyPostedLocked` is a separate caller: after preparation it posts each returned
    /// Runnable individually on the one NMS Handler. The first-post tracker instead receives
    /// the list above and posts one enclosing Runnable with finish/log afterward.
    pub(in crate::notification_manager_service) fn notify_posted_locked(
        &self,
        record: &Arc<Mutex<NotificationRecord>>,
        old: Option<&Arc<Mutex<NotificationRecord>>>,
        notify_all_listeners: bool,
    ) -> Result<(), CallbackFailure> {
        for call in self.prepare_notify_posted_locked(record, old, notify_all_listeners)? {
            self.effects.post_listener_call(call)?;
        }
        Ok(())
    }

    /// Original removed path: one light SBN clone shared by callbacks; each service's Ranking
    /// is captured under the lock, while Binder, CompatChanges and Holder construction occur
    /// later on NMS.mHandler. The URI revoke Runnable is queued strictly after all callbacks.
    pub(in crate::notification_manager_service) fn notify_removed_locked(
        &self,
        record: &Arc<Mutex<NotificationRecord>>,
        reason: i32,
        stats_record: Option<Arc<Mutex<NotificationRecord>>>,
    ) -> Result<(), CallbackFailure> {
        const P: i32 = 28;
        const REASON_PACKAGE_SUSPENDED: i32 = 14;
        let _monitor = self.monitor.lock();
        let (user, hidden, source) = {
            let record = record
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let user = record
                .sbn
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .user_id;
            (user, record.hidden, record.sbn.clone())
        };
        if self.effects.is_in_lockdown_locked(user)? {
            return Ok(());
        }
        let light = Arc::new(
            source
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone_light(),
        );
        let services: Vec<_> = self
            .locked
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .services
            .services()
            .to_vec();
        for info in services {
            if !self.effects.is_visible_locked(record, &info)? {
                continue;
            }
            if hidden && reason != REASON_PACKAGE_SUSPENDED && info.target_sdk < P {
                continue;
            }
            if reason == REASON_PACKAGE_SUSPENDED && info.target_sdk >= P {
                continue;
            }
            let delivered_stats = if self
                .effects
                .is_assistant_token_valid_locked(&info.service.as_binder())
            {
                stats_record.clone()
            } else {
                None
            };
            let update = self.effects.make_ranking_update_locked(&info)?;
            let light = light.clone();
            let effects = self.effects.clone();
            self.effects.post_listener_call(Box::new(move || {
                send_removed(&*effects, &info, light, update, delivered_stats, reason)
            }))?;
        }
        self.effects.post_removed_uri_revoke(record.clone())
    }
    pub(in crate::notification_manager_service) fn notify_ranking_update_locked(&self)
        -> Result<(), CallbackFailure> {
        let services = self.locked.lock().unwrap_or_else(|error| error.into_inner())
            .services.services().to_vec();
        for info in services {
            if !info.is_enabled_for_current_profiles() {
                continue;
            }
            let user = native_framework::native_activity_manager_framework_client::current_user_id()
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
            if !self.effects.is_channel_interaction_visible(&info, user) {
                continue;
            }
            let update = self.effects.make_ranking_update_locked(&info)?;
            self.effects.post_listener_call(Box::new(move ||
                info.service.on_notification_ranking_update(&update)
                    .or_else(|status| original_listener_remote_catch("ranking update", &info, status))))?;
        }
        Ok(())
    }

    pub(in crate::notification_manager_service) fn new(
        context: native_framework::native_context_impl::NativeApplicationContext,
        notification_lock: Arc<ReentrantMutex<()>>,
        profiles: Arc<UserProfiles>,
        package_manager: Option<native_framework::native_package_client::NativePackageClient>,
        activity_thread: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>,
        effects: Arc<dyn ListenerEffects>,
    ) -> Result<Arc<Self>, ListenerInitError> {
        // Java evaluates the four-argument constructor's this(..., staticMode()) argument
        // before entering the delegated constructor and its ManagedServices super call.
        let headless_system_user = native_framework::native_user_manager::is_headless_system_user_mode()
            .map_err(ListenerInitError::HeadlessMode)?;
        let inherited = ContextFields::new(
            context,
            profiles,
            package_manager,
            Config {
                tag: "NotificationListeners",
                caption: "notification listener",
                service_interface: "android.service.notification.NotificationListenerService",
                secure_setting: Some("enabled_notification_listeners"),
                secondary_setting: None,
                xml_tag: "enabled_listeners",
                bind_permission: "android.permission.BIND_NOTIFICATION_LISTENER_SERVICE",
                settings_action: "android.settings.ACTION_NOTIFICATION_LISTENER_SETTINGS",
                client_label: ids::NOTIFICATION_LISTENER_BINDING_LABEL,
            },
            activity_thread,
        )
        .map_err(ListenerInitError::Inherited)?;
        Ok(Arc::new(Self {
            inherited,
            approvals: ApprovalState::new(ApprovalLevel::Component),
            locked: Mutex::new(Locked {
                services: ServiceList::new("NotificationListeners"),
                light_trim: Vec::new(),
            }),
            requested: Mutex::new(Vec::new()),
            monitor: notification_lock,
            effects,
            headless_system_user,
        }))
    }

    pub fn approvals(&self) -> &ApprovalState {
        &self.approvals
    }

    /// Original config_defaultListenerAccessPackages is often empty but is still read at NMS's
    /// loadDefaultApprovedServices position. No package query is invented for an empty item.
    pub fn load_defaults_from_config(&self) -> binder::Result<()> {
        const DEFAULT_QUERY_FLAGS: i32 = 0x0004_0000 | 0x0008_0000;
        let config = self
            .inherited
            .context
            .context_string_classified(ids::CONFIG_DEFAULTLISTENERACCESSPACKAGES)
            .map_err(|error| {
                match error.original {
                    Some(original) => Status::from(binder::StatusCode::UNKNOWN_ERROR)
                        .with_local_exception(original),
                    None => Status::new_service_specific_error_str(0, Some(&error.message)),
                }
            })?;
        for package in config.split(':').filter(|part| !part.is_empty()) {
            if self.headless_system_user {
                // Headless requires Package MATCH_ANY_USER, not the ordinary Context query.
                return Err(Status::new_exception_str(ExceptionCode::UNSUPPORTED_OPERATION,
                    Some("NotificationListeners headless MATCH_ANY_USER Package query is unavailable")));
            }
            let units: Vec<u16> = package.to_utf16_vec();
            for component in self.inherited.query_package_for_services_with_extra_flags(
                Some(&units), DEFAULT_QUERY_FLAGS, 0,
            )? {
                self.approvals.add_default(&component.flatten_utf16());
            }
        }
        Ok(())
    }

    pub fn read_policy_xml<R: PullReader>(
        self: &Arc<Self>,
        root: &R::Element,
        parser: &mut R,
        restore_user: Option<i32>,
        allowed: Option<&dyn Fn(&[u16], i32, Option<&str>) -> Result<bool, PolicyReadError>>,
    ) -> Result<(), PolicyReadError> {
        self.inherited.read_xml(
            root,
            parser,
            &self.approvals,
            restore_user,
            allowed,
            &PolicyHooks(self),
        )
    }

    /// NMS owns the surrounding AtomicFile and save runnable. The Settings reflection is
    /// performed after each primary listing's end tag, while mApproved is still held.
    pub fn write_policy_xml(
        &self,
        out: &mut native_framework::native_xml::serializer::ResolvedSerializer<'_>,
        settings: &NativeSettingsIntClient,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        out.start_tag("enabled_listeners")?;
        out.attribute_int("version", 4)?;
        self.approvals.write_defaults(out, false)?;
        self.approvals.write_listings(
            out,
            None,
            |_, _| Ok(()),
            |user, primary, approved| {
                if primary {
                    let value = String::from_utf16(approved)?;
                    let _ = settings.secure_put_string_for_user(
                        "enabled_notification_listeners",
                        Some(&value),
                        user,
                    )?;
                }
                Ok(())
            },
        )?;
        out.start_tag("request_listeners")?;
        let filters = self.requested.lock().unwrap_or_else(|e| e.into_inner());
        for entry in filters.iter() {
            out.start_tag("listener")?;
            let component = entry.component.as_ref().ok_or_else(|| {
                Status::new_exception_str(
                    ExceptionCode::NULL_POINTER,
                    Some("requested listener component is null"),
                )
            })?;
            out.attribute_utf16("component", &component.flatten_utf16())?;
            out.attribute_int("user", entry.user)?;
            out.start_tag("allowed")?;
            out.attribute_int("types", entry.filter.types)?;
            out.end_tag("allowed")?;
            for denied in &entry.filter.disallowed {
                if denied.package.is_empty() {
                    continue;
                }
                out.start_tag("disallowed")?;
                out.attribute_utf16("pkg", &denied.package)?;
                out.attribute_int("uid", denied.version)?;
                out.end_tag("disallowed")?;
            }
            out.end_tag("listener")?;
        }
        drop(filters);
        out.end_tag("request_listeners")?;
        out.end_tag("enabled_listeners")
    }

    /// Inherited migrateToXml reads the actual Secure holder for every UserManager.getUsers
    /// entry, preserving null/empty and without rebinding or reflecting back to Settings.
    pub fn migrate_to_xml(
        &self,
        settings: &NativeSettingsIntClient,
    ) -> Result<(), CallbackFailure> {
        let manager = self
            .inherited
            .user_manager
            .as_ref()
            .ok_or_else(|| failure("UserManager is null"))?;
        for user in manager.users().map_err(CallbackFailure::new)? {
            let value =
                settings.secure_string_for_user("enabled_notification_listeners", user.id)?;
            let units = value.map(|value| value.to_utf16_vec());
            self.approvals
                .add_approved_list(units.as_deref(), user.id, true, None);
        }
        Ok(())
    }

    pub fn rebind_services(
        self: &Arc<Self>,
        force: bool,
        user: i32,
    ) -> Result<(), CallbackFailure> {
        BindingOwner::rebind_services(self, force, user)
    }

    /// Original NotificationListeners override: inherited approval/user-set mutation and
    /// rebind complete before this subclass broadcasts the changed listener access. The
    /// caller owns its existing Binder identity boundary; this method does not clear it.
    pub fn set_package_or_component_enabled(
        self: &Arc<Self>,
        value: &[u16],
        user: i32,
        primary: bool,
        enabled: bool,
        user_set: bool,
    ) -> Result<(), CallbackFailure> {
        native_framework::native_log_output::info(native_framework::native_log_output::SYSTEM, "NotificationListeners",
            &format!("{} notification listener {} (userSet: {})",
                if enabled { " Allowing" } else { "Disallowing" },
                String::from_utf16_lossy(value), user_set));
        self.approvals
            .set_package_or_component_enabled(value, user, primary, enabled, user_set);
        self.rebind_services(false, user)?;
        let mut intent = Intent::with_action(
            "android.app.action.NOTIFICATION_LISTENER_ENABLED_CHANGED");
        intent.add_flags(0x4000_0000); // Intent.FLAG_RECEIVER_REGISTERED_ONLY.
        self.inherited.context.send_broadcast_as_user(intent, user, None)
    }
    pub fn on_boot_phase_apps_can_start(&self) { /* inherited ManagedServices hook is empty */
    }

    /// The guest's original Assistant-created Arc, connection, uid and death callback are
    /// retained. This operation links the same death recipient again, just like Java.
    pub fn register_guest_service(&self, guest: Arc<ServiceInfo>) -> binder::Result<()> {
        let info = {
            let _monitor = self.monitor.lock();
            self.locked
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .services
                .register_guest_locked(guest)
                .map_err(Status::from)?
        };
        if let Some(info) = info {
            self.on_service_added(&info)?;
        }
        Ok(())
    }

    /// System unregister and Assistant guest removal use the same original list.
    pub fn unregister_service(&self, binder: &SpIBinder, user: i32) {
        let removed = self.remove_service_impl(binder, user);
        if let Some((info, false)) = removed {
            if let Some(connection) = &info.connection {
                let _ = BindingOwner::unbind_locked(self, connection, &info.component, user);
            }
        }
    }

    /// Binder death removes records only; Context's ServiceConnection handles rebinding.
    fn remove_service_impl(
        &self,
        binder: &SpIBinder,
        user: i32,
    ) -> Option<(Arc<ServiceInfo>, bool)> {
        let _monitor = self.monitor.lock();
        let indices: Vec<usize> = self
            .locked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .services
            .services()
            .iter()
            .enumerate()
            .filter_map(|(index, info)| {
                (info.user_id == user && info.service.as_binder() == *binder).then_some(index)
            })
            .collect();
        let mut removed = None;
        for index in indices.into_iter().rev() {
            let guest = {
                let locked = self.locked.lock().unwrap_or_else(|e| e.into_inner());
                let info = &locked.services.services()[index];
                locked.services.is_guest(info)
            };
            let info = self.remove_at_locked(index);
            removed = Some((info, guest));
        }
        removed
    }

    pub fn get_filter(&self, component: &Utf16ComponentName, user: i32) -> Option<ListenerFilter> {
        self.requested
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|entry| entry.component.as_ref() == Some(component) && entry.user == user)
            .map(|entry| entry.filter.clone())
    }

    pub fn on_notification_posted_trim(&self, info: &Arc<ServiceInfo>) -> i32 {
        let state = self.locked.lock().unwrap_or_else(|e| e.into_inner());
        if state
            .light_trim
            .iter()
            .any(|current| Arc::ptr_eq(current, info))
        {
            1
        } else {
            0
        }
    }

    /// ManagedServiceInfo.enabledAndUserMatches. The retained Info asks its *creating*
    /// ManagedServices for enabled-components, so an Assistant guest never borrows Listener
    /// approvals. The managed/clone cross-profile DPMS branch needs its original Context
    /// producer and remains exceptional only when that branch is actually reached.
    pub(in crate::notification_manager_service) fn enabled_and_user_matches(
        &self,
        info: &ServiceInfo,
        notification_user: i32,
    ) -> Result<bool, CallbackFailure> {
        const USER_ALL: i32 = -1;
        const LOLLIPOP: i32 = 21;
        if !info.is_enabled_for_current_profiles() {
            return Ok(false);
        }
        if info.user_id == USER_ALL
            || info.is_system
            || notification_user == USER_ALL
            || notification_user == info.user_id
        {
            return Ok(true);
        }
        if info.target_sdk < LOLLIPOP
            || !self
                .inherited
                .user_profiles
                .is_current_profile(notification_user)
        {
            return Ok(false);
        }
        if !self
            .inherited
            .user_profiles
            .is_profile_user(notification_user)
        {
            return Ok(true);
        }
        Err(native_framework::native_binder_death::failure::status_to_callback_failure(
            Status::new_exception_str(
                ExceptionCode::UNSUPPORTED_OPERATION,
                Some("managed/clone notification profile DPMS permission is not paired"),
            ),
        ))
    }

    fn read_requested_listeners<R: PullReader>(
        self: &Arc<Self>,
        reader: &mut R,
    ) -> Result<(), PolicyReadError> {
        // XmlUtils.nextElementWithin visits only direct children of the supplied outer depth.
        // Keep that depth on the same parser rather than treating a nested listener as a peer.
        let mut outer_depth = 0usize;
        loop {
            match reader
                .next_event()
                .map_err(PolicyReadError::Io)?
            {
                Event::EndDocument => break,
                Event::End { name, .. } if outer_depth == 0 && name == "request_listeners" => break,
                Event::End { .. } if outer_depth > 0 => outer_depth -= 1,
                Event::Start(element) if outer_depth == 0 && element.name() == "listener" => {
                    let user = element
                        .strict_integer("user")
                        .map_err(|error| PolicyReadError::Xml(error.to_string()))?;
                    let component = element
                        .read_utf16("component")
                        .map_err(PolicyReadError::Value)?
                        .and_then(|name| Utf16ComponentName::unflatten_utf16(&name));
                    let mut filter = ListenerFilter::default();
                    let mut inner_depth = 0usize;
                    let mut at_end_document = false;
                    loop {
                        match reader
                            .next_event()
                            .map_err(PolicyReadError::Io)?
                        {
                            Event::EndDocument => {
                                at_end_document = true;
                                break;
                            }
                            Event::End { name, .. } if inner_depth == 0 && name == "listener" => {
                                break
                            }
                            Event::End { .. } if inner_depth > 0 => inner_depth -= 1,
                            Event::Start(child) => {
                                if inner_depth == 0 {
                                    if child.name() == "allowed" {
                                        filter.types =
                                            child.strict_integer("types").map_err(|error| {
                                                PolicyReadError::Xml(error.to_string())
                                            })?;
                                    } else if child.name() == "disallowed" {
                                        let package = child
                                            .read_utf16("pkg")
                                            .map_err(PolicyReadError::Value)?;
                                        // Original readIntAttribute(uid) runs even for an empty
                                        // package, before TextUtils.isEmpty decides insertion.
                                        let version =
                                            child.strict_integer("uid").map_err(|error| {
                                                PolicyReadError::Xml(error.to_string())
                                            })?;
                                        if let Some(package) =
                                            package.filter(|value| !value.is_empty())
                                        {
                                            if !filter.disallowed.iter().any(|entry| {
                                                entry.package == package && entry.version == version
                                            }) {
                                                filter
                                                    .disallowed
                                                    .push(VersionedPackage { package, version });
                                            }
                                        }
                                    }
                                }
                                inner_depth += 1;
                            }
                            _ => {}
                        }
                    }
                    let mut requested = self.requested.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(previous) = requested
                        .iter_mut()
                        .find(|entry| entry.component == component && entry.user == user)
                    {
                        previous.filter = filter;
                    } else {
                        requested.push(FilterEntry {
                            component,
                            user,
                            filter,
                        });
                    }
                    if at_end_document {
                        break;
                    }
                }
                Event::Start(_) => outer_depth += 1,
                _ => {}
            }
        }
        Ok(())
    }

    fn ensure_filter(&self, info: &native_framework::native_package_client::ServiceComponent, user: i32) {
        let component = Utf16ComponentName::from_utf16(
            info.packageName.to_utf16_vec(),
            info.className.to_utf16_vec(),
        );
        let mut requested = self.requested.lock().unwrap_or_else(|e| e.into_inner());
        let position = requested
            .iter()
            .position(|entry| entry.component.as_ref() == Some(&component) && entry.user == user);
        if let Some(default) = info
            .metadata
            .iter()
            .find(|value| value.name == "android.service.notification.default_filter_types")
        {
            if position.is_none() {
                requested.push(FilterEntry {
                    component: Some(component.clone()),
                    user,
                    filter: ListenerFilter {
                        types: parse_types(&meta_string(default)),
                        disallowed: Vec::new(),
                    },
                });
            }
        }
        if let Some(disabled) = info
            .metadata
            .iter()
            .find(|value| value.name == "android.service.notification.disabled_filter_types")
        {
            let never = parse_types(&meta_string(disabled));
            if never != 0 {
                let position = requested.iter().position(|entry| {
                    entry.component.as_ref() == Some(&component) && entry.user == user
                });
                if let Some(position) = position {
                    requested[position].filter.types &= !never;
                } else {
                    requested.push(FilterEntry {
                        component: Some(component),
                        user,
                        filter: ListenerFilter {
                            types: 15 & !never,
                            disallowed: Vec::new(),
                        },
                    });
                }
            }
        }
    }
}

impl BindingOwner for NotificationListeners {
    type Interface = dyn INotificationListener;
    fn fields(&self) -> &ContextFields {
        &self.inherited
    }
    fn approvals(&self) -> &ApprovalState {
        &self.approvals
    }
    fn monitor(&self) -> &ReentrantMutex<()> {
        &self.monitor
    }
    fn with_services<R>(&self, f: impl FnOnce(&mut ServiceList<Self::Interface>) -> R) -> R {
        f(&mut self
            .locked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .services)
    }
    fn remove_at_locked(&self, index: usize) -> Arc<ServiceInfo> {
        let info = self.with_services(|services| services.remove_at_locked(index));
        self.effects.on_removed_locked(&info);
        self.locked
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .light_trim
            .retain(|current| !Arc::ptr_eq(current, &info));
        info
    }
    fn remove_dead_service(&self, binder: &SpIBinder, user: i32) {
        let _ = self.remove_service_impl(binder, user);
    }
    fn on_service_added(&self, info: &Arc<ServiceInfo>) -> binder::Result<()> {
        let update = {
            let _notification_lock = self.monitor.lock();
            self.effects
                .prepare_connected_locked(info)
                .map_err(native_framework::native_binder_death::failure::callback_failure_to_status)?
        };
        match info.service.on_listener_connected(&update) {
            Ok(()) => Ok(()),
            Err(status) if native_framework::native_binder_death::is_remote_aidl_exception_status(&status) => Ok(()),
            Err(status) => Err(status),
        }
    }
    fn get_bind_flags(&self) -> u64 {
        0x0500_0101
    }
    fn ensure_filters(
        &self,
        info: &native_framework::native_package_client::ServiceComponent,
        user: i32,
    ) -> binder::Result<()> {
        self.ensure_filter(info, user);
        Ok(())
    }
}

struct PolicyHooks<'a>(&'a Arc<NotificationListeners>);
impl<E: TypedElement> XmlHooks<E> for PolicyHooks<'_> {
    fn required_permission(&self) -> Option<&str> {
        None
    }
    fn read_extra_attributes(&self, _: &E, _: i32) -> Result<(), PolicyReadError> {
        Ok(())
    }
    fn read_extra_tag<R: PullReader<Element = E>>(
        &self,
        element: &E,
        reader: &mut R,
    ) -> Result<(), PolicyReadError> {
        if element.name() == "request_listeners" {
            self.0.read_requested_listeners(reader)?;
        }
        Ok(())
    }
    fn add_approved_list(
        &self,
        approvals: &ApprovalState,
        approved: Option<&[u16]>,
        user: i32,
        primary: bool,
        user_set: Option<&[u16]>,
    ) {
        approvals.add_approved_list(approved, user, primary, user_set);
    }
    fn load_defaults_from_config(&self) -> Result<(), PolicyReadError> {
        self.0
            .load_defaults_from_config()
            .map_err(|status| PolicyReadError::Runtime(
                native_framework::native_binder_death::failure::status_to_callback_failure(status)))
    }
    fn upgrade_user_set(&self) -> Result<(), PolicyReadError> {
        Ok(())
    }
    fn rebind_services(&self, force: bool, user: i32) -> Result<(), PolicyReadError> {
        self.0
            .rebind_services(force, user)
            .map_err(PolicyReadError::Runtime)
    }
}

fn parse_types(value: &str) -> i32 {
    value
        .split('|')
        .filter(|value| !value.is_empty())
        .fold(0, |types, value| {
            types
                | match value.to_ascii_uppercase().as_str() {
                    "ONGOING" => 8,
                    "CONVERSATIONS" => 1,
                    "SILENT" => 4,
                    "ALERTING" => 2,
                    _ => value.parse::<i32>().unwrap_or(0),
                }
        })
}
fn meta_string(value: &native_framework::native_package_client::ServiceMetaData) -> String {
    match value.kind {
        0 => value.text.clone(),
        1 => (value.bits != 0).to_string(),
        2 | 4 => value.bits.to_string(),
        3 => f32::from_bits(value.bits as u32).to_string(),
        _ => value.text.clone(),
    }
}
fn failure(message: &str) -> CallbackFailure {
    CallbackFailure::new(Status::new_exception_str(
        ExceptionCode::NULL_POINTER,
        Some(message),
    ))
}
fn send_posted(
    info: &ServiceInfo,
    sbn: Arc<StatusBarNotification>,
    ranking: NativeNotificationRankingUpdate,
) -> Result<(), CallbackFailure> {
    // The Holder is created only when this NMS Handler Runnable runs, not at preparation time.
    let holder = StatusBarNotificationHolder::new(sbn).into_binder();
    let holder_binder = holder.as_binder();
    match info
        .service
        .on_notification_posted(&holder_binder, &ranking)
    {
        Ok(()) => Ok(()),
        Err(status) => original_listener_remote_catch("posted", info, status),
    }
}

fn send_removed(
    effects: &dyn ListenerEffects,
    info: &ServiceInfo,
    sbn: Arc<StatusBarNotification>,
    ranking: NativeNotificationRankingUpdate,
    stats_record: Option<Arc<Mutex<NotificationRecord>>>,
    reason: i32,
) -> Result<(), CallbackFailure> {
    // Original notifyRemoved allocates its one-shot Holder before CompatChanges is queried.
    let holder = StatusBarNotificationHolder::new(sbn).into_binder();
    let holder_binder = holder.as_binder();
    let reason = effects.remap_removed_reason_at_delivery(info.uid, reason)?;
    // The Java Runnable holds the same mutable NotificationStats object and parcels it only
    // when the callback runs. Read the retained Record's Stats now, not at preparation time.
    let stats = stats_record.as_ref().map(|record| {
        record.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
            .notification_stats.native_value()
    });
    match info
        .service
        .on_notification_removed(&holder_binder, &ranking, stats.as_ref(), reason)
    {
        Ok(()) => Ok(()),
        Err(status) => original_listener_remote_catch("removed", info, status),
    }
}

/// Channel modification has its own original Slog.e catch; unlike posted/removed callbacks,
/// a dead remote is not promoted to a wtf. Non-RemoteException failures still escape.
pub(in crate::notification_manager_service) fn channel_changed_remote_catch(info: &ServiceInfo, status: Status)
    -> Result<(), CallbackFailure> {
    if !native_framework::native_binder_death::is_remote_aidl_exception_status(&status) {
        return Err(native_framework::native_binder_death::failure::status_to_callback_failure(status));
    }
    let failure = native_framework::native_binder_death::failure::status_to_callback_failure(status);
    let Some(original) = failure.uncaught() else { return Err(failure); };
    let _lease = OriginalFailureLease {
        payload: original.error.payload,
        destroy: original.error.destroy.expect("original remote exception release"),
    };
    let readout = original.readout;
    if readout.context.is_null() || readout.operations.print_stack.is_none() {
        // A Status description alone is not the caught Throwable's printer.
        return Err(failure);
    }
    let mut message: Vec<u16> = "unable to notify listener (channel changed): ".to_utf16_vec();
    message.extend(info.log_description_utf16());
    unsafe {
        native_framework::native_log_output::write_exception_utf16(native_framework::native_log_output::SYSTEM, 6,
            &"NotificationService".to_utf16_vec(), &message, readout)
    }.map_err(|error| CallbackFailure::new(native_framework::native_log_wtf::LogPrintFailure::from(error)))?;
    Ok(())
}

fn original_listener_remote_catch(
    callback: &str,
    info: &ServiceInfo,
    status: Status,
) -> Result<(), CallbackFailure> {
    if !native_framework::native_binder_death::is_remote_aidl_exception_status(&status) {
        return Err(native_framework::native_binder_death::failure::status_to_callback_failure(
            status,
        ));
    }
    let message = format!(
        "unable to notify listener ({callback}): {}: {status}",
        String::from_utf16_lossy(&info.component.flatten_utf16())
    );
    if status.raw_transaction_error() == binder::StatusCode::DEAD_OBJECT as i32 {
        native_framework::native_log_wtf::wtf(
            native_framework::native_log_wtf::SYSTEM,
            "NotificationService",
            &message,
            None,
        );
    } else {
        native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "NotificationService", &message);
    }
    Ok(())
}

// Keep the original exception alive through Slog.e's synchronous Throwable rendering, including
// the path where the log writer itself throws. The borrowed readout never outlives this lease.
struct OriginalFailureLease {
    payload: *mut c_void,
    destroy: unsafe extern "C" fn(*mut c_void),
}

impl Drop for OriginalFailureLease {
    fn drop(&mut self) {
        unsafe { (self.destroy)(self.payload) };
    }
}

fn log_caught_preparation_exception(
    error: CallbackFailure,
    source: &Arc<Mutex<StatusBarNotification>>,
) -> Result<(), CallbackFailure> {
    let Some(original) = error.uncaught() else {
        return Err(error);
    };
    let _lease = OriginalFailureLease {
        payload: original.error.payload,
        destroy: original
            .error
            .destroy
            .expect("original exception lease release"),
    };
    let readout = original.readout;
    // A checked Exception and bare Throwable have no distinct flag in this producer. Do not
    // infer catch membership from the displayed class name or synthesize a new stack.
    if readout.context.is_null()
        || !readout.operations.runtime_exception
        || readout.operations.java_error
        || readout.operations.thread_death
        || original.thread_death
    {
        return Err(error);
    }
    let mut message = "Could not notify listeners for "
        .to_utf16_vec();
    message.extend_from_slice(
        source
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .key(),
    );
    unsafe {
        native_framework::native_log_output::write_exception_utf16(
            native_framework::native_log_output::SYSTEM,
            6,
            &"NotificationService".to_utf16_vec(),
            &message,
            readout,
        )
    }
    .map_err(|failure| CallbackFailure::new(native_framework::native_log_wtf::LogPrintFailure::from(failure)))?;
    Ok(())
}
