// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Calls from the original NotificationListeners and NotificationAssistants inner classes back
//! into their one NotificationManagerService outer instance. This adapter owns no notification,
//! ranking, URI-permission or Handler state; those remain on that same outer instance.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::SpIBinder;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_handler_runtime::{HandlerError, HandlerExecutor};
use native_framework::native_intent::Utf16ComponentName;
use native_framework::native_notification_listener_client::{NativeNotificationRankingUpdate, NativeRankingFields};
use std::sync::{Arc, Mutex, Weak};

use crate::notification_manager_service::notification_assistants::{AssistantCallbacks, ServiceInfo};
use crate::notification_manager_service::notification_listeners::ListenerEffects;
use crate::notification_manager_service::notification_record::NotificationRecord;
use crate::notification_manager_service::service::NotificationManagerServiceProduction;

fn missing_producer(name: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, name))
}

// setDefaultAssistantForUser can currently produce only Owner failures. Keep every other
// policy-file variant owned if that path gains an additional producer; never stringify it into
// a fabricated Android exception or lose its original cause.
#[derive(Debug)]
struct UnexpectedPolicyFailure(crate::notification_manager_service::policy_xml::PolicyReadFailure);
impl std::fmt::Display for UnexpectedPolicyFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("unexpected NMS policy failure in Assistant default selection")
    }
}
impl std::error::Error for UnexpectedPolicyFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match &self.0 {
            crate::notification_manager_service::policy_xml::PolicyReadFailure::Io(error) => Some(error),
            crate::notification_manager_service::policy_xml::PolicyReadFailure::Value(error) => Some(error),
            crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(error) => Some(error),
            crate::notification_manager_service::policy_xml::PolicyReadFailure::ZenConfig(error) => Some(error),
            crate::notification_manager_service::policy_xml::PolicyReadFailure::Xml(_) => None,
        }
    }
}

fn policy_callback_failure(failure: crate::notification_manager_service::policy_xml::PolicyReadFailure) -> CallbackFailure {
    match failure {
        crate::notification_manager_service::policy_xml::PolicyReadFailure::Owner(error) => error,
        other => CallbackFailure::new(UnexpectedPolicyFailure(other)),
    }
}

impl NotificationManagerServiceProduction {
    /// onServiceAdded computes the RankingMap from the live ordered list before visiting that
    /// same list for active URI grants. A genuinely empty list produces a genuinely empty map;
    /// a reached nonempty ranking must wait for all of Record's original Ranking.populate inputs.
    pub(in crate::notification_manager_service) fn listener_prepare_connected_locked(
        &self,
        info: &ServiceInfo,
    ) -> Result<NativeNotificationRankingUpdate, CallbackFailure> {
        let update = self.listener_make_ranking_locked(info)?;
        for index in 0..self.notification_lists.posted_len_locked() {
            let record = self
                .notification_lists
                .posted_at_locked(index)
                .ok_or_else(|| {
                    missing_producer("NMS posted list changed during active URI grant")
                })?;
            if !self.listener_is_visible_locked(&record, info)? {
                continue;
            }
            let record = record
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if record.hidden && info.target_sdk < 28 {
                continue;
            }
            if !record.grantable_uris.is_empty() {
                return Err(missing_producer(
                    "NMS active listener URI grant for a posted NotificationRecord",
                ));
            }
        }
        Ok(update)
    }

    /// The original active URI revoke occurs first, then disabled-hint removal, followed by
    /// conditional hints/effects notifications. The empty initial state is evaluated from NMS's
    /// real collections, not assumed; a reached nonempty URI or changed-hint branch is P1.
    pub(in crate::notification_manager_service) fn listener_removed_locked(&self, info: &ServiceInfo) {
        for index in 0..self.notification_lists.posted_len_locked() {
            let record = self
                .notification_lists
                .posted_at_locked(index)
                .expect("NMS posted list changed during active URI revoke");
            let record = record
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if record.hidden && info.target_sdk < 28 {
                continue;
            }
            if !record.grantable_uris.is_empty() {
                panic!("NMS active listener URI revoke for posted records is not paired");
            }
        }
        let mut disabling = self
            .listeners_disabling_effects
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut removed = false;
        for (_, listeners) in disabling.iter_mut().rev() {
            let before = listeners.len();
            listeners.retain(|component| component != &info.component);
            removed |= listeners.len() != before;
        }
        drop(disabling);
        if removed {
            panic!("NMS updateListenerHintsLocked/updateEffectsSuppressorLocked is not paired");
        }
    }

