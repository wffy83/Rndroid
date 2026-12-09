// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Package's ModuleInfoProvider. Metadata readiness is not the configured package name.
#[cfg(target_os = "android")]
use std::sync::Arc;
use std::sync::Mutex;

#[derive(Default)]
struct State {
    package_name: Option<String>,
    metadata_loaded: bool,
}

#[derive(Default)]
pub(super) struct ModuleInfoProvider {
    state: Mutex<State>,
    #[cfg(target_os = "android")]
    package_manager: Mutex<Option<Arc<native_framework::native_package_client::NativePackageClient>>>,
}

/// Original Context operations; the adapter retains the actual system Context/ActivityThread.
#[cfg(target_os = "android")]
pub trait ModuleInfoContextSource {
    /// Resources.getString(config_defaultModuleMetadataProvider), at systemReady time.
    fn configured_provider(&self) -> Result<String, String>;
    /// Context.createPackageContext(flags=0). None is NameNotFound, not a swallowed owner error.
    fn create_package_context(
        &self,
        name: &str,
    ) -> Result<Option<native_framework::native_context_impl::NativeApplicationContext>, native_framework::native_handler_runtime::CallbackFailure>;
}

enum ContextStartupFailure {
    Original(native_framework::native_handler_runtime::CallbackFailure),
    Boundary(String),
}
impl From<String> for ContextStartupFailure {
    fn from(detail: String) -> Self { Self::Boundary(detail) }
}
impl From<native_framework::native_handler_runtime::CallbackFailure> for ContextStartupFailure {
    fn from(error: native_framework::native_handler_runtime::CallbackFailure) -> Self { Self::Original(error) }
}
impl ContextStartupFailure {
    fn into_callback_failure(self) -> native_framework::native_handler_runtime::CallbackFailure {
        match self { Self::Original(error) => error,
            Self::Boundary(detail) => native_framework::native_context_impl::resource_context_boundary(detail) }
    }
}

impl ModuleInfoProvider {
    pub(super) fn package_name(&self) -> Result<String, String> {
        let state = self
            .state
            .lock()
            .map_err(|_| "ModuleInfo state lock poisoned".to_owned())?;
        if !state.metadata_loaded {
            return Err("Call to getVersion before metadata loaded".to_owned());
        }
        state
            .package_name
            .clone()
            .ok_or_else(|| "ModuleInfo package name is null".to_owned())
    }

    #[cfg(target_os = "android")]
    fn package_manager(&self) -> Result<Arc<native_framework::native_package_client::NativePackageClient>, String> {
        if let Some(manager) = self
            .package_manager
            .lock()
            .map_err(|_| "ModuleInfo PackageManager lock poisoned".to_owned())?
            .as_ref()
        {
            return Ok(Arc::clone(manager));
        }
        let binder = native_framework::native_framework_service_manager::get_service("package")
            .map_err(|e| format!("ModuleInfo ServiceManager: {e:?}"))?
            .ok_or_else(|| "ModuleInfo PackageManager is null".to_owned())?;
        let manager = Arc::new(native_framework::native_package_client::NativePackageClient::new(
            binder::FromIBinder::try_from(binder)
                .map_err(|e| format!("ModuleInfo PackageManager: {e:?}"))?,
        ));
        *self
            .package_manager
            .lock()
            .map_err(|_| "ModuleInfo PackageManager lock poisoned".to_owned())? =
            Some(Arc::clone(&manager));
        Ok(manager)
    }

