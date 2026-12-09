// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Production owner edges for the API-34 native `ContentService`.
//!
//! This module deliberately owns no observer, provider, package, permission, URI-grant, cache,
//! sync, process, or Handler state.  Integration supplies the live owners below and installs the
//! resulting adapters into the one `NativeContentService`.  In particular, the adapter must not
//! be backed by a second provider registry or by a snapshot cached between calls.

use super::{
    ContentAccessAuthority, ContentNotifyEffects, ContentNotifyEffectsAttachment,
    ContentObserverDeathAuthority, ContentObserverDispatchAuthority, NativeContentService,
};
use native_framework::native_content_runtime::{
    ContentError, ContentUri, MODE_READ, MODE_WRITE, USER_ALL, USER_CURRENT, USER_NULL,
};
use std::sync::{Arc, Mutex};
use native_framework::native_handler_runtime::CallbackFailure;

const PER_USER_RANGE: u32 = 100_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ContentBinderCaller {
    pub pid: i32,
    pub uid: u32,
}

/// Reads the kernel Binder transaction identity before `ContentService` clears it.
pub trait ContentBinderIdentitySource: Send + Sync + 'static {
    fn calling_identity(&self) -> Result<ContentBinderCaller, String>;
}

/// Live UserController facts.  `USER_CURRENT` must be resolved at the call boundary.
pub trait ContentUserSource: Send + Sync + 'static {
    fn current_user_id(&self) -> Result<i32, String>;
}

/// Live Permission owner checks; AppOps or permission policy must not be cached here.
pub trait ContentCrossUserPermissionSource: Send + Sync + 'static {
    fn has_interact_across_users_full(&self, pid: i32, uid: u32) -> Result<bool, String>;
    fn has_interact_across_users(&self, pid: i32, uid: u32) -> Result<bool, String>;
}

/// Zero-state edge to the one shared Native URI-grants authority.
pub trait ContentUriGrantsSource: Send + Sync + 'static {
    /// The URI is canonical, has no embedded user, and `user_id` is concrete.
    fn check_uri_permission(
        &self,
        uri: &ContentUri,
        user_id: i32,
        uid: u32,
        mode: u32,
    ) -> Result<bool, String>;
}

/// AMS's `ContentProviderHelper` access projection.
///
/// This edge delegates API-34 access decisions to the original live AMS owner. Unsupported
/// caller branches must remain explicit failures rather than fabricated provider decisions.
/// URI/path-specific provider-Binder checks cannot be inferred from this authority-only call.
/// The original nullable message is not an exception: ContentService applies its target-SDK
/// branch to it. Actual producer exceptions remain owned failures, never a denial or missing.
pub trait ContentActivityManagerSource: Send + Sync + 'static {
    fn check_content_provider_access(
        &self,
        authority: &str,
        user_id: i32,
        caller: ContentBinderCaller,
    ) -> Result<Option<String>, CallbackFailure>;

    /// API-34 `getSyncExemptionForCaller`, evaluated from the live AMS UID/process state.
    fn sync_exemption_for_caller(&self, calling_uid: u32) -> Result<i32, String>;
}

/// Live Package owner projection.  Every method re-enters the same Package authority.
pub trait ContentPackageSource: Send + Sync + 'static {
    /// Resolves the registered first-wins provider for this user with normal Package visibility.
    fn provider_package_name(
        &self,
        authority: &str,
        user_id: i32,
    ) -> Result<Option<String>, ContentError>;
}

/// Stateless composition of User, Permission, Package, URI-grants and AMS provider access.
pub struct ProductionContentAccessAuthority {
    identity: Arc<dyn ContentBinderIdentitySource>,
    users: Arc<dyn ContentUserSource>,
    cross_user_permissions: Arc<dyn ContentCrossUserPermissionSource>,
    uri_grants: Arc<dyn ContentUriGrantsSource>,
    activity_manager: Arc<dyn ContentActivityManagerSource>,
    packages: Arc<dyn ContentPackageSource>,
}