    pub(in crate::notification_manager_service) fn listener_is_lockdown_locked(&self, user: i32) -> Result<bool, CallbackFailure> {
        Ok(self.is_in_lockdown_mode(user))
    }

    pub(in crate::notification_manager_service) fn listener_is_visible_locked(
        &self,
        record: &Arc<Mutex<NotificationRecord>>,
        info: &ServiceInfo,
    ) -> Result<bool, CallbackFailure> {
        // Java evaluates getNotificationType before entering isVisibleToListener. Keep the
        // creating ManagedServices owner for enabledAndUserMatches; Assistant guests may not
        // borrow the Listener's enabled-components set as their own approval authority.
        let (kind, user, package, uid) = {
            let record = record
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let kind = record.notification_type()?;
            let sbn = record
                .sbn
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            (kind, sbn.user_id, sbn.package_name.clone(), sbn.uid)
        };
        let listeners = self
            .listeners
            .get()
            .ok_or_else(|| missing_producer("NMS NotificationListeners before visibility"))?;
        if !listeners.enabled_and_user_matches(info, user)? {
            return Ok(false);
        }
        let assistants = self
            .assistants
            .get()
            .ok_or_else(|| missing_producer("NMS NotificationAssistants before visibility"))?;
        let token = info.service.as_binder();
        if assistants.is_service_token_valid_locked(&token)
            && !assistants.is_same_user(&token, user)
        {
            return Ok(false);
        }
        if let Some(filter) = listeners.get_filter(&info.component, info.user_id) {
            if !filter.allows_type(kind)
                || !filter.allows_package(&package.to_utf16_vec(), uid)
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub(in crate::notification_manager_service) fn listener_make_ranking_locked(
        &self,
        info: &ServiceInfo,
    ) -> Result<NativeNotificationRankingUpdate, CallbackFailure> {
        let count = self.notification_lists.posted_len_locked();
        let mut rankings: Vec<NativeRankingFields> = Vec::new();
        for index in 0..count {
            let record = self
                .notification_lists
                .posted_at_locked(index)
                .ok_or_else(|| {
                    missing_producer("NMS posted list changed during makeRankingUpdateLocked")
                })?;
            let user = {
                let record = record
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                let sbn = record
                    .sbn
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                sbn.user_id
            };
            if self.listener_is_lockdown_locked(user)?
                || !self.listener_is_visible_locked(&record, info)?
            {
                continue;
            }
            let rank = i32::try_from(rankings.len()).map_err(|_| {
                missing_producer("NMS RankingMap exceeds Android int rank capacity")
            })?;
            rankings.push(
                record
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .ranking_fields(rank)?,
            );
        }
        NativeNotificationRankingUpdate::from_visible_rankings(rankings)
            .map_err(CallbackFailure::new)
    }

    pub(in crate::notification_manager_service) fn listener_grant_posted_locked(
        &self,
        record: &Arc<Mutex<NotificationRecord>>,
        old: Option<&Arc<Mutex<NotificationRecord>>>,
        info: &ServiceInfo,
    ) -> Result<(), CallbackFailure> {
        // updateUriPermissions executes before PMI, even when both grantable sets are null.
        // PRE_BOOT's system-UID Record currently has no grantable URI; a genuinely nonempty set
        // still needs UGM's original owner/new/grant/revoke operations, not a no-op here.
        let (has_new_uris, source_uid) = {
            let record = record
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let source_uid = record
                .sbn
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .uid;
            (!record.grantable_uris.is_empty(), source_uid)
        };
        let has_old_uris = old.map_or(false, |old| {
            !old.lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .grantable_uris
                .is_empty()
        });
        if has_new_uris || has_old_uris {
            return Err(missing_producer(
                "NMS updateUriPermissions with a nonempty grantable URI set",
            ));
        }
        let target_user = if info.user_id == -1 { 0 } else { info.user_id };
        let pmi = self
            .package_manager_internal
            .get()
            .and_then(Option::as_ref)
            .ok_or_else(|| missing_producer("NMS retained PackageManagerInternal"))?;
        pmi.grant_implicit_access_null_intent(
            target_user,
            info.uid % 100_000,
            source_uid,
            false,
            false,
        )
    }

    pub(in crate::notification_manager_service) fn listener_assistant_token_valid_locked(&self, token: &SpIBinder) -> bool {
        self.assistants
            .get()
            .expect("NMS Assistant token check before Assistant construction")
            .is_service_token_valid_locked(token)
    }

    pub(in crate::notification_manager_service) fn listener_channel_interaction_visible(&self, info: &ServiceInfo,
        user: i32) -> bool {
        let _monitor = self.notification_lock.lock();
        !self.listener_assistant_token_valid_locked(&info.service.as_binder())
            || (info.is_enabled_for_current_profiles()
                && (user == -1 || user == info.user_id))
    }

    fn listener_has_companion_device(&self, _info: &ServiceInfo)
        -> Result<bool, CallbackFailure> {
        let companion = { self.companion_manager.lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()).clone() };
        let companion = match companion {
            Some(companion) => Some(companion),
            None => {
                let companion = native_framework::native_framework_service_manager::get_service(
                    "companiondevice").map_err(CallbackFailure::new)?;
                let old = { std::mem::replace(&mut *self.companion_manager.lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner()), companion.clone()) };
                drop(old);
                companion
            }
        };
        if companion.is_none() {
            return Ok(false);
        }
        // Original clear identity/getAssociations/catches/finally are still required for a
        // present service. The absent-manager branch above is the actual original null check.
        Err(missing_producer("NMS CompanionDeviceManager.getAssociations for channel listener"))
    }

