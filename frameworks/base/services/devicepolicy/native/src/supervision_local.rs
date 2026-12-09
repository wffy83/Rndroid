// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DPMS's one process-local `DevicePolicyManagerInternal` service.
//!
//! The same-platform table carries no state. The accepted LocalServices reference retains this exact DPMS
//! authority, constructor-sampled feature bit and observed Constants, never a second owner map.


use crate::native_device_policy_internal_client::{DevicePolicyManagerInternalTable,
    CrossProfileWidgetProvidersChangeListener, WidgetPolicyView};
#[cfg(not(target_os = "android"))]
use crate::native_device_policy_internal_client::publish_device_policy_manager_internal;
use crate::native_device_policy_state::DevicePolicyAuthority;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};

pub(in crate::native_device_policy_service) type ResourceString = dyn Fn() -> Result<String, native_handler_runtime::CallbackFailure> + Send + Sync;

/// DevicePolicyConstants' KeyValueListParser bit. A malformed pair clears the whole parser and
/// selects the original `false` default; later duplicate keys replace earlier ones.
pub fn use_test_admin_from_constants(settings: Option<&str>) -> bool {
    let Some(settings) = settings else { return false; };
    let mut value = None;
    let mut pairs = settings.split(',').peekable();
    while let Some(pair) = pairs.next() {
        if pair.is_empty() && pairs.peek().is_none() { break; }
        let Some((name, raw)) = pair.split_once('=') else {
            log::error!("Bad device policy settings: {settings}");
            return false;
        };
        if name.trim_matches(|character: char| character <= '\u{20}')
            == "use_test_admin_as_supervision_component" {
            value = Some(raw.trim_matches(|character: char| character <= '\u{20}'));
        }
    }
    value.map_or(false, |raw| raw.eq_ignore_ascii_case("true"))
}

pub struct DevicePolicyConstantsState {
    use_test_admin: AtomicBool,
}

impl DevicePolicyConstantsState {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { use_test_admin: AtomicBool::new(false) })
    }

    /// Invoked for the constructor's first Settings read and every registered observer turn.
    pub fn observe_settings(&self, settings: Option<&str>) {
        self.use_test_admin.store(use_test_admin_from_constants(settings), Ordering::Release);
    }

    fn use_test_admin(&self) -> bool { self.use_test_admin.load(Ordering::Acquire) }
}

pub struct DevicePolicySupervisionLocal {
    authority: Arc<DevicePolicyAuthority>,
    has_device_admin_feature: bool,
    constants: Arc<DevicePolicyConstantsState>,
    default_component: Arc<ResourceString>,
    system_supervision_package: Arc<ResourceString>,
    // Original nullable LocalService.mWidgetProviderListeners. No replay,
    // RemoteCallbackList, death subscription or global listener registry.
    widget_provider_listeners: Mutex<Option<Vec<Arc<dyn CrossProfileWidgetProvidersChangeListener>>>>,
}

struct WidgetPolicy {
    authority: Arc<DevicePolicyAuthority>,
    local: Weak<DevicePolicySupervisionLocal>,
}
impl WidgetPolicyView for WidgetPolicy {
    fn provider_allowed(&self, profile: i32, package: &str)
        -> Result<bool, native_handler_runtime::CallbackFailure> {
        self.authority.cross_profile_widget_provider_contains(profile, package)
            .map_err(native_handler_runtime::CallbackFailure::new)
    }
    fn add_listener(&self, listener: Arc<dyn CrossProfileWidgetProvidersChangeListener>)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        let local = self.local.upgrade().ok_or_else(|| native_handler_runtime::CallbackFailure::new(
            std::io::Error::new(std::io::ErrorKind::InvalidData,
                "actual DPMS LocalService retired before Widget listener registration")))?;
        self.authority.with_local_widget_listener_lock(|| {
            let mut field = local.widget_provider_listeners.lock().unwrap_or_else(|error| error.into_inner());
            let listeners = field.get_or_insert_with(Vec::new);
            if !listeners.iter().any(|existing| std::ptr::eq(
                Arc::as_ptr(existing) as *const (), Arc::as_ptr(&listener) as *const ())) {
                listeners.push(listener);
            }
        });
        Ok(())
    }
}

impl DevicePolicySupervisionLocal {
    /// Original LocalService.getDevicePolicyCache: the DPMS instance, never a new cache.
    pub fn device_policy_cache(&self) -> Arc<crate::native_device_policy_state::DevicePolicyCache> {
        self.authority.policy_cache()
    }

    pub(in crate::native_device_policy_service) fn new(authority: Arc<DevicePolicyAuthority>, has_device_admin_feature: bool,
        constants: Arc<DevicePolicyConstantsState>,
        default_component: Arc<ResourceString>, system_supervision_package: Arc<ResourceString>)
        -> Arc<Self> {
        Arc::new(Self { authority, has_device_admin_feature, constants, default_component,
            system_supervision_package, widget_provider_listeners: Mutex::new(None) })
    }