impl ProductionContentAccessAuthority {
    pub fn new(
        identity: Arc<dyn ContentBinderIdentitySource>,
        users: Arc<dyn ContentUserSource>,
        cross_user_permissions: Arc<dyn ContentCrossUserPermissionSource>,
        uri_grants: Arc<dyn ContentUriGrantsSource>,
        activity_manager: Arc<dyn ContentActivityManagerSource>,
        packages: Arc<dyn ContentPackageSource>,
    ) -> Self {
        Self {
            identity,
            users,
            cross_user_permissions,
            uri_grants,
            activity_manager,
            packages,
        }
    }

    fn verified_caller(&self, pid: i32, uid: u32) -> Result<ContentBinderCaller, ContentError> {
        let actual = self
            .identity
            .calling_identity()
            .map_err(|detail| denied_unavailable("Binder identity", detail))?;
        if actual.pid != pid || actual.uid != uid {
            return Err(ContentError::PermissionDenied(format!(
                "ContentService caller identity mismatch: captured pid={pid} uid={uid}, \
                 Binder pid={} uid={}",
                actual.pid, actual.uid
            )));
        }
        Ok(actual)
    }
}

impl ContentAccessAuthority for ProductionContentAccessAuthority {
    fn enforce_sync_cross_user_full(&self, pid: i32, uid: u32, user: i32)
        -> Result<(), ContentError> {
        let caller = self.verified_caller(pid, uid)?;
        if user_id_from_uid(caller.uid) == user { return Ok(()); }
        let allowed = self.cross_user_permissions
            .has_interact_across_users_full(caller.pid, caller.uid)
            .map_err(|detail| denied_unavailable("cross-user permission", detail))?;
        if allowed { Ok(()) } else {
            Err(ContentError::PermissionDenied(format!(
                "no permission to read sync settings for user {user}")))
        }
    }
    fn resolve_incoming_user(
        &self,
        uri: &ContentUri,
        calling_pid: i32,
        calling_uid: u32,
        mode: u32,
        allow_non_full: bool,
        requested_user_id: i32,
    ) -> Result<i32, ContentError> {
        let caller = self.verified_caller(calling_pid, calling_uid)?;
        validate_access_uri(uri)?;
        if mode == 0 || mode & !(MODE_READ | MODE_WRITE) != 0 {
            return Err(ContentError::PermissionDenied(format!(
                "unsupported ContentService URI access mode {mode:#x}"
            )));
        }

        let user_id = if requested_user_id == USER_CURRENT {
            let current = self
                .users
                .current_user_id()
                .map_err(|detail| denied_unavailable("current user", detail))?;
            if current < 0 {
                return Err(ContentError::InvalidUser(current));
            }
            current
        } else {
            requested_user_id
        };

        if user_id == USER_ALL {
            let allowed = self
                .cross_user_permissions
                .has_interact_across_users_full(caller.pid, caller.uid)
                .map_err(|detail| denied_unavailable("cross-user permission", detail))?;
            return if allowed {
                Ok(USER_ALL)
            } else {
                Err(ContentError::PermissionDenied(format!(
                    "No access to {}: Neither user {} nor current process has android.permission.INTERACT_ACROSS_USERS_FULL.",
                    uri.encoded(), caller.uid)))
            };
        }
        if user_id < 0 {
            return Err(ContentError::InvalidUser(user_id));
        }
        if user_id == user_id_from_uid(caller.uid) {
            return Ok(user_id);
        }

        // API-34 checks the URI grant before either cross-user permission.  This is an exact or
        // prefix check in the shared URI-grants state, not a provider-permission approximation.
        if self
            .uri_grants
            .check_uri_permission(uri, user_id, caller.uid, mode)
            .map_err(|detail| denied_unavailable("URI grants", detail))?
        {
            return Ok(user_id);
        }

        let full = self
            .cross_user_permissions
            .has_interact_across_users_full(caller.pid, caller.uid)
            .map_err(|detail| denied_unavailable("cross-user permission", detail))?;
        if full {
            return Ok(user_id);
        }
        if allow_non_full
            && self
                .cross_user_permissions
                .has_interact_across_users(caller.pid, caller.uid)
                .map_err(|detail| denied_unavailable("cross-user permission", detail))?
        {
            return Ok(user_id);
        }
        Err(cross_user_denial(uri, caller.uid, allow_non_full))
    }