    fn listener_deliver_channel_changed(&self, info: &ServiceInfo, package: &str,
        user: i32, channel: &Arc<Mutex<native_framework::native_notification_channel::NotificationChannel>>,
        modification: i32) -> Result<(), CallbackFailure> {
        // Keep the short-circuit order: companion lookup precedes the Assistant token query
        // for every ordinary listener, even when the latter would be true.
        if !info.is_system && !self.listener_has_companion_device(info)? {
            let _monitor = self.notification_lock.lock();
            if !self.listener_assistant_token_valid_locked(&info.service.as_binder()) {
                return Ok(());
            }
        }
        let channel = native_framework::native_notification_channel::as_sdk(channel.clone());
        match info.service.on_notification_channel_modification(
            Some(package), Some(user), Some(&channel), modification) {
            Ok(()) => Ok(()),
            Err(status) => crate::notification_manager_service::notification_listeners::channel_changed_remote_catch(info, status),
        }
    }

    fn listener_post_channel_changed(self: &Arc<Self>, info: Arc<ServiceInfo>, package: String,
        user: i32, channel: Arc<Mutex<native_framework::native_notification_channel::NotificationChannel>>,
        modification: i32) -> Result<(), CallbackFailure> {
        let background = native_framework::native_background_thread::BackgroundThread::process_shared()
            .map_err(CallbackFailure::new)?;
        let owner = self.clone();
        // Handler.post's false-on-quit result is ignored. Use the existing process singleton,
        // not an additional thread, queue, or synchronous delivery from the delete caller.
        match HandlerExecutor::new(&background.handler()).execute_fallible(move || {
            owner.listener_deliver_channel_changed(&info, &package, user, &channel, modification)
        }) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    /// All listener callbacks post on the one NMS WorkerHandler's synchronous main target.
    /// Handler.post's false-on-quit result is ignored by the original caller.
    pub(in crate::notification_manager_service) fn listener_post_call(
        &self,
        call: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>,
    ) -> Result<(), CallbackFailure> {
        let worker = self
            .worker
            .get()
            .ok_or_else(|| missing_producer("NMS WorkerHandler before listener callback post"))?;
        match HandlerExecutor::new(&worker.handler()).execute_fallible(call) {
            Ok(()) | Err(HandlerError::QueueClosed) => Ok(()),
            Err(error) => Err(CallbackFailure::new(error)),
        }
    }

    pub(in crate::notification_manager_service) fn listener_post_removed_uri_revoke(
        &self,
        record: Arc<Mutex<NotificationRecord>>,
    ) -> Result<(), CallbackFailure> {
        let owner = self
            .self_weak
            .get()
            .and_then(Weak::upgrade)
            .ok_or_else(|| missing_producer("NMS owner during URI-revoke Runnable post"))?;
        self.listener_post_call(Box::new(move || {
            let record = record
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            if !record.grantable_uris.is_empty() {
                return Err(missing_producer(
                    "NMS UriGrantsManagerInternal revoke for removed notification",
                ));
            }
            let _outer = owner;
            Ok(())
        }))
    }

    pub(in crate::notification_manager_service) fn listener_remap_removed_reason_at_delivery(
        &self,
        uid: i32,
        mut reason: i32,
    ) -> Result<i32, CallbackFailure> {
        const NOTIFICATION_CANCELLATION_REASONS: i64 = 175_319_604;
        const NOTIFICATION_LOG_ASSISTANT_CANCEL: i64 = 195_579_280;
        const REASON_LISTENER_CANCEL: i32 = 10;
        const REASON_CHANNEL_BANNED: i32 = 17;
        const REASON_CHANNEL_REMOVED: i32 = 20;
        const REASON_CLEAR_DATA: i32 = 21;
        const REASON_ASSISTANT_CANCEL: i32 = 22;
        // Java queries CompatChanges first, even when the reason needs no remapping.
        let cancellation_enabled = native_framework::native_compat_changes_client::is_change_enabled_by_uid(
            NOTIFICATION_CANCELLATION_REASONS,
            uid,
        )
        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        if !cancellation_enabled && matches!(reason, REASON_CHANNEL_REMOVED | REASON_CLEAR_DATA) {
            reason = REASON_CHANNEL_BANNED;
        }
        let assistant_enabled = native_framework::native_compat_changes_client::is_change_enabled_by_uid(
            NOTIFICATION_LOG_ASSISTANT_CANCEL,
            uid,
        )
        .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
        if !assistant_enabled && reason == REASON_ASSISTANT_CANCEL {
            reason = REASON_LISTENER_CANCEL;
        }
        Ok(reason)
    }

    pub(in crate::notification_manager_service) fn assistant_set_default_for_user(&self, user: i32) -> Result<(), CallbackFailure> {
        self.set_default_assistant_for_user(user)
            .map_err(policy_callback_failure)
    }

    pub(in crate::notification_manager_service) fn assistant_revoke_current(
        &self,
        current: &Utf16ComponentName,
        base_user: i32,
        user_set: bool,
    ) -> Result<(), CallbackFailure> {
        // The false grant never runs the required-permission predicate. It visits the Context
        // UserManager's *enabled* profiles in order, mutating the original two managed-service
        // authorities before each registered-only broadcast and policy save.
        let users = self
            .user_manager
            .get()
            .and_then(Option::as_ref)
            .ok_or_else(|| missing_producer("NMS Context UserManager before Assistant revoke"))?;
        let flattened = current.flatten_utf16();
        for profile in users
            .enabled_profiles(base_user)
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?
        {
            let user = profile.id;
            self.condition_providers
                .get()
                .ok_or_else(|| missing_producer("NMS ConditionProviders before Assistant revoke"))?
                .set_package_or_component_enabled(&flattened, user, false, false, true)?;
            self.assistants
                .get()
                .ok_or_else(|| missing_producer("NMS NotificationAssistants before revoke"))?
                .set_package_or_component_enabled(&flattened, user, true, false, user_set)?;
            self.send_policy_access_changed(current.package_utf16(), user, false)
                .map_err(policy_callback_failure)?;
            self.handle_save_policy_file()?;
        }
        Ok(())
    }
}

/// Both managed-service subclasses call the same NMS outer object. A weak back-reference avoids
/// a Native cycle through NMS's strong Listener/Assistant fields. Posted listener calls retain
/// the outer instance until their original Handler Runnable has actually run.
pub(in crate::notification_manager_service) struct NotificationSubserviceEffects {
    owner: Weak<NotificationManagerServiceProduction>,
}

impl NotificationSubserviceEffects {
    pub(in crate::notification_manager_service) fn new(owner: Weak<NotificationManagerServiceProduction>) -> Arc<Self> {
        Arc::new(Self { owner })
    }

