// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! API-34 framework-loaded TextClassifier icon ContentProvider.
//!
//! The component is declared by the `android` package and runs in the existing `system` process.
//! ActivityThread owns its ordinary attach/create/publication/detach lifecycle. This owner keeps
//! only AOSP's package-to-opaque-ID map and delegates current-generation Drawable rendering to
//! the shared Resources/graphics owner.

use native_framework::native_activity_thread_runtime::{
    NativeContentProvider, NativeContentProviderContext, NativeIconsSystemProviderHostFactory,
};
use native_framework::native_async_task_executor::AsyncTaskExecutor;
use native_framework::native_content_adapter::ContentProviderPublicationInfo;
use native_framework::native_content_runtime::{
    ContentAttribution, ContentCall, ContentCallResult, ContentError, ContentFileDescriptor,
    ContentMutation, ContentMutationResult, ContentProviderEndpoint, ContentQuery,
    ContentQueryResult, ContentUri,
};
use std::collections::BTreeMap;
use std::fs::File;
use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use uuid::Uuid;

/// Manifest authority of `IconsContentProvider`.
pub const ICONS_AUTHORITY: &str = "com.android.textclassifier.icons";
/// Framework-loaded component class from `frameworks/base/core/res/AndroidManifest.xml`.
pub const ICONS_PROVIDER_CLASS: &str = "com.android.server.textclassifier.IconsContentProvider";
/// The provider's API-34 MIME result.
pub const ICONS_MIME_TYPE: &str = "image/png";

const ANDROID_PACKAGE: &str = "android";
const SYSTEM_PROCESS: &str = "system";
const SYSTEM_UID: u32 = 1_000;
const ANDROID_USER_RANGE: u32 = 100_000;

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Exact request passed to the shared Resources/Drawable rendering owner.
///
/// The callee must resolve package assets, user overlays, theme and configuration at `generation`,
/// reject stale generations, reproduce `Drawable` intrinsic-size checks and return the PNG that
/// API-34's `Bitmap.compress(PNG, 100, ...)` would stream. No fallback is permitted.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct IconsResourceRenderRequest {
    /// User derived from the real Binder calling UID before leaving the Binder thread.
    pub user_id: u32,
    /// Resource package recovered from this process's opaque `IconsUriHelper` mapping.
    pub package_name: String,
    /// Integer resource identifier encoded in the second URI path segment.
    pub resource_id: i32,
    /// Current system theme/configuration generation against which rendering must be atomic.
    pub system_theme_config_generation: u64,
}

/// Narrow D04 seam for `Icon.createWithResource(...).loadDrawableAsUser(...)` plus PNG rendering.
pub trait IconsResourceAuthority: Send + Sync + 'static {
    /// Returns the current system theme/configuration generation at the background writer cut.
    fn current_system_theme_config_generation(&self) -> Result<u64, String>;

    /// Renders exactly one icon against the supplied current generation.
    fn render_icon_png_as_user(
        &self,
        request: &IconsResourceRenderRequest,
    ) -> Result<Vec<u8>, String>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ResourceInfo {
    package_name: String,
    resource_id: i32,
}

#[derive(Default)]
struct PackageIds {
    by_package: BTreeMap<String, String>,
    by_id: BTreeMap<String, String>,
}

/// Process singleton counterpart of API-34 `IconsUriHelper`.
///
/// Integration must share this exact instance with the TextClassifier response rewriter and the
/// provider factory. Mappings are intentionally process-lifetime and unbounded, matching AOSP.
pub struct IconsUriHelper {
    package_ids: Mutex<PackageIds>,
}

impl IconsUriHelper {
    fn new() -> Arc<Self> {
        let mut ids = PackageIds::default();
        ids.by_package
            .insert(ANDROID_PACKAGE.to_owned(), ANDROID_PACKAGE.to_owned());
        ids.by_id
            .insert(ANDROID_PACKAGE.to_owned(), ANDROID_PACKAGE.to_owned());
        Arc::new(Self {
            package_ids: Mutex::new(ids),
        })
    }

