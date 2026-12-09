// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! NotificationManagerService.NotificationAssistants, retaining its own ManagedServices state.
//! Assistant registrations are also guest entries in the *same* NotificationListeners instance;
//! neither approval state nor ManagedServiceInfo is copied into a second authority.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{ExceptionCode, SpIBinder, Status};
use native_framework::native_content_settings_client::NativeSettingsIntClient;
use native_framework::native_intent::Utf16ComponentName;
use crate::native_managed_services::{
    approvals::{ApprovalLevel, ApprovalState},
    BindingOwner, Config, ContextFields, ManagedServiceInfo, PolicyReadError, ServiceList,
    UserProfiles, XmlHooks,
};
use native_framework::native_notification_listener_client::INotificationListener;
use native_framework::native_xml::{PullReader, TypedElement};
use parking_lot::ReentrantMutex;
use std::sync::{Arc, Mutex, Weak};

use crate::notification_manager_service::notification_listeners::NotificationListeners;

mod ids {
    include!(concat!(
        env!("OUT_DIR"),
        "/notification_assistant_resource_ids.rs"
    ));
}

pub type ServiceInfo = ManagedServiceInfo<dyn INotificationListener>;

fn assistant_enqueued_remote_catch(info: &ServiceInfo, status: Status)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    if !native_framework::native_binder_death::is_remote_aidl_exception_status(&status) {
        return Err(native_framework::native_binder_death::failure::status_to_callback_failure(status));
    }
    let failure = native_framework::native_binder_death::failure::status_to_callback_failure(status);
    let Some(original) = failure.uncaught() else { return Err(failure); };
    struct Lease(*mut std::ffi::c_void, unsafe extern "C" fn(*mut std::ffi::c_void));
    impl Drop for Lease {
        fn drop(&mut self) { unsafe { (self.1)(self.0) }; }
    }
    let _lease = Lease(original.error.payload,
        original.error.destroy.expect("original RemoteException release"));
    if original.readout.context.is_null() || original.readout.operations.print_stack.is_none() {
        return Err(failure);
    }
    let mut message: Vec<u16> = "unable to notify assistant (enqueued): ".to_utf16_vec();
    // Native describes the actual retained endpoint identity, rather than a VM object's
    // formatting or the approval component standing in for an endpoint.
    message.extend(format!("{:?}", info.service.as_binder()).encode_utf16());
    unsafe {
        native_framework::native_log_output::write_exception_utf16(native_framework::native_log_output::SYSTEM, 6,
            &"NotificationService".to_utf16_vec(), &message, original.readout)
    }.map_err(|error| native_framework::native_handler_runtime::CallbackFailure::new(
        native_framework::native_log_wtf::LogPrintFailure::from(error)))?;
    Ok(())
}

