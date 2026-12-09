// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Final PermissionController APK's six bind-time Provider image adapters.
//!
//! Framework owns SearchIndexablesProvider's prefix, the same ContentProvider
//! superclass and Transport. This APP owns only its concrete body; Car UI and
//! AndroidX onCreate continue to use their original AAR owners. Unreached indexing
//! and Car UI request bodies remain explicit missing paths, not empty results.
use super::*;
use native_content_provider_image_abi as image;
use native_database_cursor_client::{dispatch_failure, Failure, Text};

const PROVIDER_ON_LOW_MEMORY: u32 = 3;
const PROVIDER_ON_TRIM_MEMORY: u32 = 4;
const PROVIDER_ENDPOINT_ID: u32 = 5;
const PROVIDER_IS_ALIVE: u32 = 6;
const PROVIDER_ERROR: i32 = 1;

#[derive(Clone, Copy)]
enum ProviderClass { Permission, Role, SafetyCenter, AndroidxStartup, CarUiInstaller, SearchResults }
impl ProviderClass {
    fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "com.android.permissioncontroller.permission.service.PermissionSearchIndexablesProvider" => Self::Permission,
            "com.android.permissioncontroller.role.service.RoleSearchIndexablesProvider" => Self::Role,
            "com.android.permissioncontroller.safetycenter.service.SafetyCenterSearchIndexablesProvider" => Self::SafetyCenter,
            "androidx.startup.InitializationProvider" => Self::AndroidxStartup,
            "com.android.car.ui.core.CarUiInstaller" => Self::CarUiInstaller,
            "com.android.car.ui.core.SearchResultsProvider" => Self::SearchResults,
            _ => return None,
        })
    }
    fn name(self) -> &'static str {
        match self {
            Self::Permission => "com.android.permissioncontroller.permission.service.PermissionSearchIndexablesProvider",
            Self::Role => "com.android.permissioncontroller.role.service.RoleSearchIndexablesProvider",
            Self::SafetyCenter => "com.android.permissioncontroller.safetycenter.service.SafetyCenterSearchIndexablesProvider",
            Self::AndroidxStartup => "androidx.startup.InitializationProvider",
            Self::CarUiInstaller => "com.android.car.ui.core.CarUiInstaller",
            Self::SearchResults => "com.android.car.ui.core.SearchResultsProvider",
        }
    }
    fn interface_abi(self) -> u32 {
        match self {
            Self::Permission | Self::Role | Self::SafetyCenter => image::SEARCH_INDEXABLES_VERSION,
            Self::AndroidxStartup | Self::CarUiInstaller | Self::SearchResults => image::VERSION,
        }
    }
    fn simple_name(self) -> &'static str {
        match self {
            Self::Permission => "PermissionSearchIndexablesProvider",
            Self::Role => "RoleSearchIndexablesProvider",
            Self::SafetyCenter => "SafetyCenterSearchIndexablesProvider",
            Self::AndroidxStartup => "InitializationProvider",
            Self::CarUiInstaller => "CarUiInstaller",
            Self::SearchResults => "SearchResultsProvider",
        }
    }
    fn pending_request(self) -> &'static str {
        match self {
            Self::Permission | Self::Role | Self::SafetyCenter =>
                "SearchIndexablesProvider request requires the unmigrated Permission/Role/SafetyCenter indexing owner",
            Self::CarUiInstaller => "CarUiInstaller request method requires the Car UI ContentProvider operation adapter",
            Self::SearchResults => "SearchResultsProvider request requires the Car UI ContentValues/MatrixCursor owner",
            Self::AndroidxStartup => "InitializationProvider request method requires the AndroidX ContentProvider operation adapter",
        }
    }
    fn request_failure(self) -> ProviderCallbackError {
        match self {
            Self::AndroidxStartup => native_throwable_sdk::illegal_state_message(
                Some(&"Not allowed.".encode_utf16().collect::<Vec<_>>())).into(),
            _ => self.pending_request().to_owned().into(),
        }
    }
}
struct Provider {
    superclass: native_content_provider_client::ContentProvider,
    class: ProviderClass,
    application: Arc<PermissionControllerImageApplication>,
}
static OPERATIONS: image::OperationsV3 = image::OperationsV3 {
    legacy: image::OperationsV1 { struct_size: size_of::<image::OperationsV3>() as u32,
        reserved: 0, domain: image::DOMAIN, dispatch: Some(dispatch) },
    attach, provider_name, query, get_type, insert, delete, superclass, call, provider_simple_name,
};

