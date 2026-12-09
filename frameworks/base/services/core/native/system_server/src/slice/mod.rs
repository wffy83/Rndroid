// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SliceManagerService's original Binder entry points, permissions and pinned state.
mod permissions;
pub(crate) mod integration;
mod pinned;
mod records;

use binder::{binder_impl::BorrowedParcel, BinderFeatures, SpIBinder, StatusCode};
use native_binder_constructor_sdk::{new_attached_rooted_generated, BinderImplementation};
use native_framework::{native_binder_process as identity,
    native_context_impl::NativeApplicationContext,
    native_slice_manager::{wire, SpecArray, UriArray, UriValue},
    native_uri::Uri, native_user_handle};
use native_framework::native_handler_runtime::{CallbackFailure, Handler};
use crate::native_service_thread::ServiceThread;
use permissions::Permissions;
use pinned::PinnedSlices;
use records::PackageUser;
use std::{collections::BTreeMap, error::Error, sync::{Arc, Mutex, MutexGuard}};

type Result<T> = std::result::Result<T, CallbackFailure>;
const CONTENT: &[u16] = &[99, 111, 110, 116, 101, 110, 116];
const MANAGE_SLICE_PERMISSIONS: &str = "android.permission.MANAGE_SLICE_PERMISSIONS";
const INTERACT_ACROSS_USERS_FULL: &str = "android.permission.INTERACT_ACROSS_USERS_FULL";
const PERMISSION_GRANTED: i32 = 0;
const PERMISSION_DENIED: i32 = -1;

/// Same platform services used by SliceManagerService's original Context and LocalServices.
pub trait SliceDependencies: Send + Sync + 'static {
    /// AppOpsManager.checkPackage against the live Binder caller.
    fn verify_package(&self, uid: u32, package: &str) -> Result<()>;
    /// PackageManager.getPackagesForUid using the original caller's package visibility.
    fn packages_for_uid(&self, uid: i32) -> Result<Option<Vec<String>>>;
    /// PackageManager.resolveContentProviderAsUser under cleared identity.
    fn resolve_provider_package(&self, authority: &str, user: i32) -> Result<Option<String>>;
    /// Original Context.checkPermission for the Binder caller or explicit delegated identity.
    fn check_permission(&self, permission: &str, pid: i32, uid: i32) -> Result<bool>;
    /// AssistUtils.getAssistComponentForUser package from Settings.Secure.
    fn assistant_package(&self, user: i32) -> Result<Option<String>>;
    /// PackageManagerInternal.getHomeActivitiesAsUser, including the system fallback.
    fn home_packages(&self, user: i32) -> Result<HomePackages>;
    /// UsageStatsManagerInternal.reportEvent on the original service Handler.
    fn report_pin(&self, provider: &str, user: i32, privileged_host: bool) -> Result<()>;
    /// The original ContentResolver notification, under the system-server identity.
    fn notify_permission_change(&self, uri: &Uri) -> Result<()>;
}

/// Results of the original PackageManagerInternal Home query.
pub struct HomePackages {
    /// Explicit default, eligible for the original role-invalidated cache.
    pub default: Option<String>,
    /// Highest priority system Home in the absence of a default.
    pub fallback: Option<String>,
}

#[derive(Default)]
struct RoleCache {
    default_home: Option<String>,
    match_home: BTreeMap<i32, String>,
    match_assistant: BTreeMap<i32, String>,
}

pub(crate) struct Roles {
    dependencies: Arc<dyn SliceDependencies>,
    cache: Mutex<RoleCache>,
}

impl Roles {
    fn new(dependencies: Arc<dyn SliceDependencies>) -> Self {
        Self { dependencies, cache: Mutex::new(RoleCache::default()) }
    }

