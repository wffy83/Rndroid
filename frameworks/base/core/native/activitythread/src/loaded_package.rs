// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/app/ActivityThread.java
// Copyright (C) 2006 The Android Open Source Project

//! Process-local `ActivityThread.mPackages` / `LoadedApk` identity owner.
//!
//! Package and Storage resolve the immutable inputs before entering this module.  The registry
//! never queries either authority and never performs Binder work while holding its map lock.

#[cfg(native_framework_libcore)]
use crate::native_process_uid;
use super::context::{ApplicationDataPaths, ApplicationStorageData,
    EmbeddedResourceApplicationInfo, NativeApplicationContext,
    ResourceApplicationContextAuthority, ResourcePackageInputs};
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use super::native_image::{NativeAppImageHandle, NativeAppImageIdentity};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::num::NonZeroUsize;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

const ANDROID_USER_RANGE: u32 = 100_000;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn canonical_absolute(path: &Path) -> bool {
    let mut components = path.components();
    matches!(components.next(), Some(Component::RootDir))
        && components.all(|component| matches!(component, Component::Normal(_)))
}

/// Immutable Package plus Storage/AppData projection for one process-local `LoadedApk`.
///
/// `shared_uid` is the Package-owned fact that this package belongs to a shared UID. Paths are
/// authority-provided facts; ActivityThread validates and retains them but never derives
/// replacements. `native_runtime_path` is the launcher executable path retained by the existing
/// carrier; the distinct loadable image path and selected ISA live on `NativeAppImageHandle`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct LoadedPackageFacts {
    pub package_name: String,
    pub user_id: u32,
    pub uid: u32,
    pub shared_uid: bool,
    pub base_code_path: PathBuf,
    pub split_code_paths: BTreeMap<String, PathBuf>,
    pub native_runtime_path: PathBuf,
    pub package_generation: u64,
    pub paths: ApplicationDataPaths,
    pub storage: Option<ApplicationStorageData>,
}

impl LoadedPackageFacts {
    fn key(&self) -> LoadedPackageKey {
        LoadedPackageKey {
            package_name: self.package_name.clone(),
            user_id: self.user_id,
        }
    }

    fn identity(&self) -> LoadedPackageIdentity {
        LoadedPackageIdentity {
            package_generation: self.package_generation,
            storage_generation: self.storage.as_ref().map(|storage| storage.storage_generation),
            uid: self.uid,
        }
    }

    pub(crate) fn validate(&self) -> Result<(), LoadedPackageRegistryError> {
        if self.package_name.is_empty()
            || self.uid / ANDROID_USER_RANGE != self.user_id
            || self.package_generation == 0
        {
            return Err(LoadedPackageRegistryError::InvalidFacts(
                "invalid loaded-package key, UID, or generation".to_owned(),
            ));
        }
        if !canonical_absolute(&self.base_code_path)
            || !canonical_absolute(&self.native_runtime_path)
            || self.split_code_paths.iter().any(|(name, path)| {
                name.is_empty() || !canonical_absolute(path) || path == &self.base_code_path
            })
        {
            return Err(LoadedPackageRegistryError::InvalidFacts(
                "loaded-package code/runtime paths are not canonical absolute paths".to_owned(),
            ));
        }
        let mut code_paths = BTreeSet::new();
        code_paths.insert(self.base_code_path.clone());
        if self
            .split_code_paths
            .values()
            .any(|path| !code_paths.insert(path.clone()))
        {
            return Err(LoadedPackageRegistryError::InvalidFacts(
                "loaded-package code paths are duplicated".to_owned(),
            ));
        }
        self.paths.validate().map_err(LoadedPackageRegistryError::InvalidFacts)?;
        if self.paths.package_name != self.package_name || self.paths.uid != self.uid
            || self.paths.user_id != self.user_id
            || self.paths.package_generation != self.package_generation {
            return Err(LoadedPackageRegistryError::ContextFactsConflict);
        }
        if let Some(storage) = &self.storage {
            storage.validate().map_err(LoadedPackageRegistryError::InvalidFacts)?;
            if ApplicationDataPaths::from_storage(storage) != self.paths {
                return Err(LoadedPackageRegistryError::ContextFactsConflict);
            }
        }
        Ok(())
    }