pub(super) unsafe fn instantiate(class_name: &str,
    application: Arc<PermissionControllerImageApplication>, out: *mut FfiComponentV2)
    -> Result<i32, CallbackFailure> {
    let Some(class) = ProviderClass::from_name(class_name) else { return Ok(IMAGE_COMPONENT_NOT_FOUND); };
    // Runs the original constructor before the concrete APP allocation. The
    // resulting SAME Framework base is retained independently by the receipt reader.
    let superclass = native_content_provider_client::ContentProvider::new()?;
    let provider = Box::new(Provider { superclass, class, application });
    write_component(out, Box::into_raw(provider).cast(), class.interface_abi(),
        ptr::addr_of!(OPERATIONS).cast(), destroy);
    Ok(IMAGE_OK)
}

// The Framework component/code root outlives destruction and the SDK release return.
// API: M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn destroy(instance: *mut c_void) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !instance.is_null() { drop(Box::from_raw(instance.cast::<Provider>())); }
    }));
}
unsafe fn provider<'a>(instance: *mut c_void) -> Result<&'a Provider, ProviderCallbackError> {
    instance.cast::<Provider>().as_ref()
        .ok_or_else(|| "null PermissionController Provider instance".to_owned().into())
}
fn finish(body: impl FnOnce() -> Result<(), ProviderCallbackError>) -> Failure {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(Ok(())) => Failure::success(),
        Ok(Err(error)) => dispatch_failure(error.into_callback_failure()),
        Err(_) => dispatch_failure(ProviderCallbackError::from(
            "PermissionController Provider callback panicked".to_owned()).into_callback_failure()),
    }
}
fn on_create(provider: &Provider, context: &native_application_abi::Context,
    attachment: &image::Attachment) -> Result<(), ProviderCallbackError> {
    // ContentProvider.attachInfo ignores the original virtual onCreate boolean.
    let _created = match provider.class {
        ProviderClass::Permission | ProviderClass::SafetyCenter => true, // inherited Base onCreate.
        ProviderClass::Role => {
            // RoleParserInitializer.initialize only assigns the getXml(R.xml.roles)
            // supplier; it neither reads resources nor parses roles here. The existing
            // Native RoleParser directly uses that same generated APK R.xml.roles.
            true
        },
        ProviderClass::CarUiInstaller => native_car_ui_lib::installer_on_create(
            &provider.application.base, car_ui_resource_ids::CAR_UI_PLUGIN_PACKAGE_PROVIDER_AUTHORITY_NAME)?,
        ProviderClass::SearchResults => native_car_ui_lib::search_results_on_create(),
        ProviderClass::AndroidxStartup => {
            let source = unsafe { attachment.source_binding()? };
            native_androidx_startup_runtime::provider_on_create(
                &provider.application.startup_class_fields,
                Some(&native_context_sdk::Context::from_borrowed(context)), &source,
                androidx_startup_resource_ids::ANDROIDX_STARTUP,
                |context, source, eager| provider.application.process_class_fields
                    .initialize(context, source, eager).map(|owner|
                        owner as native_androidx_startup_runtime::InitializerResult))?
        },
    };
    Ok(())
}

// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo), M:android.content.ContentProvider#onCreate()
unsafe extern "C" fn attach(instance: *mut c_void, attachment: *const image::Attachment) -> Failure {
    finish(|| {
        let attachment = attachment.as_ref().ok_or_else(|| "missing Provider attachment".to_owned())?;
        attachment.validate()?;
        let context = attachment.context.as_ref().ok_or_else(|| "missing actual Provider Context".to_owned())?;
        let _code_source = attachment.code_source.as_ref().ok_or_else(|| "missing Provider code source".to_owned())?;
        let provider = provider(instance)?;
        let simple: Vec<u16> = provider.class.simple_name().encode_utf16().collect();
        // These allocations inherit attachInfo. SearchIndexables validation has
        // already run at its override's pre-super position. Commit THIS original
        // superclass and run onCreate only in its once-only block; retain partial
        // superclass state on failure, without a second Application/Context attach.
        if image::attach_superclass(attachment, provider.superclass.as_reference(), &simple)? {
            on_create(provider, context, attachment)?;
        }
        Ok(())
    })
}
// Reference to the original base, not a private APP-exported transport or another owner.
// API: C:android.content.ContentProvider#<init>()
unsafe extern "C" fn superclass(instance: *mut c_void) -> native_content_provider_abi::Reference {
    (*instance.cast::<Provider>()).superclass.as_reference()
}
// Same-object receipt metadata for the original public attachInfo/query paths:
// debug logging uses getClass().getSimpleName before onCreate; a non-null query
// uses Transport.getProviderName/getClass().getName for the bulk-cursor adaptor.
// This is not an independent class query or an APP-created Class/Transport owner.
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo), M:android.content.ContentProvider#query(android.net.Uri,String[],String,String[],String)
unsafe extern "C" fn provider_name(instance: *mut c_void, output: *mut c_void,
    receive: image::TextReceiver) -> Failure {
    finish(|| {
        let name: Vec<u16> = provider(instance)?.class.name().encode_utf16().collect();
        receive(output, Text { data: name.as_ptr(), length: name.len() });
        Ok(())
    })
}
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo)
unsafe extern "C" fn provider_simple_name(instance: *mut c_void, output: *mut c_void,
    receive: image::TextReceiver) -> Failure {
    finish(|| {
        let name: Vec<u16> = provider(instance)?.class.simple_name().encode_utf16().collect();
        receive(output, Text { data: name.as_ptr(), length: name.len() });
        Ok(())
    })
}
// These required override slots retain the explicit missing indexing/SearchResults
// boundary. CarUiInstaller's genuine null/zero and Startup's original exception
// are leaf method bodies, not substitutions for unimplemented data owners.
// API: M:android.content.ContentProvider#query(android.net.Uri,String[],String,String[],String)
unsafe extern "C" fn query(instance: *mut c_void, _: *const image::Attribution,
    _: *const image::CursorQuery, output: *mut c_void, receive: image::CursorReceiver) -> Failure {
    finish(|| {
        match provider(instance)?.class {
            ProviderClass::CarUiInstaller => { receive(output, ptr::null(), ptr::null()); Ok(()) },
            class => Err(class.request_failure()),
        }
    })
}
// API: M:android.content.ContentProvider#getType(android.net.Uri)
unsafe extern "C" fn get_type(instance: *mut c_void, _: *const image::Attribution,
    _: *const image::UriReference, output: *mut c_void, receive: image::TextReceiver) -> Failure {
    finish(|| {
        match provider(instance)?.class {
            ProviderClass::CarUiInstaller => { receive(output, Text { data: ptr::null(), length: 0 }); Ok(()) },
            class => Err(class.request_failure()),
        }
    })
}
// API: M:android.content.ContentProvider#insert(android.net.Uri,android.content.ContentValues)
unsafe extern "C" fn insert(instance: *mut c_void, _: *const image::Attribution,
    _: *const image::UriReference, _: *const native_content_values_abi::Reference,
    output: *mut c_void, receive: image::UriReceiver) -> Failure {
    finish(|| {
        match provider(instance)?.class {
            ProviderClass::CarUiInstaller => { receive(output, ptr::null()); Ok(()) },
            class => Err(class.request_failure()),
        }
    })
}
// API: M:android.content.ContentProvider#delete(android.net.Uri,String,String[])
unsafe extern "C" fn delete(instance: *mut c_void, _: *const image::Attribution,
    _: *const image::Delete, output: *mut i32) -> Failure {
    finish(|| {
        match provider(instance)?.class {
            ProviderClass::CarUiInstaller => {
                *output.as_mut().ok_or_else(|| "missing Provider delete result".to_owned())? = 0;
                Ok(())
            },
            class => Err(class.request_failure()),
        }
    })
}
// All six inherit the original ContentProvider.call default null Bundle.
// API: M:android.content.ContentProvider#call(String,String,String,android.os.Bundle), M:android.content.ContentProvider#call(String,String,android.os.Bundle)
unsafe extern "C" fn call(instance: *mut c_void, _: *const image::Attribution,
    _: *const image::Call, output: *mut c_void, receive: image::CallReceiver) -> Failure {
    finish(|| { provider(instance)?; receive(output, ptr::null()); Ok(()) })
}

