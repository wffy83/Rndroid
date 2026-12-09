// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/services/core/java/com/android/server/notification/ManagedServices.java
// Copyright (c) 2014, The Android Open Source Project

//! ManagedServices' constructor, approval, policy and binding operations. The original subclass
//! supplies mMutex: inherited connections and onServiceRemovedLocked state use that same monitor.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{DeathRecipient, ExceptionCode, FromIBinder, IBinder, SpIBinder, Status, StatusCode, Strong};
use binder::unstable_api::AsNative;
use native_framework::native_intent::Utf16ComponentName;
use std::sync::{Arc, Mutex, Weak};

#[path = "managed_approvals.rs"]
pub mod approvals;
mod managed_policy;
pub use managed_policy::{PolicyReadError, XmlHooks};
mod managed_bindings;
pub use managed_bindings::BindingOwner;

/// Original ManagedServices.Config, selected by the concrete owner during construction.
pub struct Config {
    /// Concrete subclass diagnostic tag (original getClass().getSimpleName()).
    pub tag: &'static str,
    /// Human-readable diagnostic caption.
    pub caption: &'static str,
    /// Service Intent action.
    pub service_interface: &'static str,
    /// Primary secure setting, null for ConditionProviders.
    pub secure_setting: Option<&'static str>,
    /// Secondary secure setting.
    pub secondary_setting: Option<&'static str>,
    /// Policy section name.
    pub xml_tag: &'static str,
    /// Permission required on the bound service.
    pub bind_permission: &'static str,
    /// Settings Intent action.
    pub settings_action: &'static str,
    /// Framework resource identifier, not a resolved string.
    pub client_label: u32,
}

/// NMS's shared ManagedServices.UserProfiles instance. Its constructor does not query users;
/// the later original updateCache operation populates these records, not a synthetic user 0.
#[derive(Default)]
pub struct UserProfiles {
    profiles: Mutex<std::collections::BTreeMap<i32,
        native_user_service_aidl::aidl::com::android::server::pm::nativeuser::NativeUserRecord::NativeUserRecord>>,
}
impl UserProfiles {
    /// Original updateCache: nullable UserManager first, then checked AMS current/target user
    /// and User.getProfiles(false). Failure leaves the prior cache untouched.
    pub fn update_cache(&self, context: &native_framework::native_context_impl::NativeApplicationContext) -> binder::Result<()> {
        if let Some(manager) = context.user_manager()? {
            let user = native_framework::native_activity_manager_framework_client::current_user_id()?;
            let profiles = manager.profiles(user)?;
            let mut current = self.profiles.lock().unwrap_or_else(|e| e.into_inner());
            current.clear();
            for profile in profiles { current.insert(profile.id, profile); }
        }
        Ok(())
    }
    /// SparseArray key order from the actual current cache.
    pub fn current_profile_ids(&self) -> Vec<i32> {
        self.profiles.lock().unwrap_or_else(|e| e.into_inner()).keys().copied().collect()
    }
    /// Tests membership in the same current-profile cache used by ManagedServices.
    pub fn is_current_profile(&self, id: i32) -> bool {
        self.profiles.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&id)
    }

    /// UserInfo.isManagedProfile/isCloneProfile, read from the cached UserManager record.
    pub fn is_profile_user(&self, id: i32) -> bool {
        self.profiles.lock().unwrap_or_else(|e| e.into_inner()).get(&id).map_or(false, |user| {
            matches!(user.userType.as_str(),
                "android.os.usertype.profile.MANAGED" | "android.os.usertype.profile.CLONE")
        })
    }
}