    pub(crate) fn update_storage(
        &mut self,
        storage: &ApplicationStorageData,
    ) -> Result<(), LoadedPackageRegistryError> {
        storage
            .validate()
            .map_err(LoadedPackageRegistryError::InvalidFacts)?;
        if storage.package_name != self.package_name
            || storage.uid != self.uid
            || storage.user_id != self.user_id
            || storage.package_generation != self.package_generation
            || self.storage.as_ref().map_or(false, |previous| storage.storage_generation <= previous.storage_generation)
        {
            return Err(LoadedPackageRegistryError::InvalidFacts(
                "stale or mismatched bound LoadedPackage storage update".to_owned(),
            ));
        }
        self.paths = ApplicationDataPaths::from_storage(storage);
        self.storage = Some(storage.clone());
        Ok(())
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
struct LoadedPackageKey {
    package_name: String,
    user_id: u32,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct LoadedPackageIdentity {
    pub package_generation: u64,
    pub storage_generation: Option<u64>,
    pub uid: u32,
}

/// One immutable process-local equivalent of an API-34 `LoadedApk` cache entry.
pub(crate) struct ProcessLoadedPackage {
    facts: LoadedPackageFacts,
    context: NativeApplicationContext,
    // API-34's system process retains the boot/framework class loader for the `android` package;
    // only launched application and cross-package entries own a Native application image.
    image: Option<Arc<NativeAppImageHandle>>,
}

impl ProcessLoadedPackage {
    pub fn facts(&self) -> &LoadedPackageFacts {
        &self.facts
    }

    pub fn identity(&self) -> LoadedPackageIdentity {
        self.facts.identity()
    }

    pub fn context(&self) -> NativeApplicationContext {
        self.context.clone()
    }

    pub fn image(&self) -> Result<Arc<NativeAppImageHandle>, LoadedPackageRegistryError> {
        self.image
            .clone()
            .ok_or(LoadedPackageRegistryError::FrameworkPackageHasNoNativeImage)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum LoadedPackageRegistryError {
    InvalidFacts(String),
    BoundPackageNotRegistered,
    ComponentPackageNotRegistered {
        package_name: String,
        user_id: u32,
    },
    BoundPackageConflict,
    ComponentPackageIsBound {
        package_name: String,
        user_id: u32,
    },
    IdentityConflict {
        package_name: String,
        user_id: u32,
        current: LoadedPackageIdentity,
        incoming: LoadedPackageIdentity,
    },
    ImmutableFactsConflict {
        package_name: String,
        user_id: u32,
        identity: LoadedPackageIdentity,
    },
    ContextFactsConflict,
    ImageFactsConflict,
    FrameworkPackageHasNoNativeImage,
    LoadedImageConflict {
        package_name: String,
        user_id: u32,
    },
}

impl fmt::Display for LoadedPackageRegistryError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFacts(message) => write!(formatter, "invalid LoadedPackage facts: {message}"),
            Self::BoundPackageNotRegistered => {
                formatter.write_str("bound LoadedPackage was not registered before lookup")
            }
            Self::ComponentPackageNotRegistered {
                package_name,
                user_id,
            } => write!(
                formatter,
                "LoadedPackage {package_name} for user {user_id} was not registered before component construction"
            ),
            Self::BoundPackageConflict => {
                formatter.write_str("a different bound LoadedPackage was already registered")
            }
            Self::ComponentPackageIsBound {
                package_name,
                user_id,
            } => write!(
                formatter,
                "LoadedPackage {package_name} for user {user_id} is the bound package, not a cross-package component"
            ),
            Self::IdentityConflict {
                package_name,
                user_id,
                current,
                incoming,
            } => write!(
                formatter,
                "LoadedPackage {package_name} for user {user_id} changed identity from {current:?} to {incoming:?}"
            ),
            Self::ImmutableFactsConflict {
                package_name,
                user_id,
                identity,
            } => write!(
                formatter,
                "LoadedPackage {package_name} for user {user_id} supplied conflicting facts for {identity:?}"
            ),
            Self::ContextFactsConflict => formatter.write_str(
                "bound NativeApplicationContext does not match its LoadedPackage facts",
            ),
            Self::ImageFactsConflict => formatter.write_str(
                "Native application image does not match its LoadedPackage facts",
            ),
            Self::FrameworkPackageHasNoNativeImage => formatter.write_str(
                "framework-loaded system package has no Native application image",
            ),
            Self::LoadedImageConflict {
                package_name,
                user_id,
            } => write!(
                formatter,
                "LoadedPackage {package_name} for user {user_id} resolved to a different loaded image"
            ),
        }
    }
}

impl std::error::Error for LoadedPackageRegistryError {}

#[derive(Default)]
struct LoadedPackageRegistryState {
    bound_key: Option<LoadedPackageKey>,
    entries: BTreeMap<LoadedPackageKey, Arc<ProcessLoadedPackage>>,
    // Original mResourcePackages, weak and separate from include-code entries.
    resource_packages: BTreeMap<String, super::context::WeakResourcePackage>,
}

/// The sole process-local LoadedPackage identity registry shared by every image-backed component.
pub(crate) struct LoadedPackageRegistry {
    state: Mutex<LoadedPackageRegistryState>,
}

impl LoadedPackageRegistry {
    pub(super) fn release_inward_receiver_graphs(&self) {
        let contexts: Vec<_> = lock_unpoisoned(&self.state).entries.values()
            .map(|package| package.context()).collect();
        // Foreign receiver release may reenter another owner. Do not retain the
        // LoadedApk registry's data lock across any component/APP release.
        for context in contexts { context.release_inward_receiver_graph(); }
    }
    pub(super) fn resource_package_context(&self, parent: &NativeApplicationContext,
        inputs: super::context::ResourcePackageInputs)
        -> Result<Option<NativeApplicationContext>, native_handler_runtime::CallbackFailure> {
        let requested_user = inputs.paths.user_id as i32;
        self.resource_package_context_with_binding(parent, inputs, false, requested_user, false, 0)
    }
    fn resource_package_context_with_binding(&self, parent: &NativeApplicationContext,
        inputs: ResourcePackageInputs, container_resources: bool, requested_user: i32,
        from_package_name: bool, flags: u32)
        -> Result<Option<NativeApplicationContext>, native_handler_runtime::CallbackFailure> {
        extern "C" { fn getuid() -> u32; }
        // String overload: its first differentUser uses the requested handle.
        // Even on miss, leave this original monitor before the ApplicationInfo
        // overload re-enters it and rechecks the same weak cache.
        let requested_same_user = requested_user == (unsafe { getuid() } / ANDROID_USER_RANGE) as i32;
        let include_code = flags & 1 != 0;
        let cached = if from_package_name && !include_code {
            crate::native_resources_manager::with_object_monitor(|| {
                if !requested_same_user { return Ok(None); }
                let state = lock_unpoisoned(&self.state);
                state.resource_packages.get(&inputs.paths.package_name)
                    .map_or(Ok(None), |cached| cached.loaded_apk(&inputs, false))
            }).map_err(super::context::resource_context_boundary)?
        } else { None };
        let loaded_apk = if let Some(cached) = cached { cached } else {
          // ApplicationInfo overload recomputes the user's identity from aInfo.uid,
          // not the original request or normalized PM argument. Its insertion uses
          // this same condition, preserving sharing with later concrete callers.
          let process_uid = native_process_uid::my_uid();
          let cacheable = !include_code && inputs.paths.uid / ANDROID_USER_RANGE
              == process_uid as u32 / ANDROID_USER_RANGE
              && !native_process_uid::is_sdk_sandbox_uid(process_uid);
          crate::native_resources_manager::with_object_monitor(|| {
            let mut state = lock_unpoisoned(&self.state);
            if cacheable {
                if let Some(cached) = state.resource_packages.get(&inputs.paths.package_name) {
                    if let Some(loaded_apk) = cached.loaded_apk(&inputs, true)? { return Ok(loaded_apk); }
                }
            }
            let name = inputs.paths.package_name.clone();
            let loaded_apk = parent.new_resource_loaded_apk(inputs)?;
            if cacheable { state.resource_packages.insert(name, loaded_apk.downgrade()); }
            Ok::<_, String>(loaded_apk)
          }).map_err(super::context::resource_context_boundary)?
        };
        // Java's ContextImpl constructor is AFTER getPackageInfo exits the
        // ResourcesManager object monitor. A new resolver/service cache must
        // not be initialized under the LoadedApk registry's data lock.
        let context = loaded_apk.context(parent, requested_user, flags);
        if include_code {
            // Original REGISTER_PACKAGE effect when resources are first requested from the
            // selected own-package LoadedApk. Native resources need no VM classloader.
            let manager = crate::native_activity_manager_framework_client::get_component_service()
                .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
            manager.r#addPackageDependency(&context.package_name()).map_err(|status| {
                let status = if native_binder_death::is_remote_aidl_exception_status(&status) {
                    native_binder_death::remote_exception::rethrow_from_system_server(status)
                } else { status };
                native_binder_failure_sdk::status_to_callback_failure(status)
            })?;
        }
        // ContextImpl.createResources is outside ActivityThread's object monitor. It uses the
        // same ResourcesManager/ResourcesImpl weak cache, not LoadedApk's getResources cache.
        if container_resources {
            context.bind_resource_package_from_container(parent)?;
        } else {
            let _display_id = parent.get_display_id().map_err(super::context::resource_context_boundary)?;
            context.bind_resource_package()?;
        }
        // ContextImpl.createPackageContextAsUser converts a null resource binding into its
        // original NameNotFound outcome, rather than a resource-loading Throwable.
        Ok(context.resources_are_bound().then_some(context))
    }
    pub fn new() -> Self {
        Self {
            state: Mutex::new(LoadedPackageRegistryState::default()),
        }
    }