    #[cfg(target_os = "android")]
    pub(super) fn system_ready(&self, context: &dyn ModuleInfoContextSource) -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
        (|| -> Result<_, ContextStartupFailure> {
        let name = context.configured_provider()?;
        self.state
            .lock()
            .map_err(|_| "ModuleInfo state lock poisoned".to_owned())?
            .package_name = Some(name.clone());
        if name.is_empty() {
            warn("No configured module metadata provider.");
            return Ok(()); // Metadata is still not loaded.
        }
        // The direct IPackageManager query precedes createPackageContext's separate cached
        // ApplicationInfo query. No ModuleInfo-local Package or resources cache is introduced.
        let info = match self.package_manager()?.package_info(&name, 0x80, 0) {
            Ok(info) => info,
            Err(error)
                if error.exception_code() == binder::ExceptionCode::TRANSACTION_FAILED
                    && error.transaction_error() != binder::StatusCode::PERMISSION_DENIED =>
            {
                warn(&format!(
                    "Unable to discover metadata package: {name}: {error:?}"
                ));
                return Ok(());
            }
            Err(error) => return Err(format!("ModuleInfo getPackageInfo: {error:?}").into()),
        };
        let Some(package_context) = context.create_package_context(&name)? else {
            warn(&format!("Unable to discover metadata package: {name}"));
            return Ok(());
        };
        // A null PackageInfo or metadata Bundle is an uncaught null dereference in AOSP.
        let metadata = info
            .ok_or_else(|| "ModuleInfo PackageInfo is null".to_owned())?
            .applicationMetadata
            .ok_or_else(|| "ModuleInfo application metadata is null".to_owned())?;
        let mut resource_id = 0;
        for value in metadata {
            let value = value
                .ok_or_else(|| "ModuleInfo metadata transport contains a null entry".to_owned())?;
            if value.name == "android.content.pm.MODULE_METADATA" {
                if !matches!(value.kind, 2 | 4) {
                    return Err(
                        "ModuleInfo Bundle.getInt wrong-type warning/default path is unfinished"
                            .to_owned().into(),
                    );
                }
                resource_id = value.bits as u32;
                break;
            }
        }
        let mut parser = package_context.context_xml(resource_id)?;
        let result = read_metadata(&mut parser);
        parser.close(); // AOSP finally: even malformed XML closes the original owner cursor.
        match result {
            Ok(()) => {}
            Err(MetadataFailure::Parse(error)) => {
                warn(&format!("Error parsing module metadata: {error}"))
            }
            Err(MetadataFailure::Resource(error)) => {
                self.state
                    .lock()
                    .map_err(|_| "ModuleInfo state lock poisoned".to_owned())?
                    .metadata_loaded = true;
                return Err(error.into());
            }
            // An unimplemented operation is not an Android parse error or an empty module set.
            Err(MetadataFailure::Unfinished(error)) => return Err(error.into()),
        }
        self.state
            .lock()
            .map_err(|_| "ModuleInfo state lock poisoned".to_owned())?
            .metadata_loaded = true;
        Ok(())
        })().map_err(ContextStartupFailure::into_callback_failure)
    }
}

#[cfg(target_os = "android")]
fn warn(message: &str) {
    native_framework::native_log_output::warning(
        native_framework::native_log_output::SYSTEM,
        "PackageManager.ModuleInfoProvider",
        message,
    );
}

#[cfg(target_os = "android")]
enum MetadataFailure {
    Parse(String),
    Resource(String),
    Unfinished(String),
}

#[cfg(target_os = "android")]
fn read_metadata(
    parser: &mut native_framework::native_system_resources_client::XmlResourceParser,
) -> Result<(), MetadataFailure> {
    use native_framework::native_system_resources_client::XmlResourceError;
    let next = |parser: &mut native_framework::native_system_resources_client::XmlResourceParser| {
        parser.next_event().map_err(|e| match e {
            XmlResourceError::Parser(e) => MetadataFailure::Parse(e),
            XmlResourceError::Resource(e) => MetadataFailure::Resource(e),
        })
    };
    // XmlUtils.beginDocument skips everything up to the first start tag or END_DOCUMENT.
    loop {
        let event = next(parser)?;
        if event.event_type == 1 {
            return Err(MetadataFailure::Parse("No start tag found".to_owned()));
        }
        if event.event_type == 2 {
            if event.name.as_deref() != Some("module-metadata") {
                return Err(MetadataFailure::Parse(format!(
                    "Unexpected start tag: found {:?}, expected 'module-metadata'",
                    event.name
                )));
            }
            break;
        }
    }
    loop {
        let event = next(parser)?;
        if event.event_type == 1 {
            return Ok(());
        }
        if event.event_type != 2 {
            continue;
        } // XmlUtils.nextElement, not a depth-limited walk.
        if event.name.as_deref() != Some("module") {
            warn(&format!(
                "Unexpected metadata element: {}",
                event.name.as_deref().unwrap_or("null")
            ));
            return Ok(()); // AOSP clears the map, then exits the parse loop.
        }
        return Err(MetadataFailure::Unfinished(
            "ModuleInfo module entries require Resources.getText/ApexManager mapping; current-path implementation is unfinished".to_owned()));
    }
}