    fn check_provider_access(
        &self,
        authority: &str,
        user_id: i32,
        calling_pid: i32,
        calling_uid: u32,
        _target_sdk: i32,
    ) -> Result<Option<String>, ContentError> {
        let caller = self.verified_caller(calling_pid, calling_uid)?;
        if authority.is_empty() || authority.as_bytes().contains(&0) {
            return Err(ContentError::InvalidUri(
                "content URI requires a valid authority".to_owned(),
            ));
        }
        if user_id != USER_ALL && user_id < 0 {
            return Err(ContentError::InvalidUser(user_id));
        }
        // API-34 trusts this wire SDK solely to select the pre-O access-denial compatibility
        // branch. It does not authenticate a claimed SDK or callingPackage through Package.
        self.activity_manager
            .check_content_provider_access(authority, user_id, caller)
            .map_err(ContentError::Original)
    }

    fn provider_package_name(
        &self,
        authority: &str,
        user_id: i32,
    ) -> Result<Option<String>, ContentError> {
        self.packages
            .provider_package_name(authority, user_id)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentLocalSyncRequest {
    /// `scheduleLocalSync(null, ...)`: every account registered for this authority is eligible.
    pub calling_user_id: i32,
    pub calling_uid: u32,
    pub calling_pid: i32,
    pub calling_package: String,
    pub authority: String,
    pub sync_exemption: i32,
}

/// The existing SyncManager owner.  This method schedules on its existing Handler.
pub trait ContentSyncEffectsSource: Send + Sync + 'static {
    fn sync_api_manager(&self) -> Result<Arc<dyn super::sync_lifecycle::ContentSyncManager>, ContentError> {
        Err(ContentError::Operation("Content Sync API owner is not attached".to_owned()))
    }
    fn sync_adapter_package_as_user(&self, _account_type: &str, _authority: &str,
        _calling_uid: u32, _user: i32) -> Result<Option<String>, ContentError> {
        Err(ContentError::Operation(
            "SyncManager adapter package query owner not attached".to_owned()))
    }
    #[cfg(target_os = "android")]
    fn add_status_change_listener(&self, _mask: i32, _uid: u32,
        _observer: Arc<dyn native_framework::native_sync_status_observer_contract::SyncStatusObserver>)
        -> Result<(), ContentError> {
        Err(ContentError::Operation("Sync status observer owner not attached".to_owned()))
    }
    #[cfg(target_os = "android")]
    fn remove_status_change_listener(&self, _identity: u64) -> Result<(), ContentError> {
        Err(ContentError::Operation("Sync status observer owner not attached".to_owned()))
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), ContentError>;
    fn on_start_user(&self, user: i32) -> Result<(), ContentError>;
    fn on_unlock_user(&self, user: i32) -> Result<(), ContentError>;
    fn on_stop_user(&self, user: i32) -> Result<(), ContentError>;
    /// Original ContentService.getSyncManager before either scheduling or cache invalidation.
    fn acquire_sync_manager(&self) -> Result<(), ContentError>;
    fn schedule_local_sync(&self, request: ContentLocalSyncRequest) -> Result<(), ContentError>;
}

pub trait ContentDiagnosticSink: Send + Sync + 'static {
    fn record(&self, detail: &str);
}