    /// Pre-registers the primary `bindApplication` package with its already-bound context.
    ///
    /// The image is loaded and host-verified before this call. All context/image inspection and
    /// validation occurs before taking the registry lock. Repeating the exact registration is
    /// idempotent and returns the original `Arc`; it never substitutes newly supplied objects.
    pub fn register_bound(
        &self,
        facts: LoadedPackageFacts,
        context: NativeApplicationContext,
        image: Arc<NativeAppImageHandle>,
    ) -> Result<Arc<ProcessLoadedPackage>, LoadedPackageRegistryError> {
        facts.validate()?;
        Self::validate_image_facts(&facts, image.identity())?;
        let actual_paths = context.data_paths_snapshot()
            .map_err(LoadedPackageRegistryError::InvalidFacts)?;
        if actual_paths != facts.paths || context.optional_storage_snapshot() != facts.storage {
            return Err(LoadedPackageRegistryError::ContextFactsConflict);
        }

        let key = facts.key();
        let candidate = Arc::new(ProcessLoadedPackage {
            facts,
            context,
            image: Some(image),
        });
        let mut state = lock_unpoisoned(&self.state);
        if let Some(bound_key) = state.bound_key.as_ref() {
            if bound_key != &key {
                return Err(LoadedPackageRegistryError::BoundPackageConflict);
            }
            let existing = state
                .entries
                .get(&key)
                .expect("bound LoadedPackage key must retain its entry");
            return Self::same_or_conflict(
                existing,
                &candidate.facts,
                candidate
                    .image
                    .as_deref()
                    .expect("launched application registration retains its image"),
            );
        }
        if !state.entries.is_empty() {
            return Err(LoadedPackageRegistryError::BoundPackageConflict);
        }
        state.bound_key = Some(key.clone());
        state.entries.insert(key, candidate.clone());
        Ok(candidate)
    }

    /// Replaces only the mutable Storage/AppData projection of the primary LoadedApk.
    ///
    /// A storage notification carries no Package code-path or image receipt, so it may not
    /// advance the Package generation or replace the already-loaded image. The shared Context
    /// must already expose the exact incoming storage snapshot; replacing the registry entry then
    /// makes all later component lookups observe one matching generation without mutating handles
    /// retained by callbacks already in progress.
    pub fn update_bound_storage(
        &self,
        storage: &ApplicationStorageData,
    ) -> Result<(), LoadedPackageRegistryError> {
        storage
            .validate()
            .map_err(LoadedPackageRegistryError::InvalidFacts)?;
        let mut state = lock_unpoisoned(&self.state);
        let current = Self::bound_entry(&state)?.clone();
        let actual_storage = current
            .context
            .storage_snapshot()
            .map_err(LoadedPackageRegistryError::InvalidFacts)?;
        if actual_storage != *storage {
            return Err(LoadedPackageRegistryError::ContextFactsConflict);
        }
        let mut facts = current.facts.clone();
        facts.update_storage(storage)?;
        let replacement = Arc::new(ProcessLoadedPackage {
            facts,
            context: current.context.clone(),
            // The image is an immutable Package-code receipt. A storage-only generation change
            // deliberately retains it rather than pretending that Package selected new code.
            image: current.image.clone(),
        });
        let key = state
            .bound_key
            .clone()
            .expect("validated bound LoadedPackage retains its key");
        state.entries.insert(key, replacement);
        Ok(())
    }