    fn is_default_home(&self, package: &str, user: i32) -> Result<bool> {
        let cached_default = {
            let cache = lock(&self.cache);
            if cache.match_home.get(&user).is_some_and(|name| name == package) {
                return Ok(true);
            }
            cache.default_home.clone()
        };
        let detected = match cached_default {
            Some(name) => Some(name),
            None => {
                let found = clean_identity(|| self.dependencies.home_packages(user))?;
                lock(&self.cache).default_home = found.default.clone();
                found.default.or(found.fallback)
            }
        };
        let matched = detected.as_deref() == Some(package);
        let mut cache = lock(&self.cache);
        if let Some(name) = detected {
            cache.match_home.insert(user, name);
        } else {
            cache.match_home.remove(&user);
        }
        Ok(matched)
    }

    fn is_assistant(&self, package: &str, user: i32) -> Result<bool> {
        if lock(&self.cache).match_assistant.get(&user).is_some_and(|name| name == package) {
            return Ok(true);
        }
        let detected = self.dependencies.assistant_package(user)?;
        let matched = detected.as_deref() == Some(package);
        let mut cache = lock(&self.cache);
        if let Some(name) = detected {
            cache.match_assistant.insert(user, name);
        } else {
            cache.match_assistant.remove(&user);
        }
        Ok(matched)
    }

    pub(crate) fn report_pin(&self, host: &str, provider: &str, user: i32) -> Result<()> {
        let privileged = self.is_assistant(host, user)? || self.is_default_home(host, user)?;
        self.dependencies.report_pin(provider, user, privileged)
    }
}

struct SliceAddress {
    authority: Option<Vec<u16>>,
    user: i32,
}

impl SliceAddress {
    fn read(uri: &Uri, default_user: i32) -> Result<Self> {
        let Some(mut authority) = uri.authority()? else {
            return Ok(Self { authority: None, user: default_user });
        };
        let user = match authority.iter().rposition(|value| *value == u16::from(b'@')) {
            Some(separator) => {
                let user = String::from_utf16_lossy(&authority[..separator]).parse();
                authority.drain(..=separator);
                match user {
                    Ok(user) => user,
                    Err(error) => {
                        use native_framework::native_log_output as log;
                        log::warning_record(log::SYSTEM, "ContentProvider", &format!("Error parsing userId: {error}"));
                        -10000
                    }
                }
            }
            None => default_user,
        };
        Ok(Self { authority: Some(authority), user })
    }

    fn without_user(&self, uri: &Uri) -> Arc<Uri> {
        Arc::new(uri.with_authority(self.authority.as_deref()))
    }

    fn with_user(uri: Arc<Uri>, user: i32) -> Result<Arc<Uri>> {
        if user == -2 || uri.scheme() != Some(CONTENT)
            || uri.user_info()?.is_some_and(|info| !info.is_empty()) {
            return Ok(uri);
        }
        let mut authority: Vec<_> = format!("{user}@").encode_utf16().collect();
        authority.extend(uri.encoded_authority().unwrap_or_else(|| "null".encode_utf16().collect()));
        Ok(Arc::new(uri.with_encoded_authority(Some(&authority))))
    }

    fn authority_name(&self) -> Option<String> {
        self.authority.as_ref().map(|authority| String::from_utf16_lossy(authority))
    }
}

#[derive(Clone, Copy)]
struct Caller {
    uid: u32,
    pid: i32,
    user: i32,
}

impl Caller {
    fn current() -> Self {
        let uid = identity::calling_uid();
        Self { uid, pid: identity::calling_pid(), user: native_user_handle::get_user_id(uid as i32) }
    }
}

/// The original system-server SliceManagerService and its one ServiceThread.
pub struct SliceManagerService {
    pins: Arc<PinnedSlices>,
    permissions: Arc<Permissions>,
    roles: Arc<Roles>,
    handler: Handler,
    thread: ServiceThread,
}