/// Original inherited constructor fields. The concrete owner continues to own mMutex and
/// service/approval state; this component does not create another lock around those fields.
pub struct ContextFields {
    use_xml: std::sync::atomic::AtomicBool,
    /// Original final DEBUG, captured for this concrete ManagedServices instance.
    pub debug: bool,
    /// Original Context, not the UserManager's independently selected Application Context.
    pub context: native_framework::native_context_impl::NativeApplicationContext,
    /// One new synchronous Handler on the process main Looper, not an additional thread.
    pub handler: native_framework::native_handler_runtime::Handler,
    /// Shared NMS profile cache, not one cache per concrete ManagedServices subclass.
    pub user_profiles: Arc<UserProfiles>,
    /// The caller's original AppGlobals PackageManager reference; null is not repaired here.
    pub package_manager: Option<native_framework::native_package_client::NativePackageClient>,
    /// Original Context-local fetcher result; absence remains nullable until actual use.
    pub user_manager: Option<native_framework::native_context_impl::NativeContextUserManager>,
    /// Concrete owner's original configuration.
    pub config: Config,
    /// Context's existing ActivityThread, supplied by composition, never another host instance.
    pub activity_thread: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>,
    snoozing: Mutex<std::collections::BTreeMap<i32, Vec<Utf16ComponentName>>>,
}
impl ContextFields {
    /// queryPackageForServices uses Context PackageManager, not the constructor's mPm field.
    /// Retains every Package result for permission filtering, then ArraySet component identity.
    pub fn query_package_for_services(&self, package: Option<&[u16]>, user: i32)
        -> binder::Result<Vec<Utf16ComponentName>> {
        self.query_package_for_services_with_extra_flags(package, 0, user)
    }

    /// The inherited three-argument overload passes its explicit extraFlags into the same
    /// Context PackageManager query. Assistant default selection is the reached caller with
    /// both direct-boot bits; ordinary ManagedServices queries retain the zero default.
    pub fn query_package_for_services_with_extra_flags(&self, package: Option<&[u16]>,
        extra_flags: i32, user: i32) -> binder::Result<Vec<Utf16ComponentName>> {
        let manager = self.context.package_manager()?.ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("PackageManager is null")))?;
        let services = manager.system_service_components_with_extra_flags(
            self.config.service_interface, package.filter(|name| !name.is_empty()), user,
            extra_flags)?;
        let mut components = Vec::new();
        for service in services {
            if service.permission.as_deref() != Some(self.config.bind_permission) {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, self.config.tag,
                    &format!("Skipping {} service {}/{}: it does not require the permission {}",
                        self.config.caption, service.packageName, service.className, self.config.bind_permission));
                continue;
            }
            let component = Utf16ComponentName::from_utf16(service.packageName.to_utf16_vec(),
                service.className.to_utf16_vec());
            if !components.contains(&component) { components.push(component); }
        }
        let hash = |value: &[u16]| value.iter().fold(0_i32, |h, c| h.wrapping_mul(31).wrapping_add(i32::from(*c)));
        components.sort_by_key(|c| hash(c.package_utf16()).wrapping_add(hash(c.class_utf16())));
        Ok(components)
    }

    /// getServiceInfo uses the original constructor-supplied AppGlobals Package Binder.
    pub fn service_info(&self, component: &Utf16ComponentName, user: i32)
        -> binder::Result<Option<native_framework::native_package_client::ServiceComponent>> {
        let manager = self.package_manager.as_ref().ok_or_else(|| binder::Status::new_exception_str(
            binder::ExceptionCode::NULL_POINTER, Some("IPackageManager is null")))?;
        manager.system_service_component(component.package_utf16(), component.class_utf16(), user)
    }
    /// Field-initializer Handler precedes constructor-body Context/UserManager work.
    pub fn new(context: native_framework::native_context_impl::NativeApplicationContext,
        user_profiles: Arc<UserProfiles>, package_manager: Option<native_framework::native_package_client::NativePackageClient>,
        config: Config, activity_thread: Arc<native_framework::native_activity_thread_runtime::NativeSystemActivityThread>) -> binder::Result<Self> {
        let debug = native_framework::native_log_output::is_loggable(config.tag, 3);
        let handler = native_framework::native_handler_runtime::Looper::main_handler()
            .ok_or_else(|| Status::new_exception_str(ExceptionCode::NULL_POINTER,
                Some("looper must not be null")))?;
        let user_manager = context.user_manager()?;
        Ok(Self { debug, context, handler, user_profiles, package_manager, user_manager, config, activity_thread,
            snoozing: Mutex::new(std::collections::BTreeMap::new()),
            use_xml: std::sync::atomic::AtomicBool::new(false) })
    }
    /// Original mUseXml; set by accepted listings even when their user is absent.
    pub fn uses_xml(&self) -> bool { self.use_xml.load(std::sync::atomic::Ordering::Relaxed) }
}