/// Original NMS outer-instance calls from resetDefaultAssistantsIfNecessary and the one-active-
/// assistant transition. NMS retains DeviceConfig, Settings and permission/identity authority.
pub(in crate::notification_manager_service) trait AssistantCallbacks: Send + Sync {
    fn is_visible_locked(&self, record: &Arc<Mutex<crate::notification_manager_service::notification_record::NotificationRecord>>,
        info: &ServiceInfo) -> Result<bool, native_framework::native_handler_runtime::CallbackFailure>;
    fn make_ranking_update_locked(&self, info: &ServiceInfo)
        -> Result<native_framework::native_notification_listener_client::NativeNotificationRankingUpdate,
            native_framework::native_handler_runtime::CallbackFailure>;
    fn is_nas_migration_done(
        &self,
        user: i32,
    ) -> Result<bool, native_framework::native_handler_runtime::CallbackFailure>;
    fn set_nas_migration_done(
        &self,
        user: i32,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    fn set_default_assistant_for_user(
        &self,
        user: i32,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
    fn revoke_current_assistant(
        &self,
        current: &Utf16ComponentName,
        user: i32,
        user_set: bool,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure>;
}

pub struct NotificationAssistants {
    inherited: ContextFields,
    approvals: ApprovalState,
    services: Mutex<ServiceList<dyn INotificationListener>>,
    /// NMS passes its one mNotificationLock; Assistant's inherited mMutex is not independent.
    monitor: Arc<ReentrantMutex<()>>,
    /// The NMS field mListeners outlives this Assistant. Weak avoids a Native reference cycle.
    listeners: Weak<NotificationListeners>,
    callbacks: Arc<dyn AssistantCallbacks>,
    /// The subclass's separate mLock, not mNotificationLock or ManagedServices.mApproved.
    // Original constructor-owned state/lifetime; its unconnected future reader is withdrawn.
    _retained_allowed_adjustments: Mutex<Vec<&'static str>>,
    default_from_config: Mutex<Option<Utf16ComponentName>>,
}

impl NotificationAssistants {
    /// The original isEnabled tests the live bound-service list, not the approval list.
    pub(in crate::notification_manager_service) fn is_enabled(&self) -> bool {
        let _monitor = self.monitor.lock();
        !self.services.lock().unwrap_or_else(|e| e.into_inner()).services().is_empty()
    }

    pub(in crate::notification_manager_service) fn notify_enqueued_locked(&self, record: &Arc<Mutex<crate::notification_manager_service::notification_record::NotificationRecord>>)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let _monitor = self.monitor.lock();
        if native_framework::native_log_output::is_loggable("notification_assistant", 2) {
            return Err(native_framework::native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "Assistant verbose NotificationRecord original diagnostic projection is unpaired")));
        }
        let sbn = record.lock().unwrap_or_else(|e| e.into_inner()).sbn.clone();
        let services = self.services.lock().unwrap_or_else(|e| e.into_inner()).services().to_vec();
        for info in services {
            if !self.callbacks.is_visible_locked(record, &info)? { continue; }
            let user = sbn.lock().unwrap_or_else(|e| e.into_inner()).user_id;
            if !self.is_same_user(&info.service.as_binder(), user) { continue; }
            // Original allocates one TrimCache and Holder per visible assistant, not per
            // enqueue. Ranking is read after Holder allocation and before channel arguments.
            let listeners = self.listeners.upgrade().expect("NMS owns NotificationListeners");
            let mut trim = crate::notification_manager_service::notification_listeners::TrimCache::new(sbn.clone());
            let value = trim.for_listener(listeners.on_notification_posted_trim(&info) == 1);
            let holder = crate::notification_manager_service::sbn_holder::StatusBarNotificationHolder::new(value).into_binder();
            let update = self.callbacks.make_ranking_update_locked(&info)?;
            let channel = record.lock().unwrap_or_else(|e| e.into_inner()).channel.clone();
            let channel = native_framework::native_notification_channel::as_sdk(channel);
            if let Err(status) = info.service.on_notification_enqueued_with_channel(
                &holder.as_binder(), &channel, &update) {
                assistant_enqueued_remote_catch(&info, status)?;
            }
        }
        Ok(())
    }
    pub(in crate::notification_manager_service) fn new(
        context: native_framework::native_context_impl::NativeApplicationContext,
        notification_lock: Arc<ReentrantMutex<()>>,
        profiles: Arc<UserProfiles>,
        package_manager: Option<native_framework::native_package_client::NativePackageClient>,
        activity_thread: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>,
        listeners: &Arc<NotificationListeners>,
        callbacks: Arc<dyn AssistantCallbacks>,
    ) -> binder::Result<Arc<Self>> {
        let inherited = ContextFields::new(
            context,
            profiles,
            package_manager,
            Config {
                tag: "NotificationAssistants",
                caption: "notification assistant",
                service_interface: "android.service.notification.NotificationAssistantService",
                secure_setting: Some("enabled_notification_assistant"),
                secondary_setting: None,
                xml_tag: "enabled_assistants",
                bind_permission: "android.permission.BIND_NOTIFICATION_ASSISTANT_SERVICE",
                settings_action: "android.settings.MANAGE_DEFAULT_APPS_SETTINGS",
                client_label: ids::NOTIFICATION_RANKER_BINDING_LABEL,
            },
            activity_thread,
        )?;
        let mut _retained_allowed_adjustments = vec![
            "key_people",
            "key_snooze_criteria",
            "key_user_sentiment",
            "key_contextual_actions",
            "key_text_replies",
            "key_importance",
            "key_importance_proposal",
            "key_sensitive_content",
            "key_ranking_score",
            "key_not_conversation",
        ];
        // ArraySet.add retains signed String.hashCode order, including insertion order for
        // collisions. Its later getAllowedAssistantAdjustments returns that indexed order.
        _retained_allowed_adjustments
            .sort_by_key(|value| java_hash(&value.to_utf16_vec()));
        Ok(Arc::new(Self {
            inherited,
            approvals: ApprovalState::new(ApprovalLevel::Component),
            services: Mutex::new(ServiceList::new("NotificationAssistants")),
            monitor: notification_lock,
            listeners: Arc::downgrade(listeners),
            callbacks,
            _retained_allowed_adjustments: Mutex::new(_retained_allowed_adjustments),
            default_from_config: Mutex::new(None),
        }))
    }