unsafe fn write_response(response: &mut image::DomainResponse, payload: &[u8]) -> i32 {
    if payload.len() as u64 > response.payload_capacity { return PROVIDER_ERROR; }
    if !payload.is_empty() { ptr::copy_nonoverlapping(payload.as_ptr(), response.payload, payload.len()); }
    response.payload_size = payload.len() as u64;
    0
}
unsafe fn dispatch_impl(instance: *mut c_void, request: *const image::DomainRequest,
    response: *mut image::DomainResponse) -> Result<i32, ProviderCallbackError> {
    provider(instance)?;
    let request = request.as_ref().ok_or_else(|| "null Provider request".to_owned())?;
    let response = response.as_mut().ok_or_else(|| "null Provider response".to_owned())?;
    if request.struct_size != size_of::<image::DomainRequest>() as u32 || request.reserved != 0
        || request.handle_count != 0 || !request.handles.is_null()
        || request.payload_size > MAX_DOMAIN_PAYLOAD_SIZE as u64
        || (request.payload_size != 0 && request.payload.is_null())
        || response.struct_size != size_of::<image::DomainResponse>() as u32 || response.reserved != 0
        || response.payload_capacity > MAX_DOMAIN_PAYLOAD_SIZE as u64
        || (response.payload_capacity != 0 && response.payload.is_null())
        || (response.error_capacity != 0 && response.error_buffer.is_null())
        || (response.handle_capacity != 0 && response.handles.is_null()) {
        return Err("invalid PermissionController Provider domain ABI".to_owned().into());
    }
    response.payload_size = 0; response.handle_count = 0; response.error_size = 0;
    let payload = if request.payload_size == 0 { &[][..] }
        else { slice::from_raw_parts(request.payload, request.payload_size as usize) };
    match request.operation {
        PROVIDER_ENDPOINT_ID if payload.is_empty() =>
            Ok(write_response(response, &(instance as usize as u64).to_le_bytes())),
        PROVIDER_IS_ALIVE if payload.is_empty() => Ok(write_response(response, &[1])),
        PROVIDER_ON_LOW_MEMORY if payload.is_empty() => Ok(write_response(response, &[])),
        PROVIDER_ON_TRIM_MEMORY if payload.len() == 4 => Ok(write_response(response, &[])),
        // No legacy attach/request fallback survives this typed receipt upgrade.
        _ => Err("unpaired PermissionController Provider lifecycle operation".to_owned().into()),
    }
}
// API: M:android.content.ContentProvider#onLowMemory(), M:android.content.ContentProvider#onTrimMemory(int), M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn dispatch(instance: *mut c_void, request: *const image::DomainRequest,
    response: *mut image::DomainResponse, status: *mut i32) -> *mut c_void {
    let Some(status) = status.as_mut() else {
        return ProviderCallbackError::from("null Provider status output".to_owned())
            .into_callback_failure().into_owned_handle();
    };
    *status = PROVIDER_ERROR;
    match catch_unwind(AssertUnwindSafe(|| dispatch_impl(instance, request, response))) {
        Ok(Ok(returned)) => { *status = returned; ptr::null_mut() },
        Ok(Err(error)) => error.into_callback_failure().into_owned_handle(),
        Err(_) => ProviderCallbackError::from("PermissionController Provider callback panicked".to_owned())
            .into_callback_failure().into_owned_handle(),
    }
}
#[derive(Debug)]
enum ProviderCallbackError { NativeBoundary(String), Original(CallbackFailure) }
impl From<String> for ProviderCallbackError {
    fn from(message: String) -> Self { Self::NativeBoundary(message) }
}
impl From<CallbackFailure> for ProviderCallbackError {
    fn from(original: CallbackFailure) -> Self { Self::Original(original) }
}
impl std::fmt::Display for ProviderCallbackError {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self { Self::Original(error) => std::fmt::Display::fmt(error, out),
            Self::NativeBoundary(message) => write!(out, "NativeBoundary: {message}") }
    }
}
impl std::error::Error for ProviderCallbackError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Original(error) => Some(error), Self::NativeBoundary(_) => None }
    }
}
impl ProviderCallbackError {
    fn into_callback_failure(self) -> CallbackFailure {
        match self { Self::Original(original) => original, error => CallbackFailure::new(error) }
    }
}