/// Original ManagedServiceInfo for injected system interfaces and Context-bound services.
pub struct ManagedServiceInfo<I: FromIBinder + ?Sized> {
    /// Retains the original typed interface, including local Binder direct-call behavior.
    pub service: Strong<I>,
    /// Original component, without normalization or authority migration.
    pub component: Utf16ComponentName,
    /// Registration user, not a recomputed Binder caller user.
    pub user_id: i32,
    /// Registration uid supplied by the system owner.
    pub uid: i32,
    /// CUR_DEVELOPMENT for injected system interfaces; Package ApplicationInfo value for binds.
    pub target_sdk: i32,
    /// Original isSystem; ordinary Context registrations are not system-interface injections.
    pub is_system: bool,
    /// Original nullable ServiceConnection, absent for injected system interfaces.
    pub connection: Option<native_framework::native_context_impl::NativeServiceConnection>,
    // ManagedServiceInfo is an inner class of its creating ManagedServices. A guest listener
    // retains this *same* info from NotificationAssistants, including its original owner.
    owner_identity: Arc<()>,
    owner_enabled_component: Option<Arc<dyn Fn(&Utf16ComponentName) -> bool + Send + Sync>>,
    death: Mutex<Option<DeathRecipient>>,
}

impl<I: FromIBinder + ?Sized> ManagedServiceInfo<I> {
    /// Original ManagedServiceInfo.toString fields at the logger call. Native Binder's own
    /// lease identity replaces only the Java IInterface object-rendering mechanism; it does
    /// not invent a second service ID or omit the actual service/connection identity.
    pub fn log_description_utf16(&self) -> Vec<u16> {
        let mut text: Vec<u16> = "ManagedServiceInfo[component=".to_utf16_vec();
        text.extend(self.component.java_to_string_utf16());
        let service = self.service.as_binder();
        text.extend(format!(",userid={},isSystem={},targetSdkVersion={},connection={},service=SpIBinder@{:p}]",
            self.user_id, self.is_system, self.target_sdk,
            if self.connection.is_some() { "<connection>" } else { "null" },
            service.as_native()).encode_utf16());
        text
    }

    /// The creating ManagedServices, not a guest list, owns the enabled-components decision.
    pub fn is_enabled_for_current_profiles(&self) -> bool {
        self.is_system || (self.connection.is_some() && self.owner_enabled_component.as_ref()
            .map_or(false, |enabled| enabled(&self.component)))
    }
}

/// Original mServices storage, composed into the real owner's mMutex-protected state.
/// No mutex or process-wide registry is created by this component.
pub struct ServiceList<I: FromIBinder + ?Sized> {
    owner_identity: Arc<()>,
    services: Vec<Arc<ManagedServiceInfo<I>>>,
    tag: String,
    bound: Vec<(Utf16ComponentName, i32)>,
    rebinding: Vec<(Utf16ComponentName, i32)>,
    enabled_components: Vec<Utf16ComponentName>,
    enabled_packages: Vec<Vec<u16>>,
}