/// Complete mandatory owner set for the one production API-34 ContentService observer authority.
///
/// Every dependency is live and non-optional. Constructing this carrier does not publish a
/// Binder, declare an owner ready, create a thread, or copy any owner's registry. Integration must
/// retain each real owner and use the resulting composition only after those owners' ordinary
/// AOSP construction boundaries have completed.
pub struct NativeContentServiceProductionDependencies {
    pub binder_identity: Arc<dyn ContentBinderIdentitySource>,
    pub users: Arc<dyn ContentUserSource>,
    pub cross_user_permissions: Arc<dyn ContentCrossUserPermissionSource>,
    pub uri_grants: Arc<dyn ContentUriGrantsSource>,
    pub activity_manager: Arc<dyn ContentActivityManagerSource>,
    pub packages: Arc<dyn ContentPackageSource>,
    pub observer_death: Arc<dyn ContentObserverDeathAuthority>,
    pub observer_dispatch: Arc<dyn ContentObserverDispatchAuthority>,
    pub sync: Arc<dyn ContentSyncEffectsSource>,
    pub diagnostics: Arc<dyn ContentDiagnosticSink>,
}

/// Owners needed when API-34 constructs and publishes ContentService before SyncManager
/// notification effects are ready. This is the exact construction boundary reached by DPMS's
/// phase-480 observer registration; it neither starts nor substitutes the later notify owners.
pub struct NativeContentObserverServiceProductionDependencies {
    pub binder_identity: Arc<dyn ContentBinderIdentitySource>,
    pub users: Arc<dyn ContentUserSource>,
    pub cross_user_permissions: Arc<dyn ContentCrossUserPermissionSource>,
    pub uri_grants: Arc<dyn ContentUriGrantsSource>,
    pub activity_manager: Arc<dyn ContentActivityManagerSource>,
    pub packages: Arc<dyn ContentPackageSource>,
    pub observer_death: Arc<dyn ContentObserverDeathAuthority>,
    pub observer_dispatch: Arc<dyn ContentObserverDispatchAuthority>,
}

/// The one early ContentService observer authority plus its one-shot late notify attachment.
pub struct NativeContentObserverServiceProductionComposition {
    service: NativeContentService,
    notify_effects: Arc<ContentNotifyEffectsAttachment>,
    cache_receiver: Mutex<Option<Arc<native_framework::native_activity_thread_runtime::NativeRegisteredReceiver>>>,
}

/// Thin calls to the original constructor's two existing LocalServices. AccountInternal
/// capture occurs after both receiver registrations, never eagerly in Host composition.
pub trait ContentConstructorTailSources {
    fn install_sync_adapter_packages_provider(&self, provider: Arc<dyn Fn(&str, i32)
        -> Result<Vec<String>, ContentError> + Send + Sync>) -> Result<(), ContentError>;
    fn capture_sync_api_access(&self) -> Result<Arc<dyn super::ContentSyncApiAccess>, ContentError>;
}

struct ContentCacheReceiver(NativeContentService);
impl native_framework::native_activity_thread_runtime::NativeBroadcastReceiver for ContentCacheReceiver {
    fn on_receive(&mut self, delivery: &native_framework::native_activity_thread_runtime::BroadcastDelivery,
        _pending: &mut native_framework::native_activity_thread_runtime::BroadcastPendingResult)
        -> Result<(), native_framework::native_activity_thread_runtime::ReceiverCallbackError> {
        if delivery.intent.action.as_deref() == Some("android.intent.action.LOCALE_CHANGED") {
            self.0.invalidate_for_locale_change();
        } else if let Some(data) = &delivery.intent.data_uri {
            let units = native_framework::native_uri::StringUri::parse(data).scheme_specific_part()
                .map_err(native_framework::native_activity_thread_runtime::ReceiverCallbackError::Diagnostic)?;
            let package = String::from_utf16(&units).map_err(|_| {
                native_framework::native_activity_thread_runtime::ReceiverCallbackError::Diagnostic(
                    "Content cache package String has unrepresented isolated UTF-16 units".to_owned())
            })?;
            self.0.invalidate_provider_package(delivery.intent.extra_user_handle.unwrap_or(USER_NULL), Some(&package));
        }
        Ok(())
    }
}