    /// `LocalServices.addService` occurs only after DPMS's three receiver registrations.
    pub fn publish(self: &Arc<Self>) -> Result<(), String> {
        unsafe extern "C" fn release(context: *mut c_void) {
            drop(Arc::from_raw(context.cast::<DevicePolicySupervisionLocal>()));
        }
        unsafe fn has_supervision(context: *mut c_void, user_id: i32)
            -> Result<bool, native_handler_runtime::CallbackFailure> {
            let owner = &*context.cast::<DevicePolicySupervisionLocal>();
            owner.authority.supervision_component_for_local_service(user_id,
                owner.has_device_admin_feature, owner.constants.use_test_admin(),
                || (owner.default_component)(), || (owner.system_supervision_package)())
                .map(|component| component.is_some())
        }
        unsafe fn owner_in_calling_user(context: *mut c_void, package: Option<&str>)
            -> Result<bool, native_handler_runtime::CallbackFailure> {
            #[cfg(target_os = "android")]
            use native_framework::native_binder_process as calling_identity;
            #[cfg(not(target_os = "android"))]
            use native_binder_process as calling_identity;
            let owner = &*context.cast::<DevicePolicySupervisionLocal>();
            // getDeviceOwnerComponent(true) and getProfileOwnerAsUser both
            // return null before any further work when this ctor flag is off.
            if !owner.has_device_admin_feature { return Ok(false); }
            let caller = crate::native_device_policy_state::DevicePolicyCaller {
                uid: calling_identity::calling_uid(),
                pid: calling_identity::calling_pid(),
            };
            let device = owner.authority.device_owner_component_on_calling_user(caller);
            if let Some(component) = device {
                let package = package.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                if package == component.package_name() { return Ok(true); }
            }
            // This is the same caller's user. Original cross-user predicates
            // short-circuit true without a permission query, then the SAME
            // Owners lock is reacquired, not a combined owner snapshot.
            let profile = owner.authority.profile_owner_component_for_local_service(caller.user_id());
            if let Some(component) = profile {
                let package = package.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                return Ok(package == component.package_name());
            }
            Ok(false)
        }
        unsafe fn widget_policy(context: *mut c_void) -> Arc<dyn WidgetPolicyView> {
            // The LocalServices lookup keeps this actual Arc live. Acquire a
            // temporary SAME allocation lease solely to capture its weak edge.
            Arc::increment_strong_count(context.cast::<DevicePolicySupervisionLocal>());
            let local = Arc::from_raw(context.cast::<DevicePolicySupervisionLocal>());
            Arc::new(WidgetPolicy { authority: local.authority.clone(), local: Arc::downgrade(&local) })
        }
        unsafe fn active_profile_owner(context: *mut c_void, uid: i32)
            -> Result<bool, native_handler_runtime::CallbackFailure> {
            let owner = &*context.cast::<DevicePolicySupervisionLocal>();
            owner.authority.is_active_profile_owner_uid(uid, owner.has_device_admin_feature)
        }
        unsafe fn active_device_owner(context: *mut c_void, uid: i32)
            -> Result<bool, native_handler_runtime::CallbackFailure> {
            let owner = &*context.cast::<DevicePolicySupervisionLocal>();
            owner.authority.is_active_device_owner_uid(uid)
        }
        static TABLE: DevicePolicyManagerInternalTable = DevicePolicyManagerInternalTable {
            has_supervision_component: has_supervision,
            is_device_or_profile_owner_in_calling_user: owner_in_calling_user,
            widget_policy,
            is_active_profile_owner: active_profile_owner,
            is_active_device_owner: active_device_owner,
        };
        let context = Arc::into_raw(Arc::clone(self)).cast_mut().cast();
        #[cfg(target_os = "android")]
        {
            // The original LocalService retains the same DPMS cache, not a cache snapshot.
            // LocalServices owns both the Record and this platform-only typed projection.
            let cache: Arc<dyn native_framework::native_device_policy_cache::DevicePolicyCacheReader> =
                self.device_policy_cache();
            let status = unsafe { native_framework::native_local_services::
                add_device_policy_manager_internal(context,
                    (&TABLE as *const DevicePolicyManagerInternalTable).cast(), release, cache) };
            if status == 0 { Ok(()) } else {
                // The original Record consumes context on rejection as well as success.
                Err(format!("DevicePolicyManagerInternal LocalServices publication failed: {status}"))
            }
        }
        #[cfg(not(target_os = "android"))]
        { unsafe { publish_device_policy_manager_internal(context, &TABLE, release) }
            .map_err(|error| error.to_string()) }
    }
}