    /// Mirrors `IconsUriHelper.getContentUri(packageName, resId)`.
    pub fn get_content_uri(
        &self,
        package_name: &str,
        resource_id: i32,
    ) -> Result<ContentUri, ContentError> {
        if package_name.as_bytes().contains(&0) {
            return Err(ContentError::InvalidUri(
                "icon resource package contains NUL".to_owned(),
            ));
        }
        let mut ids = lock_unpoisoned(&self.package_ids);
        let package_id = match ids.by_package.get(package_name) {
            Some(package_id) => package_id.clone(),
            None => loop {
                let candidate = Uuid::new_v4().to_string();
                if ids.by_id.contains_key(&candidate) {
                    continue;
                }
                ids.by_package
                    .insert(package_name.to_owned(), candidate.clone());
                ids.by_id.insert(candidate.clone(), package_name.to_owned());
                break candidate;
            },
        };
        drop(ids);
        ContentUri::parse(format!(
            "content://{ICONS_AUTHORITY}/{package_id}/{resource_id}"
        ))
    }

    fn get_resource_info(&self, uri: &ContentUri) -> Option<ResourceInfo> {
        if uri.authority() != ICONS_AUTHORITY || uri.path_segments().len() < 2 {
            return None;
        }
        // `Uri.getPathSegments()` returns decoded segments. The shared ContentUri intentionally
        // retains its encoded spelling, so decode only the two owner-specific path items here.
        let package_id = decode_path_segment(&uri.path_segments()[0])?;
        let resource_id = decode_path_segment(&uri.path_segments()[1])?
            .parse::<i32>()
            .ok()?;
        let ids = lock_unpoisoned(&self.package_ids);
        ids.by_id
            .get(&package_id)
            .cloned()
            .map(|package_name| ResourceInfo {
                package_name,
                resource_id,
            })
    }
}