impl NativeContentObserverServiceProductionComposition {
    pub fn new(dependencies: NativeContentObserverServiceProductionDependencies) -> Self {
        let access: Arc<dyn ContentAccessAuthority> =
            Arc::new(ProductionContentAccessAuthority::new(
                dependencies.binder_identity,
                dependencies.users,
                dependencies.cross_user_permissions,
                dependencies.uri_grants,
                dependencies.activity_manager,
                dependencies.packages,
            ));
        let notify_effects = ContentNotifyEffectsAttachment::new();
        let effects: Arc<dyn ContentNotifyEffects> = notify_effects.clone();
        Self {
            service: NativeContentService::new(access, dependencies.observer_death, effects,
                dependencies.observer_dispatch),
            notify_effects,
            cache_receiver: Mutex::new(None),
        }
    }

    pub fn service(&self) -> NativeContentService {
        self.service.clone()
    }

    /// ContentService constructor lines 318–338. Reuse one receiver object, Context dispatcher,
    /// Binder and default main Handler for both filters. The first registration survives a
    /// subsequent failure, as it does in ContextImpl/LoadedApk; no rollback unregister is added.
    pub fn complete_constructor(&self,
        context: &native_framework::native_activity_thread_runtime::NativeApplicationContext,
        thread: &native_framework::native_activity_thread_runtime::NativeSystemActivityThread,
        sources: &dyn ContentConstructorTailSources) -> Result<(), ContentError> {
        use native_framework::native_activity_thread_runtime::{NativeBroadcastReceiverObject, ReceiverRegistrationSpec};
        let service = self.service.clone();
        sources.install_sync_adapter_packages_provider(Arc::new(move |authority, user|
            service.get_sync_adapter_packages_for_authority_as_user(authority, user)))?;
        let object = NativeBroadcastReceiverObject::new(Box::new(ContentCacheReceiver(self.service.clone())));
        let receiver = Arc::new(thread.broadcast_receiver_in_context(context, &object, None)
            .map_err(|error| ContentError::Original(error.into_callback_failure()))?);
        let mut filter = native_framework::native_intent::IntentFilter::default();
        for action in ["android.intent.action.PACKAGE_ADDED", "android.intent.action.PACKAGE_CHANGED",
            "android.intent.action.PACKAGE_REMOVED", "android.intent.action.PACKAGE_DATA_CLEARED"] {
            filter.add_action(action);
        }
        filter.add_data_scheme("package");
        let registration = |filter| ReceiverRegistrationSpec { filter,
            package_name: context.package_name(), feature_id: None, receiver_id: None,
            required_permission: None, user_id: USER_ALL, flags: 0 };
        receiver.register_filter(registration(filter))
            .map_err(|error| ContentError::Original(error.into_callback_failure()))?;
        *self.cache_receiver.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(receiver.clone());
        let mut locale = native_framework::native_intent::IntentFilter::default();
        locale.add_action("android.intent.action.LOCALE_CHANGED");
        thread.register_additional_receiver_filter(&receiver, registration(locale))
            .map_err(|error| ContentError::Original(error.into_callback_failure()))?;
        self.service.attach_sync_api_access(sources.capture_sync_api_access()?)
    }

    /// The real SyncManager attaches here. mCache already belongs to service construction.
    pub fn notify_effects_attachment(&self) -> Arc<ContentNotifyEffectsAttachment> {
        Arc::clone(&self.notify_effects)
    }

    /// Binds SyncManager's real constructor to this ContentService's one mSyncManager slot.
    /// This performs no Sync construction: phase 550 or the original API call invokes it.
    /// Account/Context dependencies are captured by that constructor at their original owner
    /// boundaries. The host must not supply a constructor that merely reports readiness.
    pub fn attach_sync_manager_constructor(
        &self,
        constructor: Arc<dyn super::sync_lifecycle::ContentSyncManagerConstructor>,
        activity_manager: Arc<dyn ContentActivityManagerSource>,
        diagnostics: Arc<dyn ContentDiagnosticSink>,
    ) -> Result<(), ContentError> {
        let sync = super::sync_lifecycle::ContentSyncManagerLifecycle::new(constructor);
        self.notify_effects.attach(Arc::new(ProductionContentNotifyEffects::new(
            activity_manager, sync, diagnostics)))
    }
}