impl SliceManagerService {
    /// Constructs the service on its original background Handler and retains the real system Context
    /// resolver. The SystemService lifecycle is responsible for original receiver/role subscription.
    pub fn start(context: &NativeApplicationContext, dependencies: Arc<dyn SliceDependencies>)
        -> Result<Arc<Self>> {
        use native_framework::native_handler_runtime::THREAD_PRIORITY_BACKGROUND;
        let thread = ServiceThread::start("SliceManagerService", THREAD_PRIORITY_BACKGROUND, true)
            .map_err(callback)?;
        let handler = thread.create_handler(false);
        let context_state = (|| {
            let main = context.main_thread_handler().map_err(callback)?;
            let resolver = context.content_resolver().map_err(|error| callback(std::io::Error::other(error)))?;
            Ok::<_, CallbackFailure>((main, resolver))
        })();
        let (main, resolver) = match context_state {
            Ok(state) => state,
            Err(error) => {
                let _ = thread.quit(false);
                return Err(error);
            }
        };
        let roles = Arc::new(Roles::new(dependencies));
        let pins = PinnedSlices::new(resolver, &handler, &main, roles.clone());
        let permission_handler = thread.create_handler(false);
        let permissions = Permissions::new(&permission_handler, "/data/system/slice".into());
        Ok(Arc::new(Self { pins, permissions, roles, handler, thread }))
    }

    /// Original generated Stub built by the Framework Binder owner.
    pub fn binder(self: &Arc<Self>, context: &NativeApplicationContext) -> Result<SpIBinder> {
        let context = context.for_application_attach();
        new_attached_rooted_generated(Stub(Arc::clone(self)), BinderFeatures::default(), context.object.as_reference(),
            wire::DESCRIPTOR, "com.android.server.slice.SliceManagerService", &wire::methods())
    }

    /// Original handler used for package removal and data-cleared broadcasts.
    pub fn handler(&self) -> &Handler { &self.handler }

    /// Original user stopping callback removes all of that user's pin state.
    pub fn user_stopping(&self, user: i32) { self.pins.user_stopping(user); }

    /// Original package data-cleared and final removal cleanup.
    pub fn package_removed(&self, package: String, user: i32) {
        self.permissions.remove_package(PackageUser { package, user });
    }

    /// Called for ROLE_HOME changes and the original preferred-activity broadcast.
    pub fn invalidate_default_home(&self) { lock(&self.roles.cache).default_home = None; }

    fn verify(&self, package: Option<Vec<u16>>, caller: Caller) -> Result<String> {
        let package = required_package(package)?;
        self.roles.dependencies.verify_package(caller.uid, &package)?;
        Ok(package)
    }

    fn provider(&self, address: &SliceAddress) -> Result<Option<String>> {
        clean_identity(|| match address.authority_name() {
            Some(authority) => self.roles.dependencies.resolve_provider_package(&authority, address.user),
            None => Ok(None),
        })
    }

    fn enforce_owner(&self, package: &str, uri: &Uri, default_user: i32) -> Result<()> {
        if self.provider(&SliceAddress::read(uri, default_user)?)?.as_deref() != Some(package) {
            return Err(security(&format!("Caller must own {}", display(uri))));
        }
        Ok(())
    }

    fn full_access(&self, package: &PackageUser) -> Result<bool> {
        clean_identity(|| Ok(self.roles.is_default_home(&package.package, package.user)?
            || self.roles.is_assistant(&package.package, package.user)?
            || self.permissions.full_access(package)))
    }

    fn enforce_access(&self, package: &str, uri: &Uri, caller: Caller) -> Result<()> {
        let package = PackageUser { package: package.to_owned(), user: caller.user };
        if !self.full_access(&package)? {
            let address = SliceAddress::read(uri, caller.user)?;
            if !self.has_grant(&package, uri, &address)?
                && self.provider(&address)?.as_deref() != Some(&package.package) {
                return Err(security(&format!("Access to slice {} is required", display(uri))));
            }
        }
        if SliceAddress::read(uri, caller.user)?.user != caller.user
            && !self.roles.dependencies.check_permission(INTERACT_ACROSS_USERS_FULL,
                caller.pid, caller.uid as i32)? {
            return Err(security("Slice interaction across users requires INTERACT_ACROSS_USERS_FULL"));
        }
        Ok(())
    }