    fn owner(&self) -> Result<Arc<NotificationManagerServiceProduction>, CallbackFailure> {
        self.owner.upgrade().ok_or_else(|| {
            CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::NotConnected,
                "NotificationManagerService released before subservice callback",
            ))
        })
    }

    fn retained_owner(&self) -> Arc<NotificationManagerServiceProduction> {
        self.owner
            .upgrade()
            .expect("NotificationManagerService released during its subservice callback")
    }
}

impl ListenerEffects for NotificationSubserviceEffects {
    fn prepare_connected_locked(
        &self,
        info: &ServiceInfo,
    ) -> Result<NativeNotificationRankingUpdate, CallbackFailure> {
        self.owner()?.listener_prepare_connected_locked(info)
    }

    fn on_removed_locked(&self, info: &ServiceInfo) {
        self.retained_owner().listener_removed_locked(info);
    }

    fn is_in_lockdown_locked(&self, user: i32) -> Result<bool, CallbackFailure> {
        self.owner()?.listener_is_lockdown_locked(user)
    }

    fn is_visible_locked(
        &self,
        record: &Arc<Mutex<NotificationRecord>>,
        info: &ServiceInfo,
    ) -> Result<bool, CallbackFailure> {
        self.owner()?.listener_is_visible_locked(record, info)
    }