/// Stateless effects edge installed into the same `NativeContentService` as the access adapter.
pub struct ProductionContentNotifyEffects {
    activity_manager: Arc<dyn ContentActivityManagerSource>,
    sync: Arc<dyn ContentSyncEffectsSource>,
    diagnostics: Arc<dyn ContentDiagnosticSink>,
}

impl ProductionContentNotifyEffects {
    pub fn new(
        activity_manager: Arc<dyn ContentActivityManagerSource>,
        sync: Arc<dyn ContentSyncEffectsSource>,
        diagnostics: Arc<dyn ContentDiagnosticSink>,
    ) -> Self {
        Self {
            activity_manager,
            sync,
            diagnostics,
        }
    }

}

/// The one fully dependency-bound Native ContentService production composition.
///
/// Binder conversion and publication remain in the existing Native Content wire adapter and the
/// system_server host respectively. The host must retain this value for as long as the published
/// Binder can be reached. Calls re-enter every live owner and fail closed on unavailable facts;
/// construction is never permission, Package, User, AMS, SyncManager, cache, or URI-grant
/// readiness by itself.
pub struct NativeContentServiceProductionComposition {
    service: NativeContentService,
    notify_effects: Arc<ProductionContentNotifyEffects>,
}

impl NativeContentServiceProductionComposition {
    /// Binds all mandatory owner edges into one observer tree without publishing it.
    pub fn new(dependencies: NativeContentServiceProductionDependencies) -> Self {
        let NativeContentServiceProductionDependencies {
            binder_identity,
            users,
            cross_user_permissions,
            uri_grants,
            activity_manager,
            packages,
            observer_death,
            observer_dispatch,
            sync,
            diagnostics,
        } = dependencies;
        let access: Arc<dyn ContentAccessAuthority> =
            Arc::new(ProductionContentAccessAuthority::new(
                binder_identity,
                users,
                cross_user_permissions,
                uri_grants,
                Arc::clone(&activity_manager),
                Arc::clone(&packages),
            ));
        let notify_effects = Arc::new(ProductionContentNotifyEffects::new(
            activity_manager,
            sync,
            diagnostics,
        ));
        let effects: Arc<dyn ContentNotifyEffects> = notify_effects.clone();
        let service = NativeContentService::new(access, observer_death, effects, observer_dispatch);
        Self {
            service,
            notify_effects,
        }
    }

    /// Returns the sole service view to the existing Native Content Binder wire exporter.
    pub fn service(&self) -> NativeContentService {
        self.service.clone()
    }

    /// Returns the same SyncManager effects edge, without mirroring mCache.
    pub fn notify_effects(&self) -> Arc<ProductionContentNotifyEffects> {
        Arc::clone(&self.notify_effects)
    }
}