    fn has_grant(&self, package: &PackageUser, uri: &Uri, address: &SliceAddress) -> Result<bool> {
        if uri.scheme() != Some(CONTENT) {
            return Ok(false);
        }
        let Some(authority) = address.authority_name() else { return Ok(false) };
        Ok(self.permissions.allows(package, &authority, address.user, &uri.path_segments()?))
    }

    fn grant(&self, package: PackageUser, uri: &Uri, address: &SliceAddress,
        provider: String, provider_user: i32) -> Result<()> {
        let authority = address.authority_name().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        self.permissions.grant(package, PackageUser { package: provider, user: provider_user },
            authority, uri.path_segments()?);
        Ok(())
    }

    fn change_provider_grant(&self, package: Option<Vec<u16>>, target: Option<Vec<u16>>,
        uri: Option<UriValue>, grant: bool) -> Result<()> {
        let caller = Caller::current();
        let package = self.verify(package, caller)?;
        let uri = required_uri(uri)?;
        self.enforce_owner(&package, &uri, caller.user)?;
        let address = SliceAddress::read(&uri, caller.user)?;
        let target = PackageUser { package: required_package(target)?, user: caller.user };
        if grant {
            self.grant(target, &uri, &address, package, caller.user)
        } else {
            let authority = address.authority_name().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            self.permissions.revoke(target, caller.user, authority, &uri.path_segments()?);
            Ok(())
        }
    }
}

#[allow(non_snake_case)]
impl wire::ISliceManager for SliceManagerService {
    fn pinSlice(&self, pkg: Option<Vec<u16>>, uri: Option<UriValue>,
        specs: Option<SpecArray>, token: Option<SpIBinder>) -> Result<()> {
        let caller = Caller::current();
        let package = self.verify(pkg, caller)?;
        let uri = required_uri(uri)?;
        self.enforce_access(&package, &uri, caller)?;
        let uri = SliceAddress::with_user(uri, caller.user)?;
        let address = SliceAddress::read(&uri, caller.user)?;
        let provider = self.provider(&address)?;
        self.pins.pin(uri, provider, address.user, caller.user, &package, specs,
            token.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?)
    }

    fn unpinSlice(&self, pkg: Option<Vec<u16>>, uri: Option<UriValue>, token: Option<SpIBinder>)
        -> Result<()> {
        let caller = Caller::current();
        let package = self.verify(pkg, caller)?;
        let uri = required_uri(uri)?;
        self.enforce_access(&package, &uri, caller)?;
        let uri = SliceAddress::with_user(uri, caller.user)?;
        self.pins.unpin(&uri, &token.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?);
        Ok(())
    }

    fn hasSliceAccess(&self, pkg: Option<Vec<u16>>) -> Result<bool> {
        let caller = Caller::current();
        let package = self.verify(pkg, caller)?;
        self.full_access(&PackageUser { package, user: caller.user })
    }

    fn getPinnedSpecs(&self, uri: Option<UriValue>, pkg: Option<Vec<u16>>) -> Result<Option<SpecArray>> {
        let caller = Caller::current();
        let package = self.verify(pkg, caller)?;
        let uri = required_uri(uri)?;
        self.enforce_access(&package, &uri, caller)?;
        let uri = SliceAddress::with_user(uri, caller.user)?;
        self.pins.specs(&uri)
    }

    fn getPinnedSlices(&self, pkg: Option<Vec<u16>>) -> Result<Option<UriArray>> {
        let caller = Caller::current();
        let package = self.verify(pkg, caller)?;
        self.pins.for_provider(&package, caller.user).map(Some)
    }

    fn grantSlicePermission(&self, calling: Option<Vec<u16>>, target: Option<Vec<u16>>,
        uri: Option<UriValue>) -> Result<()> {
        self.change_provider_grant(calling, target, uri, true)
    }

    fn revokeSlicePermission(&self, calling: Option<Vec<u16>>, target: Option<Vec<u16>>,
        uri: Option<UriValue>) -> Result<()> {
        self.change_provider_grant(calling, target, uri, false)
    }