    pub fn context_fields(&self) -> &ContextFields {
        &self.inherited
    }
    pub fn approvals(&self) -> &ApprovalState {
        &self.approvals
    }

    /// Original subclass order: resource string, ArraySet hash order, Package query even for an
    /// invalid component string, then membership against the parsed component.
    pub fn load_defaults_from_config(&self, add_to_default: bool) -> binder::Result<()> {
        const DEFAULT_QUERY_FLAGS: i32 = 0x0004_0000 | 0x0008_0000;
        let config = self
            .inherited
            .context
            .context_string_classified(ids::CONFIG_DEFAULTASSISTANTACCESSCOMPONENT)
            .map_err(|error| {
                match error.original {
                    Some(original) => Status::from(binder::StatusCode::UNKNOWN_ERROR)
                        .with_local_exception(original),
                    None => Status::new_service_specific_error_str(0, Some(&error.message)),
                }
            })?;
        let mut items: Vec<String> = Vec::new();
        for item in config.split(':') {
            if !items.iter().any(|value| value == item) {
                items.push(item.to_owned());
            }
        }
        items.sort_by_key(|value| java_hash(&value.to_utf16_vec()));
        for item in items {
            let units: Vec<u16> = item.to_utf16_vec();
            let component = Utf16ComponentName::unflatten_utf16(&units);
            let package = component
                .as_ref()
                .map_or(units.as_slice(), |component| component.package_utf16());
            if package.is_empty() {
                continue;
            }
            let approved = self.inherited.query_package_for_services_with_extra_flags(
                Some(package), DEFAULT_QUERY_FLAGS, 0,
            )?;
            if let Some(component) = component.filter(|candidate| approved.contains(candidate)) {
                if add_to_default {
                    self.approvals.add_default(&component.flatten_utf16());
                } else {
                    *self
                        .default_from_config
                        .lock()
                        .unwrap_or_else(|e| e.into_inner()) = Some(component);
                }
            }
        }
        Ok(())
    }

    pub fn clear_defaults(&self) {
        self.approvals.clear_defaults();
    }

    pub fn reset_default_from_config(&self) -> binder::Result<()> {
        self.clear_defaults();
        self.load_defaults_from_config(true)
    }

    /// This is called only from NMS's original post-policy or DeviceConfig positions. No
    /// early constructor preflight reads Settings or Package.
    pub fn reset_default_assistants_if_necessary(
        &self,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let manager = self
            .inherited
            .user_manager
            .as_ref()
            .ok_or_else(|| failure("UserManager is null"))?;
        for user in manager
            .alive_user_ids()
            .map_err(native_framework::native_handler_runtime::CallbackFailure::new)?
        {
            if self.approvals.has_user_changed(user) {
                continue;
            }
            if !self.callbacks.is_nas_migration_done(user)? {
                self.reset_default_from_config()
                    .map_err(native_framework::native_handler_runtime::CallbackFailure::new)?;
                self.callbacks.set_nas_migration_done(user)?;
            }
            native_framework::native_log_output::debug(
                native_framework::native_log_output::SYSTEM,
                "NotificationService",
                &format!("Approving default notification assistant for user {user}"),
            );
            self.callbacks.set_default_assistant_for_user(user)?;
        }
        Ok(())
    }

    /// ManagedServices.checkServiceTokenLocked on this Assistant's own mServices, under the
    /// same NMS mNotificationLock. The Listener guest entry is not substituted for authority.
    /// Unknown tokens throw SecurityException; a token's Binder object identity, not a
    /// component name or package string, selects the retained ManagedServiceInfo.
    pub fn check_service_token_locked(
        &self,
        token: &SpIBinder,
    ) -> Result<Arc<ServiceInfo>, native_framework::native_handler_runtime::CallbackFailure> {
        let _monitor = self.monitor.lock();
        self.services
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .services()
            .iter()
            .find(|info| info.service.as_binder() == *token)
            .cloned()
            .ok_or_else(|| {
                native_framework::native_binder_death::failure::status_to_callback_failure(Status::new_exception_str(
                    ExceptionCode::SECURITY,
                    Some("Disallowed call from unknown notification assistant"),
                ))
            })
    }