fn decode_path_segment(encoded: &str) -> Option<String> {
    let bytes = encoded.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = *bytes.get(index + 1)?;
            let low = *bytes.get(index + 2)?;
            decoded.push(
                hex_digit(high)?
                    .checked_mul(16)?
                    .checked_add(hex_digit(low)?)?,
            );
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

fn hex_digit(value: u8) -> Option<u8> {
    match value {
        b'0'..=b'9' => Some(value - b'0'),
        b'a'..=b'f' => Some(value - b'a' + 10),
        b'A'..=b'F' => Some(value - b'A' + 10),
        _ => None,
    }
}

struct OwnedContentFileDescriptor(OwnedFd);

impl ContentFileDescriptor for OwnedContentFileDescriptor {
    fn raw_fd(&self) -> i32 {
        self.0.as_raw_fd()
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum PublicationState {
    Constructed,
    Attached,
    Created,
    Published,
    Detached,
}

struct IconsProviderState {
    endpoint_id: u64,
    alive: AtomicBool,
    lifecycle: Mutex<PublicationState>,
    helper: Arc<IconsUriHelper>,
    resources: Mutex<Option<Arc<dyn IconsResourceAuthority>>>,
}

impl IconsProviderState {
    fn resource_authority(&self) -> Result<Arc<dyn IconsResourceAuthority>, ContentError> {
        if !self.alive.load(Ordering::Acquire) {
            return Err(ContentError::ProviderDead);
        }
        let resources = lock_unpoisoned(&self.resources).clone().ok_or_else(|| {
            ContentError::Operation(
                "IconsContentProvider D04 Resources owner is not attached".to_owned(),
            )
        })?;
        if !self.alive.load(Ordering::Acquire) {
            return Err(ContentError::ProviderDead);
        }
        Ok(resources)
    }

    fn ensure_alive(&self) -> Result<(), ContentError> {
        self.alive
            .load(Ordering::Acquire)
            .then_some(())
            .ok_or(ContentError::ProviderDead)
    }

    fn validate_uri(&self, uri: &ContentUri) -> Result<(), ContentError> {
        if uri.authority() == ICONS_AUTHORITY {
            Ok(())
        } else {
            Err(ContentError::InvalidUri(format!(
                "URI authority {:?} does not belong to {ICONS_AUTHORITY}",
                uri.authority()
            )))
        }
    }
}

struct IconsContentProviderEndpoint {
    state: Arc<IconsProviderState>,
}

impl ContentProviderEndpoint for IconsContentProviderEndpoint {
    fn endpoint_id(&self) -> u64 {
        self.state.endpoint_id
    }

    fn is_alive(&self) -> bool {
        self.state.alive.load(Ordering::Acquire)
    }

    fn get_type(
        &self,
        _attribution: &ContentAttribution,
        uri: &ContentUri,
    ) -> Result<Option<String>, ContentError> {
        self.state.ensure_alive()?;
        self.state.validate_uri(uri)?;
        Ok(Some(ICONS_MIME_TYPE.to_owned()))
    }

    fn query(
        &self,
        _attribution: &ContentAttribution,
        query: &ContentQuery,
    ) -> Result<Option<ContentQueryResult>, ContentError> {
        self.state.ensure_alive()?;
        self.state.validate_uri(&query.uri)?;
        Ok(None)
    }

    fn call(
        &self,
        _attribution: &ContentAttribution,
        call: &ContentCall,
    ) -> Result<Option<ContentCallResult>, ContentError> {
        self.state.ensure_alive()?;
        if call.authority != ICONS_AUTHORITY {
            return Err(ContentError::InvalidUri(format!(
                "call authority {:?} does not belong to {ICONS_AUTHORITY}",
                call.authority
            )));
        }
        Ok(None)
    }

    fn mutate(
        &self,
        _attribution: &ContentAttribution,
        mutation: &ContentMutation,
    ) -> Result<ContentMutationResult, ContentError> {
        self.state.ensure_alive()?;
        self.state.validate_uri(&mutation.uri)?;
        Ok(ContentMutationResult {
            affected_rows: 0,
            inserted_uri: None,
            generation: 0,
        })
    }

    fn open_file(
        &self,
        attribution: &ContentAttribution,
        uri: &ContentUri,
        _mode: &str,
    ) -> Result<Option<Box<dyn ContentFileDescriptor>>, ContentError> {
        self.state.ensure_alive()?;
        self.state.validate_uri(uri)?;
        let Some(resource) = self.state.helper.get_resource_info(uri) else {
            log::error!(
                "IconsContentProvider: No icon found for uri: {}",
                uri.encoded()
            );
            return Ok(None);
        };
        // BinderTransactionContext replaced the caller-supplied UID in the shared adapter before
        // this endpoint was entered. Capture the calling user before dispatching off Binder.
        let calling_user_id = attribution.calling_uid / ANDROID_USER_RANGE;
        let resources = self.state.resource_authority()?;

        let mut descriptors = [-1; 2];
        if unsafe { libc::pipe2(descriptors.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
            let error = std::io::Error::last_os_error();
            log::error!(
                "IconsContentProvider: Error opening pipe helper for icon at uri: {}: {error}",
                uri.encoded()
            );
            return Ok(None);
        }
        // SAFETY: pipe2 succeeded and returned two distinct owned descriptors.
        let read_side = unsafe { OwnedFd::from_raw_fd(descriptors[0]) };
        let write_side = unsafe { OwnedFd::from_raw_fd(descriptors[1]) };
        let state = Arc::clone(&self.state);
        let logged_uri = uri.encoded().to_owned();
        let task = move || {
            let result = (|| -> Result<(), String> {
                if !state.alive.load(Ordering::Acquire) {
                    return Err("provider detached before icon rendering".to_owned());
                }
                let generation = resources.current_system_theme_config_generation()?;
                let request = IconsResourceRenderRequest {
                    user_id: calling_user_id,
                    package_name: resource.package_name,
                    resource_id: resource.resource_id,
                    system_theme_config_generation: generation,
                };
                let png = resources.render_icon_png_as_user(&request)?;
                if png.is_empty() {
                    return Err("Resources owner returned an empty PNG".to_owned());
                }
                if !state.alive.load(Ordering::Acquire) {
                    return Err("provider detached while rendering icon".to_owned());
                }
                let mut output = File::from(write_side);
                output.write_all(&png).map_err(|error| error.to_string())?;
                output.flush().map_err(|error| error.to_string())
            })();
            if let Err(error) = result {
                // Dropping the write side (including every error branch) gives the reader EOF.
                log::error!(
                    "IconsContentProvider: Error retrieving icon for uri: {logged_uri}: {error}"
                );
            }
        };
        AsyncTaskExecutor::process_shared()
            .execute_async_task(task)
            .map_err(|error| {
                log::error!(
                    "IconsContentProvider: Error scheduling pipe writer for uri: {}: {error}",
                    uri.encoded()
                );
                ContentError::Operation(format!("icon pipe writer rejected: {error}"))
            })?;
        Ok(Some(Box::new(OwnedContentFileDescriptor(read_side))))
    }
}

struct NativeIconsContentProvider {
    state: Arc<IconsProviderState>,
    expected_context: NativeContentProviderContext,
    expected_info: ContentProviderPublicationInfo,
}

impl NativeContentProvider for NativeIconsContentProvider {
    fn transport(&self) -> Arc<dyn ContentProviderEndpoint> {
        Arc::new(IconsContentProviderEndpoint {
            state: Arc::clone(&self.state),
        })
    }

    fn attach_info(
        &mut self,
        context: &NativeContentProviderContext,
        info: &ContentProviderPublicationInfo,
    ) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        (|| {
        if context.package_name != self.expected_context.package_name
            || context.process_name != self.expected_context.process_name
            || context.uid != self.expected_context.uid
            || context.user_id != self.expected_context.user_id
            || context.package_generation != self.expected_context.package_generation
            || context.resources_package_generation
                != self.expected_context.resources_package_generation
            || context.split_name != self.expected_context.split_name
            || context.attribution_tag != self.expected_context.attribution_tag
            || context.direct_boot_aware != self.expected_context.direct_boot_aware
            || info != &self.expected_info
        {
            return Err(
                "IconsContentProvider attachInfo changed its frozen component facts".into(),
            );
        }
        let mut lifecycle = lock_unpoisoned(&self.state.lifecycle);
        if *lifecycle != PublicationState::Constructed {
            return Err("IconsContentProvider attachInfo was not exact-once".into());
        }
        *lifecycle = PublicationState::Attached;
        // Original IconsContentProvider.onCreate returns true inside base attachInfo;
        // ActivityThread ignores that result and never invokes a second lifecycle callback.
        *lifecycle = PublicationState::Created;
        Ok::<_, native_framework::native_activity_thread_runtime::ActivityThreadStartupError>(())
        })().map_err(native_framework::native_activity_thread_runtime::ActivityThreadStartupError::into_callback_failure)
    }

    fn acknowledge_activity_thread_publication(&mut self, endpoint_id: u64) -> Result<(), String> {
        if endpoint_id != self.state.endpoint_id {
            return Err("IconsContentProvider publication endpoint identity changed".into());
        }
        let mut lifecycle = lock_unpoisoned(&self.state.lifecycle);
        if *lifecycle != PublicationState::Created {
            return Err(
                "IconsContentProvider publication acknowledgement was not exact-once".into(),
            );
        }
        *lifecycle = PublicationState::Published;
        Ok(())
    }

    fn detach_from_activity_thread(&mut self, endpoint_id: u64) -> Result<(), String> {
        if endpoint_id != self.state.endpoint_id {
            return Err("IconsContentProvider detach endpoint identity changed".into());
        }
        if !self.state.alive.swap(false, Ordering::AcqRel) {
            return Err("IconsContentProvider detach was not exact-once".into());
        }
        let mut lifecycle = lock_unpoisoned(&self.state.lifecycle);
        if *lifecycle == PublicationState::Detached {
            return Err("IconsContentProvider detach was not exact-once".into());
        }
        *lifecycle = PublicationState::Detached;
        lock_unpoisoned(&self.state.resources).take();
        Ok(())
    }
}

fn validate_framework_component(
    context: &NativeContentProviderContext,
    info: &ContentProviderPublicationInfo,
) -> Result<(), String> {
    if context.package_name != ANDROID_PACKAGE
        || context.process_name != SYSTEM_PROCESS
        || context.uid != SYSTEM_UID
        || context.user_id != 0
        || context.package_generation == 0
        || context.resources_package_generation != context.package_generation
        || context.split_name.is_some()
        || !context.direct_boot_aware
        || info.package_generation != context.package_generation
        || info.package_name != ANDROID_PACKAGE
        || info.class_name != ICONS_PROVIDER_CLASS
        || info.process_name != SYSTEM_PROCESS
        || info.split_name.is_some()
        || info.user_id != 0
        || info.uid != SYSTEM_UID
        || !info.installed
        || info.hidden
        || info.stopped
        || info.instant_app
        || info.suspended
        || !info.component_manifest_enabled
        || !info.component_effective_enabled
        || !info.application_manifest_enabled
        || !info.application_effective_enabled
        || !info.exported
        || !info.direct_boot_aware
        || info.read_permission.is_some()
        || info.write_permission.is_some()
        || info.grant_uri_permissions
        || info.force_uri_permissions
        || !info.uri_permission_patterns.is_empty()
        || !info.path_permissions.is_empty()
        || info.multiprocess
        || !info.single_user
        || info.syncable
        || !info.system_app
        || info.loaded_package.is_some()
        || info.declared_raw_authority != ICONS_AUTHORITY
        || info.declared_authority_segments != [ICONS_AUTHORITY.to_owned()]
        || info.registered_authority.as_deref() != Some(ICONS_AUTHORITY)
        || info.registered_authority_segments != [ICONS_AUTHORITY.to_owned()]
        || info.process.package_name != ANDROID_PACKAGE
        || info.process.process_name != SYSTEM_PROCESS
        || info.process.uid != SYSTEM_UID
        || info.process.user_id != 0
    {
        return Err(
            "IconsContentProvider does not match its framework manifest component/context"
                .to_owned(),
        );
    }
    Ok(())
}

/// Integration-owned factory dependency for ActivityThread's frozen framework component seam.
pub struct NativeIconsContentProviderHostFactory {
    helper: Arc<IconsUriHelper>,
    resources: Option<Arc<dyn IconsResourceAuthority>>,
}

impl NativeIconsContentProviderHostFactory {
    /// Creates the one framework-component factory with the real shared Resources authority.
    pub fn new(resources: Arc<dyn IconsResourceAuthority>) -> Arc<Self> {
        Arc::new(Self {
            helper: IconsUriHelper::new(),
            resources: Some(resources),
        })
    }

    /// Creates the exact boot/publication owner before D04's Resources rendering seam is reached.
    ///
    /// The provider lifecycle and URI mapping are fully live. `openFile` remains fail-closed
    /// until Integration supplies the real Resources owner in the D04 delivery batch; no icon,
    /// package asset, generation or rendering result is synthesized here.
    pub fn new_pending_resources() -> Arc<Self> {
        Arc::new(Self {
            helper: IconsUriHelper::new(),
            resources: None,
        })
    }

    /// Returns the exact helper that the TextClassifier response rewriter must use.
    pub fn uri_helper(&self) -> Arc<IconsUriHelper> {
        Arc::clone(&self.helper)
    }
}

impl NativeIconsSystemProviderHostFactory for NativeIconsContentProviderHostFactory {
    fn instantiate_icons_provider(
        &self,
        endpoint_id: u64,
        context: &NativeContentProviderContext,
        info: &ContentProviderPublicationInfo,
    ) -> Result<Box<dyn NativeContentProvider>, native_framework::native_activity_thread_runtime::ActivityThreadStartupError> {
        if endpoint_id == 0 {
            return Err("IconsContentProvider endpoint identity is zero".into());
        }
        validate_framework_component(context, info)?;
        Ok(Box::new(NativeIconsContentProvider {
            state: Arc::new(IconsProviderState {
                endpoint_id,
                alive: AtomicBool::new(true),
                lifecycle: Mutex::new(PublicationState::Constructed),
                helper: Arc::clone(&self.helper),
                resources: Mutex::new(self.resources.clone()),
            }),
            expected_context: context.clone(),
            expected_info: info.clone(),
        }))
    }
}