    fn checkSlicePermission(&self, uri: Option<UriValue>, calling: Option<Vec<u16>>,
        pid: i32, uid: i32, auto_grant: Option<Vec<Option<Vec<u16>>>>) -> Result<i32> {
        let packages = self.roles.dependencies.packages_for_uid(uid)?
            .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
        let user = native_user_handle::get_user_id(uid);
        let uri = uri.and_then(|uri| uri.0);
        for package in packages {
            let package = PackageUser { package, user };
            if self.full_access(&package)? {
                return Ok(PERMISSION_GRANTED);
            }
            let uri = uri.as_deref().ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            let address = SliceAddress::read(uri, user)?;
            if self.has_grant(&package, uri, &address)? {
                return Ok(PERMISSION_GRANTED);
            }
            let (Some(calling), Some(permissions)) = (&calling, &auto_grant) else { continue };
            let calling = String::from_utf16_lossy(calling);
            self.enforce_owner(&calling, uri, user)?;
            self.roles.dependencies.verify_package(identity::calling_uid(), &calling)?;
            for permission in permissions {
                let permission = permission.as_ref()
                    .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
                let permission = String::from_utf16_lossy(permission);
                if self.roles.dependencies.check_permission(&permission, pid, uid)? {
                    let provider = self.provider(&address)?
                        .ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
                    self.grant(package, uri, &address, provider, address.user)?;
                    return Ok(PERMISSION_GRANTED);
                }
            }
        }
        Ok(PERMISSION_DENIED)
    }

    fn grantPermissionFromUser(&self, uri: Option<UriValue>, target: Option<Vec<u16>>,
        calling: Option<Vec<u16>>, all_slices: bool) -> Result<()> {
        let caller = Caller::current();
        self.verify(calling, caller)?;
        if !self.roles.dependencies.check_permission(MANAGE_SLICE_PERMISSIONS,
            caller.pid, caller.uid as i32)? {
            return Err(security("Slice granting requires MANAGE_SLICE_PERMISSIONS"));
        }
        let target = PackageUser { package: required_package(target)?, user: caller.user };
        let uri = required_uri(uri)?;
        if all_slices {
            self.permissions.grant_full_access(target);
        } else {
            let root = uri.with_encoded_path(Some(&[]));
            let address = SliceAddress::read(&root, caller.user)?;
            let provider = self.provider(&address)?.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
            self.grant(target, &root, &address, provider, address.user)?;
        }
        clean_identity(|| self.roles.dependencies.notify_permission_change(&uri))
    }
}

impl Drop for SliceManagerService {
    fn drop(&mut self) { let _ = self.thread.quit(false); }
}

struct Stub(Arc<SliceManagerService>);

impl BinderImplementation for Stub {
    fn on_transact(&self, code: u32, data: &BorrowedParcel<'_>, reply: &mut BorrowedParcel<'_>)
        -> Result<std::result::Result<(), StatusCode>> {
        if wire::on_transact(self.0.as_ref(), code, data, reply)? {
            Ok(Ok(()))
        } else {
            Ok(Err(StatusCode::UNKNOWN_TRANSACTION))
        }
    }
}

fn required_package(package: Option<Vec<u16>>) -> Result<String> {
    let package = package.ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)?;
    Ok(String::from_utf16_lossy(&package))
}

fn required_uri(uri: Option<UriValue>) -> Result<Arc<Uri>> {
    uri.and_then(|uri| uri.0).ok_or_else(native_framework::native_throwable_sdk::null_pointer_failure)
}

fn display(uri: &Uri) -> String { String::from_utf16_lossy(&uri.spelling()) }

fn security(message: &str) -> CallbackFailure {
    native_framework::native_throwable_sdk::security_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}

fn clean_identity<T>(operation: impl FnOnce() -> Result<T>) -> Result<T> {
    struct Restore(i64);
    impl Drop for Restore {
        fn drop(&mut self) { identity::restore_calling_identity(self.0); }
    }
    let _restore = Restore(identity::clear_calling_identity());
    operation()
}

fn callback(error: impl Error + Send + Sync + 'static) -> CallbackFailure {
    CallbackFailure::new(error)
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