    /// Pre-registers one Package/AMS-selected cross-package component generation.
    ///
    /// Loading and descriptor verification finish before this call. Repeating the exact tuple is
    /// idempotent, while any Package, Storage, Context, image, or loaded-DSO mismatch fails
    /// closed. This is deliberately not a package discovery API: callers must already possess the
    /// complete owner-selected facts and image receipt.
    pub fn register_component(
        &self,
        facts: LoadedPackageFacts,
        context: NativeApplicationContext,
        image: Arc<NativeAppImageHandle>,
    ) -> Result<Arc<ProcessLoadedPackage>, LoadedPackageRegistryError> {
        facts.validate()?;
        Self::validate_image_facts(&facts, image.identity())?;
        let actual_paths = context.data_paths_snapshot()
            .map_err(LoadedPackageRegistryError::InvalidFacts)?;
        if actual_paths != facts.paths || context.optional_storage_snapshot() != facts.storage {
            return Err(LoadedPackageRegistryError::ContextFactsConflict);
        }

        let key = facts.key();
        let candidate = Arc::new(ProcessLoadedPackage {
            facts,
            context,
            image: Some(image),
        });
        let mut state = lock_unpoisoned(&self.state);
        if state.bound_key.as_ref() == Some(&key) {
            return Err(LoadedPackageRegistryError::ComponentPackageIsBound {
                package_name: candidate.facts.package_name.clone(),
                user_id: candidate.facts.user_id,
            });
        }
        if let Some(existing) = state.entries.get(&key) {
            return Self::same_or_conflict(
                existing,
                &candidate.facts,
                candidate
                    .image
                    .as_deref()
                    .expect("component registration retains its image"),
            );
        }
        state.entries.insert(key, candidate.clone());
        Ok(candidate)
    }

    /// Removes the exact cross-package generation after its final selected component detached.
    /// The returned strong handle keeps Context/image destruction outside the registry lock.
    pub fn unregister_component(
        &self,
        package_name: &str,
        user_id: u32,
        expected: LoadedPackageIdentity,
    ) -> Result<Arc<ProcessLoadedPackage>, LoadedPackageRegistryError> {
        let key = LoadedPackageKey {
            package_name: package_name.to_owned(),
            user_id,
        };
        let mut state = lock_unpoisoned(&self.state);
        if state.bound_key.as_ref() == Some(&key) {
            return Err(LoadedPackageRegistryError::ComponentPackageIsBound {
                package_name: package_name.to_owned(),
                user_id,
            });
        }
        let loaded = state.entries.get(&key).ok_or_else(|| {
            LoadedPackageRegistryError::ComponentPackageNotRegistered {
                package_name: package_name.to_owned(),
                user_id,
            }
        })?;
        let current = loaded.identity();
        if current != expected {
            return Err(LoadedPackageRegistryError::IdentityConflict {
                package_name: package_name.to_owned(),
                user_id,
                current,
                incoming: expected,
            });
        }
        Ok(state
            .entries
            .remove(&key)
            .expect("validated component LoadedPackage remains registered"))
    }

    /// Resolves a pre-registered system-process component when API-34's ProviderInfo does not
    /// carry a second LoadedApk snapshot. Only the exact package/user/UID/Package generation can
    /// address the entry; Storage generation remains the registered authority receipt.
    pub fn registered_system_component(
        &self,
        package_name: &str,
        user_id: u32,
        uid: u32,
        package_generation: u64,
    ) -> Result<Arc<ProcessLoadedPackage>, LoadedPackageRegistryError> {
        self.registered_package(package_name, user_id, uid, Some(package_generation), false)
    }

    /// Existing LoadedApk selected by ServiceInfo.applicationInfo. Unlike the system-provider
    /// route this includes the bound package, without redirecting foreign packages to it.
    /// The miss/loading path remains separate; this never invents Context or image facts.
    pub fn service_package(&self, package_name: &str, user_id: u32, uid: u32)
        -> Result<Arc<ProcessLoadedPackage>, LoadedPackageRegistryError> {
        // ServiceRecord's Package generation is a global snapshot epoch. An unrelated package
        // publication must not invalidate this already-loaded APK or its Application.
        self.registered_package(package_name, user_id, uid, None, true)
    }

    /// Existing code-bearing LoadedApk selected by ActivityClientRecord's original
    /// getPackageInfoNoCheck(ApplicationInfo), including the same bound application entry.
    /// A global Computer epoch is not an APK/class-loader identity and is not revalidated here.
    pub fn activity_package(&self, package_name: &str, user_id: u32, uid: u32)
        -> Result<Arc<ProcessLoadedPackage>, LoadedPackageRegistryError> {
        self.registered_package(package_name, user_id, uid, None, true)
    }

    /// Original code-cache peek used by Instrumentation. The lookup neither creates a
    /// new LoadedApk nor revalidates a Computer generation. The calling ActivityThread
    /// holds the original ResourcesManager object monitor around this map access.
    pub fn peek_code_package(&self, package_name: &str, user_id: u32)
        -> Option<Arc<ProcessLoadedPackage>> {
        lock_unpoisoned(&self.state).entries.get(&LoadedPackageKey {
            package_name: package_name.to_owned(), user_id,
        }).cloned()
    }

    fn registered_package(&self, package_name: &str, user_id: u32, uid: u32,
        package_generation: Option<u64>, allow_bound: bool)
        -> Result<Arc<ProcessLoadedPackage>, LoadedPackageRegistryError> {
        let key = LoadedPackageKey {
            package_name: package_name.to_owned(),
            user_id,
        };
        let state = lock_unpoisoned(&self.state);
        if !allow_bound && state.bound_key.as_ref() == Some(&key) {
            return Err(LoadedPackageRegistryError::ComponentPackageIsBound {
                package_name: package_name.to_owned(),
                user_id,
            });
        }
        let loaded = state.entries.get(&key).ok_or_else(|| {
            LoadedPackageRegistryError::ComponentPackageNotRegistered {
                package_name: package_name.to_owned(),
                user_id,
            }
        })?;
        let current = loaded.identity();
        if current.uid != uid || package_generation.map_or(false, |generation|
            current.package_generation != generation) {
            return Err(LoadedPackageRegistryError::IdentityConflict {
                package_name: package_name.to_owned(),
                user_id,
                current,
                incoming: LoadedPackageIdentity {
                    package_generation: package_generation.unwrap_or(current.package_generation),
                    storage_generation: current.storage_generation,
                    uid,
                },
            });
        }
        Ok(loaded.clone())
    }