    /// ManagedServices.isServiceTokenValidLocked is a plain identity predicate. Unlike
    /// checkServiceTokenLocked, a non-Assistant listener is an expected false result here and
    /// must not allocate or classify a SecurityException while NMS checks visibility/stats.
    pub(in crate::notification_manager_service) fn is_service_token_valid_locked(&self, token: &SpIBinder) -> bool {
        let _monitor = self.monitor.lock();
        self.services
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .services()
            .iter()
            .any(|info| info.service.as_binder() == *token)
    }

    /// ManagedServices.isSameUser: missing token is false; a system registration is always
    /// enabled, while a bound ordinary Assistant must still be in this instance's current
    /// enabled-components set. USER_ALL (-1) matches only after that enabled check.
    pub fn is_same_user(&self, token: &SpIBinder, user: i32) -> bool {
        let _monitor = self.monitor.lock();
        let info = self
            .services
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .services()
            .iter()
            .find(|info| info.service.as_binder() == *token)
            .cloned();
        let Some(info) = info else {
            return false;
        };
        // The owner query can lock this Assistant's ServiceList, so drop the lookup guard
        // first. The same ManagedServiceInfo is still retained by its Arc.
        info.is_enabled_for_current_profiles() && (user == -1 || user == info.user_id)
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

    pub fn write_policy_xml(
        &self,
        out: &mut native_framework::native_xml::serializer::ResolvedSerializer<'_>,
        _settings: &NativeSettingsIntClient,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        out.start_tag("enabled_assistants")?;
        out.attribute_int("version", 4)?;
        self.approvals.write_defaults(out, false)?;
        self.approvals
            .write_listings(out, None, |_, _| Ok(()), |_, _, _| Ok(()))?;
        out.end_tag("enabled_assistants")
    }

    /// ManagedServices.migrateToXml; no rebind here. The policy dispatcher schedules the save.
    pub fn migrate_to_xml(
        &self,
        settings: &NativeSettingsIntClient,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        let manager = self
            .inherited
            .user_manager
            .as_ref()
            .ok_or_else(|| failure("UserManager is null"))?;
        for user in manager
            .users()
            .map_err(native_framework::native_handler_runtime::CallbackFailure::new)?
        {
            let value =
                settings.secure_string_for_user("enabled_notification_assistant", user.id)?;
            add_first_approved(
                &self.approvals,
                value
                    .as_deref()
                    .map(|v| v.to_utf16_vec())
                    .as_deref(),
                user.id,
                true,
                None,
            );
        }
        Ok(())
    }

    pub fn rebind_services(
        self: &Arc<Self>,
        force: bool,
        user: i32,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        BindingOwner::rebind_services(self, force, user)
    }

    pub fn on_boot_phase_apps_can_start(&self) { /* inherited ManagedServices hook is empty */
    }

    /// Original removeServiceImpl: no unbind on Binder death; removing an Assistant removes its
    /// guest from Listeners under the same NMS monitor, then the bound ServiceConnection remains
    /// available for the original onServiceConnected/rebind path.
    pub fn remove_service(&self, binder: &SpIBinder, user: i32) {
        let _monitor = self.monitor.lock();
        let indices: Vec<usize> = self
            .services
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .services()
            .iter()
            .enumerate()
            .filter_map(|(index, info)| {
                (info.user_id == user && info.service.as_binder() == *binder).then_some(index)
            })
            .collect();
        for index in indices.into_iter().rev() {
            let _ = self.remove_at_locked(index);
        }
    }

    /// The enabled transition first revokes a distinct current Assistant through NMS, then
    /// mutates this instance's mApproved and rebinds. A same-component request returns early.
    pub fn set_package_or_component_enabled(
        self: &Arc<Self>,
        value: &[u16],
        user: i32,
        primary: bool,
        enabled: bool,
        user_set: bool,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if enabled {
            if let Some(current) = self.approvals.allowed_components(user).into_iter().next() {
                if current.flatten_utf16() == value {
                    return Ok(());
                }
                self.callbacks
                    .revoke_current_assistant(&current, user, user_set)?;
            }
        }
        self.approvals
            .set_package_or_component_enabled(value, user, primary, enabled, user_set);
        self.rebind_services(false, user)
    }
}

impl BindingOwner for NotificationAssistants {
    type Interface = dyn INotificationListener;
    fn on_user_unlocked(self: &Arc<Self>, user: i32)
        -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        if self.inherited.debug {
            native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM,
                self.inherited.config.tag, &format!("onUserUnlocked u={user}"));
        }
        // An already bound assistant may still hold state from credential-locked storage.
        self.rebind_services(true, user)
    }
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
        f(&mut self.services.lock().unwrap_or_else(|e| e.into_inner()))
    }
    fn remove_at_locked(&self, index: usize) -> Arc<ServiceInfo> {
        let removed = self.with_services(|services| services.remove_at_locked(index));
        if let Some(listeners) = self.listeners.upgrade() {
            listeners.unregister_service(&removed.service.as_binder(), removed.user_id);
        }
        removed
    }
    fn remove_dead_service(&self, binder: &SpIBinder, user: i32) {
        self.remove_service(binder, user);
    }
    fn on_service_added(&self, info: &Arc<ServiceInfo>) -> binder::Result<()> {
        self.listeners
            .upgrade()
            .ok_or_else(|| {
                Status::new_exception_str(
                    ExceptionCode::ILLEGAL_STATE,
                    Some("NotificationListeners was released"),
                )
            })?
            .register_guest_service(info.clone())
    }
    fn get_bind_flags(&self) -> u64 {
        0x0500_0001
    }
    fn ensure_filters(
        &self,
        _: &native_framework::native_package_client::ServiceComponent,
        _: i32,
    ) -> binder::Result<()> {
        Ok(())
    }
}