impl<I: FromIBinder + ?Sized + 'static> ServiceList<I> {
    /// The tag is the original concrete ManagedServices owner's simple class name.
    pub fn new(tag: &str) -> Self { Self { owner_identity: Arc::new(()), services: Vec::new(), tag: tag.to_owned(),
        bound: Vec::new(), rebinding: Vec::new(), enabled_components: Vec::new(), enabled_packages: Vec::new() } }

    /// Caller runs onServiceRemovedLocked under the original owner monitor.
    pub fn remove_at_locked(&mut self, index: usize) -> Arc<ManagedServiceInfo<I>> { self.services.remove(index) }

    /// Iterates the original insertion order while the containing owner retains mMutex.
    pub fn services(&self) -> &[Arc<ManagedServiceInfo<I>>] { &self.services }

    /// `ManagedServiceInfo.isEnabledForCurrentProfiles` reads this owner's existing enabled
    /// component set; token membership alone does not grant Assistant same-user access.
    pub fn is_enabled_component(&self, component: &Utf16ComponentName) -> bool {
        self.enabled_components.contains(component)
    }

    /// Original mEnabledServicesPackageNames membership under its enclosing monitor.
    pub fn is_enabled_package(&self, package: &[u16]) -> bool {
        self.enabled_packages.iter().any(|enabled| enabled == package)
    }

    /// `ManagedServiceInfo.isGuest(host)` compares the original creating owner, not Binder,
    /// component, connection, or a copied approval record.
    pub fn is_guest(&self, info: &ManagedServiceInfo<I>) -> bool {
        !Arc::ptr_eq(&self.owner_identity, &info.owner_identity)
    }

    /// `registerGuestService` links and appends the Assistant's exact ManagedServiceInfo to
    /// the Listener list. Binder death still calls its original Assistant owner; Listener
    /// removal must not unbind the Assistant's ServiceConnection.
    pub fn register_guest_locked(&mut self, info: Arc<ManagedServiceInfo<I>>)
        -> Result<Option<Arc<ManagedServiceInfo<I>>>, StatusCode> {
        if let Some(death) = info.death.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            match info.service.as_binder().link_to_death(death) {
                Ok(()) => {}
                Err(StatusCode::DEAD_OBJECT | StatusCode::FAILED_TRANSACTION) => return Ok(None),
                Err(error) => return Err(error),
            }
        }
        self.services.push(info.clone());
        Ok(Some(info))
    }

    /// registerServiceImpl under mMutex. The death callback must enter that same owner's
    /// removeServiceImpl, not unbind/reconnect. It should retain the owner weakly to avoid a
    /// Native ownership cycle. Caller runs onServiceAdded only after releasing mMutex.
    pub fn register_system_locked(&mut self, service: Strong<I>, component: Utf16ComponentName,
        user_id: i32, uid: i32,
        on_death: impl Fn(&ManagedServiceInfo<I>) + Send + Sync + 'static)
        -> Result<Option<Arc<ManagedServiceInfo<I>>>, StatusCode> {
        self.register_locked(service, component, user_id, uid, 10000, true, None, None, on_death)
    }

    #[allow(clippy::too_many_arguments)]
    fn register_locked(&mut self, service: Strong<I>, component: Utf16ComponentName,
        user_id: i32, uid: i32, target_sdk: i32, is_system: bool,
        connection: Option<native_framework::native_context_impl::NativeServiceConnection>,
        owner_enabled_component: Option<Arc<dyn Fn(&Utf16ComponentName) -> bool + Send + Sync>>,
        on_death: impl Fn(&ManagedServiceInfo<I>) + Send + Sync + 'static)
        -> Result<Option<Arc<ManagedServiceInfo<I>>>, StatusCode> {
        let remote = service.as_binder().is_remote();
        let info = Arc::new_cyclic(|weak: &Weak<ManagedServiceInfo<I>>| {
            let weak = weak.clone();
            let death = remote.then(|| DeathRecipient::new(move || {
                if let Some(info) = weak.upgrade() { on_death(&info); }
            }));
            ManagedServiceInfo { service, component, user_id, uid, target_sdk, is_system, connection,
                owner_identity: self.owner_identity.clone(),
                owner_enabled_component,
                death: Mutex::new(death) }
        });
        {
            let mut death = info.death.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(death) = death.as_mut() {
                // Java local Binder.linkToDeath is a successful no-op. The NDK operation
                // rejects local objects, so only real remote proxies enter it.
                match info.service.as_binder().link_to_death(death) {
                    Ok(()) => {}
                    Err(StatusCode::DEAD_OBJECT | StatusCode::FAILED_TRANSACTION) => return Ok(None),
                    // Java's registerServiceImpl catches RemoteException, not security,
                    // allocation or other local/runtime errors from linkToDeath.
                    Err(error) => return Err(error),
                }
            }
        }
        self.services.push(info.clone());
        Ok(Some(info))
    }

    /// removeServiceImpl removes every same-Binder/same-user entry, last to first. Each original
    /// onServiceRemovedLocked hook runs before the next removal and while mMutex is still held.
    /// Returns the earliest matching entry, as the original loop's final assignment does.
    pub fn remove_service_locked(&mut self, service: &SpIBinder, user_id: i32,
        mut on_removed: impl FnMut(&ManagedServiceInfo<I>)) -> Option<Arc<ManagedServiceInfo<I>>> {
        let mut removed = None;
        for index in (0..self.services.len()).rev() {
            let info = &self.services[index];
            if info.user_id != user_id || info.service.as_binder() != *service { continue; }
            native_framework::native_log_output::debug(native_framework::native_log_output::SYSTEM, &self.tag,
                &format!("Removing active service ComponentInfo{{{}}}",
                    String::from_utf16_lossy(&info.component.flatten_utf16())));
            let info = self.services.remove(index);
            on_removed(&info);
            removed = Some(info);
        }
        removed
    }
}