    /// Returns the canonical primary package for same-package component dispatch.
    pub fn bound_package(&self) -> Result<Arc<ProcessLoadedPackage>, LoadedPackageRegistryError> {
        let state = lock_unpoisoned(&self.state);
        Ok(Self::bound_entry(&state)?.clone())
    }

    /// Applies an original Package ApplicationInfo asset update to both LoadedApk maps.
    #[cfg(target_os = "android")]
    pub(crate) fn refresh_package_resources(&self, incoming: &crate::native_package_client::ApplicationResources)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        use super::context::resource_context_boundary;
        let uid = u32::try_from(incoming.uid).map_err(|_| resource_context_boundary("negative ApplicationInfo UID"))?;
        let user_id = uid / ANDROID_USER_RANGE;
        let generation = u64::try_from(incoming.packageGeneration)
            .map_err(|_| resource_context_boundary("negative ApplicationInfo package generation"))?;
        let key = LoadedPackageKey { package_name: incoming.packageName.clone(), user_id };
        let (code, resources) = {
            let state = lock_unpoisoned(&self.state);
            (state.entries.get(&key).cloned(), state.resource_packages.get(&key.package_name).cloned())
        };
        if code.is_none() && resources.is_none() { return Ok(()); }
        let overlays = incoming.overlayPaths.as_deref().unwrap_or_default().iter().map(|path|
            path.as_ref().map(PathBuf::from).ok_or_else(|| resource_context_boundary("null ApplicationInfo overlay path")))
            .collect::<Result<Vec<_>, _>>()?;
        let facts = native_framework_resources::PackageResourcesAssetFacts::new(
            key.package_name, user_id, generation, Some(PathBuf::from(&incoming.baseResourcePath)),
            incoming.splitResourcePaths.iter().map(PathBuf::from).collect(),
            incoming.sharedLibraryFiles.iter().map(PathBuf::from).collect(), overlays)
            .map_err(native_handler_runtime::CallbackFailure::new)?;
        let mut old_sources = Vec::new();
        if let Some(code) = code.as_ref() {
            code.context().update_loaded_resource_paths(incoming, &facts, &mut old_sources)?;
        }
        let mut resource_loaded = false;
        if let Some(resources) = resources {
            resource_loaded = resources.update_resource_paths(incoming, &facts, &mut old_sources)?;
        }
        if code.is_some() || resource_loaded {
            extern "C" { fn getuid() -> u32; }
            crate::native_resources_manager::apply_application_resource_paths(&facts, &old_sources, uid == unsafe { getuid() })?;
        }
        Ok(())
    }

    /// Returns the one generation-bound registry entry used for component construction.
    ///
    /// This is intentionally a lookup-only seam. Provider and Backup call it after their Package
    /// and AppData facts have been resolved, then release the map lock before invoking the image
    /// constructor. A missing or stale entry is an error; component paths never synthesize a
    /// context, load an image, or fall back to the bound package while holding this lock.
    pub fn component_package(
        &self,
        package_name: &str,
        user_id: u32,
        expected: LoadedPackageIdentity,
    ) -> Result<Arc<ProcessLoadedPackage>, LoadedPackageRegistryError> {
        let key = LoadedPackageKey {
            package_name: package_name.to_owned(),
            user_id,
        };
        let state = lock_unpoisoned(&self.state);
        let loaded = state.entries.get(&key).ok_or_else(|| {
            LoadedPackageRegistryError::ComponentPackageNotRegistered {
                package_name: package_name.to_owned(),
                user_id,
            }
        })?;
        let current = loaded.identity();
        if current != expected {
            return Err(LoadedPackageRegistryError::IdentityConflict {
                package_name: package_name.to_owned(),
                user_id,
                current,
                incoming: expected,
            });
        }
        Ok(loaded.clone())
    }

    /// Revalidates one callback producer against the registry's current generation-bound image.
    ///
    /// Component objects may outlive a storage-only `LoadedApk` update. Such an update does not
    /// identify or replace executable code. Package
    /// generation, UID, immutable image facts, the loader receipt identity, and the exact retained
    /// image object must still match. This is the app-process counterpart of ActivityThread using
    /// the same `LoadedApk`/class-loader object which instantiated a Java component; it never
    /// performs a Package query or reconstructs an image from a path.
    pub(crate) fn revalidate_component_image(
        &self,
        expected: &Arc<NativeAppImageHandle>,
    ) -> Result<NonZeroUsize, LoadedPackageRegistryError> {
        let identity = expected.identity();
        let key = LoadedPackageKey {
            package_name: identity.package_name.clone(),
            user_id: identity.user_id,
        };
        let state = lock_unpoisoned(&self.state);
        let loaded = state.entries.get(&key).ok_or_else(|| {
            LoadedPackageRegistryError::ComponentPackageNotRegistered {
                package_name: identity.package_name.clone(),
                user_id: identity.user_id,
            }
        })?;
        let current = loaded.identity();
        if current.package_generation != identity.package_generation
            || current.uid != identity.uid
        {
            return Err(LoadedPackageRegistryError::ImageFactsConflict);
        }
        let current_image = loaded.image()?;
        if !Arc::ptr_eq(&current_image, expected)
            || current_image.identity() != identity
            || current_image.loaded_image_identity() != expected.loaded_image_identity()
        {
            return Err(LoadedPackageRegistryError::LoadedImageConflict {
                package_name: identity.package_name.clone(),
                user_id: identity.user_id,
            });
        }
        Ok(current_image.loaded_image_identity())
    }

    fn bound_entry(
        state: &LoadedPackageRegistryState,
    ) -> Result<&Arc<ProcessLoadedPackage>, LoadedPackageRegistryError> {
        let key = state
            .bound_key
            .as_ref()
            .ok_or(LoadedPackageRegistryError::BoundPackageNotRegistered)?;
        Ok(state
            .entries
            .get(key)
            .expect("bound LoadedPackage key must retain its entry"))
    }

    fn same_or_conflict(
        current: &Arc<ProcessLoadedPackage>,
        incoming: &LoadedPackageFacts,
        incoming_image: &NativeAppImageHandle,
    ) -> Result<Arc<ProcessLoadedPackage>, LoadedPackageRegistryError> {
        let current_identity = current.identity();
        let incoming_identity = incoming.identity();
        if current_identity != incoming_identity {
            return Err(LoadedPackageRegistryError::IdentityConflict {
                package_name: incoming.package_name.clone(),
                user_id: incoming.user_id,
                current: current_identity,
                incoming: incoming_identity,
            });
        }
        if current.facts != *incoming {
            return Err(LoadedPackageRegistryError::ImmutableFactsConflict {
                package_name: incoming.package_name.clone(),
                user_id: incoming.user_id,
                identity: incoming_identity,
            });
        }
        let current_image = current.image()?;
        if current_image.identity() != incoming_image.identity() {
            return Err(LoadedPackageRegistryError::ImageFactsConflict);
        }
        if current_image.loaded_image_identity() != incoming_image.loaded_image_identity() {
            return Err(LoadedPackageRegistryError::LoadedImageConflict {
                package_name: incoming.package_name.clone(),
                user_id: incoming.user_id,
            });
        }
        Ok(current.clone())
    }

    fn validate_image_facts(
        facts: &LoadedPackageFacts,
        image: &NativeAppImageIdentity,
    ) -> Result<(), LoadedPackageRegistryError> {
        if image.package_name != facts.package_name
            || image.user_id != facts.user_id
            || image.uid != facts.uid
            || image.package_generation != facts.package_generation
            || image.canonical_image_path == facts.native_runtime_path
        {
            return Err(LoadedPackageRegistryError::ImageFactsConflict);
        }
        Ok(())
    }
}

