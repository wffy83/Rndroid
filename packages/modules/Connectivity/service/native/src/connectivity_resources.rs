// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ConnectivityResources' retained package Context and selected Resources.
//! DeviceConfigUtils owns the original fresh package-name lookup; this owner only caches the
//! ContextImpl-created resource package Context.

use native_context_sdk::Context as NativeApplicationContext;
use native_handler_runtime::CallbackFailure;
use native_monitor_client::Monitor;
use native_system_resources_client::{ResourceReadError, Resources};
use std::fmt;
use std::sync::Mutex;

/// The original lookup, package Context and Resources failures remain distinct.
#[derive(Debug)]
pub enum ConnectivityResourcesError {
    /// The original DeviceConfigUtils package selection failed.
    PackageQuery(native_net_device_config_utils_client::Error),
    /// ContextImpl.createPackageContext failed or returned NameNotFound.
    PackageContext(CallbackFailure),
    /// The selected Context did not bind its own Resources.
    ResourceBinding(ResourceReadError),
    /// The original Resources.getBoolean/getInteger/getIntArray failed.
    ResourceRead(ResourceReadError),
    /// The original Resources.getStringArray failed.
    StringArrayRead(ResourceReadError),
    /// Original null Resources dereference at the selected getter, not package lookup failure.
    Original(CallbackFailure),
}
impl fmt::Display for ConnectivityResourcesError {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PackageQuery(value) => write!(output, "DeviceConfigUtils package query: {value}"),
            Self::PackageContext(value) => fmt::Display::fmt(value, output),
            Self::ResourceBinding(value) => {
                write!(output, "Connectivity resource binding: {value}")
            }
            Self::ResourceRead(value) => write!(output, "Connectivity Resources: {value}"),
            Self::StringArrayRead(value) => write!(output, "Connectivity Resources: {value}"),
            Self::Original(value) => fmt::Display::fmt(value, output),
        }
    }
}
impl std::error::Error for ConnectivityResourcesError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::PackageQuery(value) => Some(value),
            Self::PackageContext(value) => Some(value),
            Self::Original(value) => Some(value),
            Self::ResourceBinding(value)
            | Self::ResourceRead(value)
            | Self::StringArrayRead(value) => Some(value),
        }
    }
}

impl ConnectivityResourcesError {
    /// Preserves a resident Framework Throwable when this failure escapes a Handler callback.
    pub fn into_callback_failure(self) -> CallbackFailure {
        match self {
            Self::PackageContext(failure) | Self::Original(failure) => failure,
            Self::PackageQuery(native_net_device_config_utils_client::Error::Framework(error)) =>
                error.into_callback_failure(),
            Self::ResourceBinding(error) | Self::ResourceRead(error) | Self::StringArrayRead(error) =>
                resource_read_failure(error),
            other => CallbackFailure::new(other),
        }
    }
}

/// Transfers the Resources SDK producer's actual exception without replacing its readout.
pub fn resource_read_failure(mut error: ResourceReadError) -> CallbackFailure {
    match error.original.take() {
        Some(original) => native_binder_failure_sdk::status_to_callback_failure(
            binder::Status::new_service_specific_error_str(0, Some(&error.message))
                .with_local_exception(original)),
        None => CallbackFailure::new(error),
    }
}

/// The only cache is the original ConnectivityResources.mResourcesContext. It retains the
/// selected Context/LoadedApk ResourcesImpl, not a locally copied resource table.
pub struct ConnectivityResources {
    context: NativeApplicationContext,
    // Java's synchronized getResourcesContext is reentrant. RefCell borrowing ends before
    // the PackageManager/Context calls, so synchronous same-thread callbacks can reenter.
    monitor: Monitor,
    resources_context: Mutex<Option<NativeApplicationContext>>,
}
impl ConnectivityResources {
    /// Corresponds to `new ConnectivityResources(context)` with no eager package query.
    pub fn new(context: NativeApplicationContext) -> Self {
        Self {
            context,
            monitor: Monitor::new(),
            resources_context: Mutex::new(None),
        }
    }

    /// The first getResourcesContext performs the actual fixed-action, MATCH_SYSTEM_ONLY query
    /// through this Context's cached ApplicationPackageManager. Neither this owner nor Host
    /// enumerates manifests or sorts resolver results.
    pub fn get_resources_context(
        &self,
    ) -> Result<NativeApplicationContext, ConnectivityResourcesError> {
        let _monitor = self.monitor.enter();
        if let Some(context) = self
            .resources_context
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
        {
            return Ok(context.clone());
        }
        let package_name =
            native_net_device_config_utils_client::get_connectivity_resources_package_name(
                &self.context,
            )
            .map_err(ConnectivityResourcesError::PackageQuery)?;
        let package = self.context
            .create_package_context_resource_only(
                &package_name,
                self.context.user_id(),
            )
            .map_err(|error| {
                let not_found = error.is_name_not_found();
                let failure = error.into_callback_failure();
                ConnectivityResourcesError::PackageContext(if not_found {
                    native_context_sdk::illegal_state_with_cause("Resolved package not found", failure)
                } else { failure })
            })?;
        *self
            .resources_context
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(package.clone());
        Ok(package)
    }

    /// `ConnectivityResources.get().getResources()` after selecting the resource APK.
    pub fn get(
        &self,
    ) -> Result<Option<Resources>, ConnectivityResourcesError> {
        self.get_resources_context()?
            .context_resources()
            .map_err(ConnectivityResourcesError::ResourceBinding)
    }
}

/// The selected module's aapt IDs, resolved against that same retained package Resources.
/// Never substitutes framework/system Resources or XML defaults for product overlays.
pub struct ConnectivityResourceValues<'a> {
    resources: &'a Option<Resources>,
}
impl<'a> ConnectivityResourceValues<'a> {
    /// Retains the selected package ResourcesImpl for compiled aapt resource IDs.
    pub fn new(resources: &'a Option<Resources>) -> Self {
        Self { resources }
    }

    fn resources(&self) -> Result<&Resources, ConnectivityResourcesError> {
        self.resources.as_ref().ok_or_else(|| ConnectivityResourcesError::Original(
            native_context_sdk::null_pointer_failure()))
    }
    /// Original `Resources.getBoolean` on the selected APK.
    pub fn boolean(&self, id: u32) -> Result<bool, ConnectivityResourcesError> {
        self.resources()?
            .boolean(id)
            .map_err(ConnectivityResourcesError::ResourceRead)
    }
    /// Original `Resources.getInteger` on the selected APK.
    pub fn integer(&self, id: u32) -> Result<i32, ConnectivityResourcesError> {
        self.resources()?
            .integer(id)
            .map_err(ConnectivityResourcesError::ResourceRead)
    }
    /// Original `Resources.getIntArray` on the selected APK.
    pub fn int_array(&self, id: u32) -> Result<Vec<i32>, ConnectivityResourcesError> {
        self.resources()?
            .int_array(id)
            .map_err(ConnectivityResourcesError::ResourceRead)
    }
    /// Original `Resources.getStringArray` on the selected APK.
    pub fn string_array(&self, id: u32) -> Result<Vec<Option<String>>, ConnectivityResourcesError> {
        self.resources()?
            .string_array_classified(id)
            .map_err(ConnectivityResourcesError::StringArrayRead)
    }
}