struct PolicyHooks<'a>(&'a Arc<NotificationAssistants>);
impl<E: TypedElement> XmlHooks<E> for PolicyHooks<'_> {
    fn required_permission(&self) -> Option<&str> {
        Some("android.permission.REQUEST_NOTIFICATION_ASSISTANT_SERVICE")
    }
    fn read_extra_attributes(&self, _: &E, _: i32) -> Result<(), PolicyReadError> {
        Ok(())
    }
    fn read_extra_tag<R: PullReader<Element = E>>(
        &self,
        _: &E,
        _: &mut R,
    ) -> Result<(), PolicyReadError> {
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
        add_first_approved(approvals, approved, user, primary, user_set);
    }
    fn load_defaults_from_config(&self) -> Result<(), PolicyReadError> {
        self.0.load_defaults_from_config(true).map_err(|status| {
            PolicyReadError::Runtime(native_framework::native_binder_death::failure::status_to_callback_failure(
                status,
            ))
        })
    }
    fn upgrade_user_set(&self) -> Result<(), PolicyReadError> {
        self.0.approvals.upgrade_assistant_user_set();
        Ok(())
    }
    fn rebind_services(&self, force: bool, user: i32) -> Result<(), PolicyReadError> {
        self.0
            .rebind_services(force, user)
            .map_err(PolicyReadError::Runtime)
    }
}

fn add_first_approved(
    approvals: &ApprovalState,
    approved: Option<&[u16]>,
    user: i32,
    primary: bool,
    user_set: Option<&[u16]>,
) {
    let approved = approved.map(|value| {
        let first = value
            .split(|unit| *unit == u16::from(b':'))
            .next()
            .unwrap_or_default();
        if first.len() < value.len() {
            native_framework::native_log_output::debug(
                native_framework::native_log_output::SYSTEM,
                "NotificationService",
                "More than one approved assistants",
            );
        }
        first
    });
    approvals.add_approved_list(approved, user, primary, user_set);
}

fn failure(message: &str) -> native_framework::native_handler_runtime::CallbackFailure {
    native_framework::native_handler_runtime::CallbackFailure::new(Status::new_exception_str(
        ExceptionCode::NULL_POINTER,
        Some(message),
    ))
}
fn java_hash(units: &[u16]) -> i32 {
    units.iter().fold(0_i32, |hash, unit| {
        hash.wrapping_mul(31).wrapping_add(i32::from(*unit))
    })
}