impl LoadedPackageRegistry {
    // Outer None preserves the existing default resource-only caller; Some
    // carries createContextAsUser's actual immutable compatibility argument,
    // including the legal DEFAULT (inner None) reference.
    fn create_for_package_with_binding(&self, parent: &NativeApplicationContext, package: &str,
        user_id: i32, flags: u32,
        compatibility: Option<Option<crate::native_default_compatibility_info_client::CompatibilityInfo>>)
        -> Result<Option<NativeApplicationContext>, native_handler_runtime::CallbackFailure> {
        (|| -> Result<_, super::ActivityThreadStartupError> {
        if matches!(package, "android" | "system") {
            return Ok(Some(parent.derive_system_package_context(user_id)));
        }
        // Original ActivityThread.getPackageInfo normalizes only the PM query.
        // UserHandle.myUserId is the real PROCESS uid, never Binder's caller.
        extern "C" { fn getuid() -> u32; }
        let query_user = if user_id < 0 { (unsafe { getuid() } / ANDROID_USER_RANGE) as i32 }
            else { user_id };
        let client = crate::native_package_client::NativePackageClient::connect()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let info = client.application_info(package, 0x1000_0400, query_user)
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let Some(info) = info else { return Ok(None); };
        let create_timestamp = info.createTimestamp;
        let public_flags = info.flags as u32;
        let on_back_enabled = info.onBackInvokedCallbackEnabled;
        let info = info.resources.ok_or_else(|| "ApplicationInfo omitted requested resource paths".to_owned())?;
        let embedded_application_info = super::context::EmbeddedResourceApplicationInfo {
            package_name: info.packageName.clone(), uid: info.uid,
            target_sdk: info.targetSdkVersion, debuggable: info.debuggable,
            create_timestamp, package_generation: info.packageGeneration,
            data_dir: info.dataDir.clone(),
            credential_protected_data_dir: info.credentialProtectedDataDir.clone(),
            device_protected_data_dir: info.deviceProtectedDataDir.clone(),
            default_to_device_protected_storage: info.defaultToDeviceProtectedStorage,
            base_resource_path: info.baseResourcePath.clone(),
            // This resource-only ApplicationInfo DTO has not projected sourceDir.
            source_directory: None,
            split_resource_paths: info.splitResourcePaths.clone(),
            shared_library_files: info.sharedLibraryFiles.clone(),
            overlay_paths: info.overlayPaths.clone(),
            base_configuration_splits: info.baseConfigurationSplits.clone(),
        };
        let uid = u32::try_from(info.uid).map_err(|_| "ApplicationInfo UID is negative".to_owned())?;
        if flags & 1 != 0 && uid != 0 && uid != 1000 {
            let process_uid = native_process_uid::my_uid() as u32;
            if uid % ANDROID_USER_RANGE != process_uid % ANDROID_USER_RANGE {
                let mut message = format!("Requesting code from {package} (with uid {uid})");
                if let Some(process) = parent.application_info_process_name()? {
                    message.push_str(&format!(" to be run in process {} (with uid {process_uid})",
                        String::from_utf16_lossy(&process)));
                }
                let message: Vec<u16> = message.encode_utf16().collect();
                return Err(native_throwable_sdk::security_message(Some(&message)).into());
            }
        }
        let resource_user = query_user as u32;
        let generation = u64::try_from(info.packageGeneration)
            .map_err(|_| "ApplicationInfo Package generation is negative".to_owned())?;
        let assets = native_framework_resources::PackageResourcesAssetFacts::new(
            info.packageName.clone(), resource_user, generation, Some(PathBuf::from(info.baseResourcePath)),
            info.splitResourcePaths.into_iter().map(PathBuf::from).collect(),
            info.sharedLibraryFiles.into_iter().map(PathBuf::from).collect(),
            info.overlayPaths.unwrap_or_default().into_iter().map(|path|
                path.map(PathBuf::from).ok_or_else(|| "ApplicationInfo contains a null overlay path".to_owned()))
                .collect::<Result<Vec<_>, _>>()?,
        ).map_err(|e| e.to_string())?;
        let indices = info.baseConfigurationSplits.map(|indices| indices.into_iter()
            .map(|index| usize::try_from(index).map_err(|_| "ApplicationInfo split index is negative".to_owned()))
            .collect::<Result<Vec<_>, _>>()).transpose()?;
        let assets = super::loaded_package_resources::default_resource_assets(&assets, indices.as_deref())?;
        let inputs = super::context::ResourcePackageInputs {
            paths: ApplicationDataPaths { package_name: info.packageName, uid, user_id: resource_user,
                package_generation: generation, data_dir: info.dataDir.map(PathBuf::from),
                credential_protected_data_dir: info.credentialProtectedDataDir.map(PathBuf::from),
                device_protected_data_dir: info.deviceProtectedDataDir.map(PathBuf::from),
                default_to_device_protected_storage: info.defaultToDeviceProtectedStorage },
            target_sdk: info.targetSdkVersion, debuggable: info.debuggable, public_flags: Some(public_flags),
            on_back_enabled: Some(on_back_enabled), assets,
            embedded_application_info: Some(embedded_application_info),
            compatibility: compatibility.flatten(),
        };
        self.resource_package_context_with_binding(parent, inputs, compatibility.is_some(), user_id, true, flags)
            .map_err(Into::into)
        })().map_err(super::ActivityThreadStartupError::into_callback_failure)
    }
}