    fn make_ranking_update_locked(
        &self,
        info: &ServiceInfo,
    ) -> Result<NativeNotificationRankingUpdate, CallbackFailure> {
        self.owner()?.listener_make_ranking_locked(info)
    }

    fn grant_posted_access_locked(
        &self,
        record: &Arc<Mutex<NotificationRecord>>,
        old: Option<&Arc<Mutex<NotificationRecord>>>,
        info: &ServiceInfo,
    ) -> Result<(), CallbackFailure> {
        self.owner()?
            .listener_grant_posted_locked(record, old, info)
    }

    fn is_assistant_token_valid_locked(&self, token: &SpIBinder) -> bool {
        self.retained_owner()
            .listener_assistant_token_valid_locked(token)
    }

    fn is_channel_interaction_visible(&self, info: &ServiceInfo, user: i32) -> bool {
        self.retained_owner().listener_channel_interaction_visible(info, user)
    }

    fn post_channel_changed(&self, info: Arc<ServiceInfo>, package: String, user: i32,
        channel: Arc<Mutex<native_framework::native_notification_channel::NotificationChannel>>, modification: i32)
        -> Result<(), CallbackFailure> {
        self.owner()?.listener_post_channel_changed(info, package, user, channel, modification)
    }

    fn post_listener_call(
        &self,
        call: Box<dyn FnOnce() -> Result<(), CallbackFailure> + Send>,
    ) -> Result<(), CallbackFailure> {
        let owner = self.owner()?;
        let retained = Arc::clone(&owner);
        owner.listener_post_call(Box::new(move || {
            let _outer = retained;
            call()
        }))
    }

    fn post_removed_uri_revoke(
        &self,
        record: Arc<Mutex<NotificationRecord>>,
    ) -> Result<(), CallbackFailure> {
        self.owner()?.listener_post_removed_uri_revoke(record)
    }

    fn remap_removed_reason_at_delivery(
        &self,
        uid: i32,
        reason: i32,
    ) -> Result<i32, CallbackFailure> {
        self.owner()?
            .listener_remap_removed_reason_at_delivery(uid, reason)
    }
}

impl AssistantCallbacks for NotificationSubserviceEffects {
    fn is_visible_locked(&self, record: &Arc<Mutex<NotificationRecord>>, info: &ServiceInfo)
        -> Result<bool, CallbackFailure> {
        self.owner()?.listener_is_visible_locked(record, info)
    }

    fn make_ranking_update_locked(&self, info: &ServiceInfo)
        -> Result<NativeNotificationRankingUpdate, CallbackFailure> {
        self.owner()?.listener_make_ranking_locked(info)
    }
    fn is_nas_migration_done(&self, user: i32) -> Result<bool, CallbackFailure> {
        self.owner()?.is_nas_migration_done(user)
    }

    fn set_nas_migration_done(&self, user: i32) -> Result<(), CallbackFailure> {
        self.owner()?.set_nas_migration_done(user)
    }

    fn set_default_assistant_for_user(&self, user: i32) -> Result<(), CallbackFailure> {
        self.owner()?.assistant_set_default_for_user(user)
    }

    fn revoke_current_assistant(
        &self,
        current: &Utf16ComponentName,
        user: i32,
        user_set: bool,
    ) -> Result<(), CallbackFailure> {
        self.owner()?
            .assistant_revoke_current(current, user, user_set)
    }
}