impl ContentNotifyEffects for ProductionContentNotifyEffects {
    fn sync_api_manager(&self) -> Result<Arc<dyn super::sync_lifecycle::ContentSyncManager>, ContentError> {
        self.sync.sync_api_manager()
    }
    fn sync_adapter_package_as_user(&self, account_type: &str, authority: &str,
        calling_uid: u32, user: i32) -> Result<Option<String>, ContentError> {
        self.sync.sync_adapter_package_as_user(account_type, authority, calling_uid, user)
    }
    #[cfg(target_os = "android")]
    fn add_status_change_listener(&self, mask: i32, uid: u32,
        observer: Arc<dyn native_framework::native_sync_status_observer_contract::SyncStatusObserver>)
        -> Result<(), ContentError> {
        self.sync.add_status_change_listener(mask, uid, observer)
    }
    #[cfg(target_os = "android")]
    fn remove_status_change_listener(&self, identity: u64) -> Result<(), ContentError> {
        self.sync.remove_status_change_listener(identity)
    }
    fn on_boot_phase(&self, phase: i32) -> Result<(), ContentError> {
        self.sync.on_boot_phase(phase)
    }
    fn on_start_user(&self, user: i32) -> Result<(), ContentError> {
        self.sync.on_start_user(user)
    }
    fn on_unlock_user(&self, user: i32) -> Result<(), ContentError> {
        self.sync.on_unlock_user(user)
    }
    fn on_stop_user(&self, user: i32) -> Result<(), ContentError> {
        self.sync.on_stop_user(user)
    }
    fn acquire_sync_manager(&self) -> Result<(), ContentError> {
        self.sync.acquire_sync_manager()
    }
    fn schedule_local_sync(
        &self,
        calling_user_id: i32,
        calling_uid: u32,
        calling_pid: i32,
        calling_package: &str,
        authority: &str,
    ) -> Result<(), ContentError> {
        let sync_exemption = self
            .activity_manager
            .sync_exemption_for_caller(calling_uid)
            .map_err(|detail| denied_unavailable("AMS sync exemption", detail))?;
        self.sync
            .schedule_local_sync(ContentLocalSyncRequest {
                calling_user_id,
                calling_uid,
                calling_pid,
                calling_package: calling_package.to_owned(),
                authority: authority.to_owned(),
                sync_exemption,
            })
    }


    fn diagnostic(&self, detail: &str) {
        self.diagnostics.record(detail);
    }
}

fn user_id_from_uid(uid: u32) -> i32 {
    (uid / PER_USER_RANGE) as i32
}

fn validate_access_uri(uri: &ContentUri) -> Result<(), ContentError> {
    // `ContentUri::parse` already enforces the canonical content scheme.  The framework client
    // projects an embedded `user@authority` into requested_user_id before Binder; accepting one at
    // this owner edge would permit conflicting routes.
    if uri.user_id_or(USER_NULL) != USER_NULL || uri.without_user_id()?.encoded() != uri.encoded() {
        return Err(ContentError::InvalidUri(
            "embedded URI user must be projected into the ContentService user argument".to_owned(),
        ));
    }
    Ok(())
}

fn denied_unavailable(owner: &str, detail: String) -> ContentError {
    // A missing implementation/owner is not an actual SecurityException for Settings to catch.
    ContentError::Operation(format!("{owner} unavailable: {detail}"))
}