impl ResourceApplicationContextAuthority for LoadedPackageRegistry {
    fn create_for_package(&self, parent: &NativeApplicationContext, package: &str,
        user_id: i32) -> Result<Option<NativeApplicationContext>, native_handler_runtime::CallbackFailure> {
        self.create_for_package_with_binding(parent, package, user_id, 0, None)
    }
    fn create_for_package_as_user(&self, parent: &NativeApplicationContext, package: &str,
        user_id: i32, flags: u32,
        compatibility: Option<crate::native_default_compatibility_info_client::CompatibilityInfo>)
        -> Result<Option<NativeApplicationContext>, native_handler_runtime::CallbackFailure> {
        self.create_for_package_with_binding(parent, package, user_id, flags, Some(compatibility))
    }
    fn create_from_embedded(&self, parent: &NativeApplicationContext,
        info: EmbeddedResourceApplicationInfo)
        -> Result<Option<NativeApplicationContext>, native_handler_runtime::CallbackFailure> {
        let uid = u32::try_from(info.uid)
            .map_err(|_| super::context::resource_context_boundary("embedded ApplicationInfo UID is negative"))?;
        let generation = u64::try_from(info.package_generation)
            .map_err(|_| super::context::resource_context_boundary("embedded ApplicationInfo generation is negative"))?;
        let user_id = uid / ANDROID_USER_RANGE;
        let assets = crate::native_loaded_apk_resource_assets::application_resource_assets(
            info.resource_paths(), user_id, super::context::resource_context_boundary)?;
        let inputs = ResourcePackageInputs {
            paths: ApplicationDataPaths {
                package_name: info.package_name.clone(), uid, user_id,
                package_generation: generation,
                data_dir: info.data_dir.as_ref().map(PathBuf::from),
                credential_protected_data_dir: info.credential_protected_data_dir.as_ref()
                    .map(PathBuf::from),
                device_protected_data_dir: info.device_protected_data_dir.as_ref()
                    .map(PathBuf::from),
                default_to_device_protected_storage: info.default_to_device_protected_storage,
            }, target_sdk: info.target_sdk, debuggable: info.debuggable, public_flags: None,
            on_back_enabled: None, assets,
            embedded_application_info: Some(info),
            compatibility: None,
        };
        self.resource_package_context(parent, inputs)
    }
}

#[cfg(test)]
mod tests {
    use super::super::context::{
        EnsurePrivateDirectoryReceipt, EnsurePrivateDirectoryRequest, NativeContextAppDataEffects,
    };
    use super::super::native_image::{
        NativeAppImageComponent, NativeAppImageDescriptorIdentity, NativeAppImageFactory,
        NativeAppImageHandle, NativeAppImageHost, NativeAppImageHostReceipt,
        NativeAppImageIdentity, NATIVE_APP_IMAGE_ABI_VERSION,
    };
    use super::*;
    use std::num::NonZeroUsize;

    struct NoopAppData;

    impl NativeContextAppDataEffects for NoopAppData {
        fn ensure_private_directory(
            &self,
            request: &EnsurePrivateDirectoryRequest,
        ) -> Result<EnsurePrivateDirectoryReceipt, native_handler_runtime::CallbackFailure> {
            Ok(EnsurePrivateDirectoryReceipt {
                directory: request.directory.clone(),
            })
        }
    }

    struct TestImageFactory {
        descriptor: NativeAppImageDescriptorIdentity,
    }

    impl NativeAppImageFactory for TestImageFactory {
        fn platform_library(&self) -> Option<std::ptr::NonNull<std::ffi::c_void>> {
            None // This fixture validates registry facts without a loaded C++ image.
        }

        fn mark_code_entered(&self) {}

        fn descriptor_identity(&self) -> &NativeAppImageDescriptorIdentity {
            &self.descriptor
        }

        fn instantiate_application(
            &self,
            _payload: &[u8],
            _host_context: *const std::ffi::c_void,
            _host_dispatch: Option<super::super::native_image::FfiLifecycleHostDispatchV2>,
        ) -> Result<NativeAppImageComponent, super::super::startup_error::ActivityThreadStartupError> {
            Err("unused test constructor".into())
        }

        fn instantiate_service(
            &self,
            _class_name: &str,
            _payload: &[u8],
            _host_context: *const std::ffi::c_void,
            _host_dispatch: super::super::native_image::FfiLifecycleHostDispatchV2,
        ) -> Result<NativeAppImageComponent, super::super::startup_error::ActivityThreadStartupError> {
            Err("unused test constructor".into())
        }

        fn instantiate_receiver(
            &self,
            _class_name: &str,
            _payload: &[u8],
        ) -> Result<NativeAppImageComponent, super::super::startup_error::ActivityThreadStartupError> {
            Err("unused test constructor".into())
        }

        fn instantiate_activity(
            &self,
            _class_name: &str,
            _payload: &[u8],
        ) -> Result<super::super::native_image::NativeActivityComponent,
            super::super::startup_error::ActivityThreadStartupError> {
            Err("unused test constructor".into())
        }

        fn instantiate_provider(
            &self,
            _class_name: &str,
            _split_name: Option<&str>,
        ) -> Result<NativeAppImageComponent, super::super::startup_error::ActivityThreadStartupError> {
            Err("unused test constructor".into())
        }

        fn instantiate_backup_agent(
            &self,
            _declared_agent_name: Option<&str>,
        ) -> Result<NativeAppImageComponent, String> {
            Err("unused test constructor".to_owned())
        }
    }

    struct TestImageHost {
        descriptor: NativeAppImageDescriptorIdentity,
        loaded_identity: NonZeroUsize,
    }

    impl NativeAppImageHost for TestImageHost {
        fn load_verified_image(
            &self,
            _expected: &NativeAppImageIdentity,
        ) -> Result<NativeAppImageHostReceipt, super::super::native_image::NativeAppImageError> {
            Ok(NativeAppImageHostReceipt {
                image: Arc::new(TestImageFactory {
                    descriptor: self.descriptor.clone(),
                }),
                entry_symbol_identity: self.loaded_identity,
                descriptor_layout_verified: true,
                entry_symbol_owner_verified: true,
                read_only_system_image_verified: true,
            })
        }
    }

    fn facts(package: &str) -> LoadedPackageFacts {
        let storage = ApplicationStorageData {
            package_name: package.to_owned(), user_id: 10, uid: 1_001_234,
            package_generation: 7, storage_generation: 11,
            data_dir: PathBuf::from(format!("/data/user/10/{package}")),
            credential_protected_data_dir: PathBuf::from(format!("/data/user/10/{package}")),
            device_protected_data_dir: PathBuf::from(format!("/data/user_de/10/{package}")),
            default_to_device_protected_storage: false, app_data_allowed: true,
            app_data_paths_verified: true, credential_encrypted_storage_unlocked: true,
            credential_protected_data_prepared: true, device_protected_data_prepared: true,
        };
        LoadedPackageFacts {
            package_name: package.to_owned(),
            user_id: 10,
            uid: 1_001_234,
            shared_uid: true,
            base_code_path: PathBuf::from(format!("/data/app/{package}/base.apk")),
            split_code_paths: [(
                "feature".to_owned(),
                PathBuf::from(format!("/data/app/{package}/feature.apk")),
            )]
            .iter()
            .cloned()
            .collect(),
            native_runtime_path: PathBuf::from(format!("/system/bin/native-app/{package}")),
            package_generation: 7,
            paths: ApplicationDataPaths::from_storage(&storage),
            storage: Some(storage),
        }
    }

    fn image(facts: &LoadedPackageFacts) -> Arc<NativeAppImageHandle> {
        let image_id = [0x5a; 32];
        let expected = NativeAppImageIdentity {
            native_libraries: Arc::new(crate::native_application_thread_client::native_library_paths::NativeLibraryNamespaceInfo{
                library_search_paths:vec!["/system/lib64".into()],target_sdk:34,..Default::default()}),
            namespace_own_package:true,
            package_name: facts.package_name.clone(),
            user_id: facts.user_id,
            uid: facts.uid,
            package_generation: facts.package_generation,
            selected_isa: "x86_64".to_owned(),
            canonical_image_path: PathBuf::from(format!(
                "/system/lib64/native-app/{}.so",
                facts.package_name
            )),
            image_id,
        };
        let host = TestImageHost {
            descriptor: NativeAppImageDescriptorIdentity {
                abi_version: NATIVE_APP_IMAGE_ABI_VERSION,
                package_name: facts.package_name.clone(),
                selected_isa: "x86_64".to_owned(),
                image_id,
            },
            loaded_identity: NonZeroUsize::new(if facts.package_name == "com.bound" {
                1
            } else {
                2
            })
            .unwrap(),
        };
        NativeAppImageHandle::load(&host, expected).unwrap()
    }

    #[test]
    fn bound_package_is_pre_registered_and_reuses_arc() {
        let registry = LoadedPackageRegistry::new();
        let bound_facts = facts("com.bound");
        let context = NativeApplicationContext::new(Arc::new(NoopAppData));
        context.bind(bound_facts.storage.clone().unwrap()).unwrap();
        let bound_image = image(&bound_facts);
        let bound = registry
            .register_bound(bound_facts.clone(), context.clone(), bound_image.clone())
            .unwrap();
        assert!(Arc::ptr_eq(&bound, &registry.bound_package().unwrap()));
        let mut updated_storage = bound_facts.storage.clone().unwrap();
        updated_storage.storage_generation += 1;
        context.update(updated_storage.clone()).unwrap();
        registry.update_bound_storage(&updated_storage).unwrap();
        assert_eq!(
            registry.revalidate_component_image(&bound_image).unwrap(),
            bound_image.loaded_image_identity()
        );
    }

    #[test]
    fn bound_context_must_match_the_complete_storage_snapshot() {
        let registry = LoadedPackageRegistry::new();
        let bound_facts = facts("com.bound");
        let mut wrong_storage = bound_facts.storage.clone().unwrap();
        wrong_storage.storage_generation += 1;
        let context = NativeApplicationContext::new(Arc::new(NoopAppData));
        context.bind(wrong_storage).unwrap();
        let loaded_image = image(&bound_facts);
        assert!(matches!(
            registry.register_bound(bound_facts.clone(), context.clone(), loaded_image),
            Err(LoadedPackageRegistryError::ContextFactsConflict)
        ));
        let mut path_facts = bound_facts;
        path_facts.storage = None;
        let path_context = context.create_package_context_from_paths(path_facts.paths.clone(),
            34, false).unwrap();
        let path_image = image(&path_facts);
        let registered = registry.register_component(path_facts, path_context, path_image).unwrap();
        assert_eq!(registered.identity().storage_generation, None);
        assert!(registered.context().storage_snapshot().is_err());
    }
}