fn cross_user_denial(uri: &ContentUri, uid: u32, allow_non_full: bool) -> ContentError {
    let permissions = if allow_non_full {
        "android.permission.INTERACT_ACROSS_USERS_FULL or android.permission.INTERACT_ACROSS_USERS"
    } else {
        "android.permission.INTERACT_ACROSS_USERS_FULL"
    };
    ContentError::PermissionDenied(format!(
        "No access to {}: neither user {uid} nor current process has {permissions}",
        uri.encoded()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Identity(ContentBinderCaller);

    impl ContentBinderIdentitySource for Identity {
        fn calling_identity(&self) -> Result<ContentBinderCaller, String> {
            Ok(self.0)
        }
    }

    struct Users;

    impl ContentUserSource for Users {
        fn current_user_id(&self) -> Result<i32, String> {
            Ok(10)
        }
    }

    struct Permissions {
        full: bool,
        non_full: bool,
    }

    impl ContentCrossUserPermissionSource for Permissions {
        fn has_interact_across_users_full(&self, _pid: i32, _uid: u32) -> Result<bool, String> {
            Ok(self.full)
        }

        fn has_interact_across_users(&self, _pid: i32, _uid: u32) -> Result<bool, String> {
            Ok(self.non_full)
        }
    }

    struct Grants(bool);

    impl ContentUriGrantsSource for Grants {
        fn check_uri_permission(
            &self,
            _uri: &ContentUri,
            _user_id: i32,
            _uid: u32,
            _mode: u32,
        ) -> Result<bool, String> {
            Ok(self.0)
        }
    }

    struct ActivityManager;

    impl ContentActivityManagerSource for ActivityManager {
        fn check_content_provider_access(
            &self,
            _authority: &str,
            _user_id: i32,
            _caller: ContentBinderCaller,
        ) -> Result<Option<String>, CallbackFailure> {
            Ok(None)
        }

        fn sync_exemption_for_caller(&self, _calling_uid: u32) -> Result<i32, String> {
            Ok(7)
        }
    }

    struct Packages;

    impl ContentPackageSource for Packages {
        fn provider_package_name(
            &self,
            authority: &str,
            _user_id: i32,
        ) -> Result<Option<String>, ContentError> {
            Ok((authority == "settings").then(|| "com.android.providers.settings".to_owned()))
        }
    }

    fn access(uid: u32, permissions: Permissions, grant: bool) -> ProductionContentAccessAuthority {
        ProductionContentAccessAuthority::new(
            Arc::new(Identity(ContentBinderCaller { pid: 41, uid })),
            Arc::new(Users),
            Arc::new(permissions),
            Arc::new(Grants(grant)),
            Arc::new(ActivityManager),
            Arc::new(Packages),
        )
    }

    #[test]
    fn cross_user_uri_grant_precedes_cross_user_permissions() {
        let access = access(
            10_123,
            Permissions {
                full: false,
                non_full: false,
            },
            true,
        );
        assert_eq!(
            access
                .resolve_incoming_user(
                    &ContentUri::parse("content://settings/secure").unwrap(),
                    41,
                    10_123,
                    MODE_READ,
                    true,
                    11,
                )
                .unwrap(),
            11
        );
    }

    #[test]
    fn user_all_requires_full_permission_even_when_a_uri_grant_exists() {
        let access = access(
            10_123,
            Permissions {
                full: false,
                non_full: true,
            },
            true,
        );
        assert!(matches!(
            access.resolve_incoming_user(
                &ContentUri::parse("content://settings/secure").unwrap(),
                41,
                10_123,
                MODE_READ,
                true,
                USER_ALL,
            ),
            Err(ContentError::PermissionDenied(_))
        ));
    }

    #[derive(Default)]
    struct Calls(Mutex<Vec<String>>);

    impl ContentSyncEffectsSource for Calls {
        fn on_start_user(&self, _: i32) -> Result<(), ContentError> { Ok(()) }
        fn on_unlock_user(&self, _: i32) -> Result<(), ContentError> { Ok(()) }
        fn on_stop_user(&self, _: i32) -> Result<(), ContentError> { Ok(()) }
        fn on_boot_phase(&self, phase: i32) -> Result<(), ContentError> {
            if phase == 550 { self.acquire_sync_manager()?; }
            self.0.lock().unwrap().push(format!("phase:{phase}"));
            Ok(())
        }
        fn acquire_sync_manager(&self) -> Result<(), ContentError> {
            self.0.lock().unwrap().push("getSyncManager".to_owned());
            Ok(())
        }
        fn schedule_local_sync(&self, request: ContentLocalSyncRequest) -> Result<(), ContentError> {
            self.0.lock().unwrap().push(format!(
                "sync:{}:{}:{}",
                request.calling_package, request.authority, request.sync_exemption
            ));
            Ok(())
        }
    }

    impl ContentDiagnosticSink for Calls {
        fn record(&self, detail: &str) {
            self.0.lock().unwrap().push(format!("diagnostic:{detail}"));
        }
    }

    #[test]
    fn effects_preserve_attribution_and_acquire_the_sync_owner() {
        let calls = Arc::new(Calls::default());
        let effects = ProductionContentNotifyEffects::new(
            Arc::new(ActivityManager),
            calls.clone(),
            calls.clone(),
        );
        effects.acquire_sync_manager().unwrap();
        effects
            .schedule_local_sync(0, 10_123, 41, "com.example", "settings")
            .unwrap();
        assert_eq!(
            *calls.0.lock().unwrap(),
            vec![
                "getSyncManager",
                "sync:com.example:settings:7",
            ]
        );
    }
}
