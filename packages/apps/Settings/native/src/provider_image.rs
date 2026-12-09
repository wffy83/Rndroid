// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Actual Settings bind-time ContentProviders selected by PackageManager. Each allocation
//! owns its original Framework superclass; API34 Slice additionally has its real inner base.
//! No APP-side Provider publication, authority selection, or fake request result is created.
use crate::{boundary, Component, provider_classes::SettingsProviderClass as Class,
    provider_startup::{NoWorkProvider, SettingsSearchIndexablesStartup}};
use native_content_provider_image_abi as image;
use native_content_provider_client::ContentProvider;
use native_context_sdk::Context;
use native_database_cursor_client::{dispatch_failure, Failure};
use native_handler_runtime::CallbackFailure;
use native_androidx_core_file_provider_client::{FileProvider, FileProviderContext, PathsDocument, SourceFailure};
use std::{cell::UnsafeCell, ffi::c_void, mem::size_of, panic::{catch_unwind, AssertUnwindSafe}, path::PathBuf,
    ptr, sync::Arc};
use once_cell::sync::OnceCell;
#[path = "provider_databases.rs"]
mod databases;

const WRAPPER: &str = "androidx.slice.compat.SliceProviderWrapperContainer$SliceProviderWrapper";
static OPERATIONS: image::OperationsV3 = image::OperationsV3 {
    legacy: image::OperationsV1 { struct_size: size_of::<image::OperationsV3>() as u32,
        reserved: 0, domain: image::DOMAIN, dispatch: Some(dispatch) },
    attach, provider_name, query, get_type, insert, delete, superclass, call, provider_simple_name,
};
// Only Framework's exclusive NativeContentProvider::attach_info(&mut self), on the original
// ActivityThread lifecycle thread, mutates this subclass state. Unentered request adapters do
// not access it. Do not invent a provider monitor held across PM/Resources/service callbacks.
struct Provider {
    superclass: Option<ContentProvider>,
    // Immutable borrowed receipt. Reentrant superclass reads never alias the mutated body.
    // Its owning base/derived SDK lease remains live in superclass or Body::Slice.
    transport_superclass: native_content_provider_abi::Reference,
    class: Class,
    body: UnsafeCell<Body>,
}
enum Body {
    NoWork(NoWorkProvider),
    Card(NoWorkProvider, Arc<CardStatics>),
    Search(SettingsSearchIndexablesStartup),
    File(FileProvider),
    Battery(BatteryStartup),
    Slice(native_androidx_slice_core::SliceProviderWrapper<SettingsSliceStartup>),
}
struct BatteryStartup {
    _matcher: Arc<Matcher>,
    clock: Option<native_clock_client::Clock>,
    battery_state: Option<databases::DaoLease>,
    app_usage_event: Option<databases::DaoLease>,
    battery_event: Option<databases::DaoLease>,
}
// Only SettingsSliceProvider's real business fields. AndroidX inner/wrapper fields live in
// their bundled owner; android.app.slice.SliceProvider and its base live in shared Frame.
struct SettingsSliceStartup {
    accessor: Option<databases::SlicesDatabaseAccessor>,
    weak_data_cache: Option<Vec<()>>,
    _pinned_workers: Vec<()>,
    _night_mode: Option<bool>,
    _first_slice_pinned: bool,
    _first_slice_bound: bool,
}
impl native_androidx_slice_core::Subclass for SettingsSliceStartup {
    fn on_create_slice_provider(&mut self, context: &Context,
        code_source: &native_application_abi::Reference) -> Result<bool, CallbackFailure> {
        native_log_output::debug_record(native_log_output::MAIN, "SettingsSliceProvider", "onCreateSliceProvider");
        self.accessor = Some(databases::SlicesDatabaseAccessor::new(context, code_source)?);
        self.weak_data_cache = Some(Vec::new());
        Ok(true)
    }
}
// UriMatcher is mutated only while constructing this class-static value and never afterwards.
// Its producer owns the immutable matching tree; this capsule adds no APP URI parser/state.
struct Matcher(native_uri_client::UriMatcher);
unsafe impl Send for Matcher {}
unsafe impl Sync for Matcher {}
struct CardStatics { _refresh: native_uri_client::Uri, _delete: native_uri_client::Uri, _matcher: Matcher }
static BATTERY_MATCHER: OnceCell<Result<Arc<Matcher>, CallbackFailure>> = OnceCell::new();
static CARD: OnceCell<Result<Arc<CardStatics>, CallbackFailure>> = OnceCell::new();
static DATABASE_UTILS: OnceCell<[native_uri_client::Uri; 3]> = OnceCell::new();
fn units(text: &str) -> Vec<u16> { text.encode_utf16().collect() }
fn content_uri(authority: &str, path: &str) -> native_uri_client::Uri {
    let mut builder = native_uri_client::UriBuilder::new();
    builder.scheme(Some(&units("content"))).authority(Some(&units(authority)))
        .append_path(Some(&units(path))).build()
}
fn battery_matcher() -> Result<Arc<Matcher>, CallbackFailure> {
    BATTERY_MATCHER.get_or_init(|| {
        let mut matcher = native_uri_client::UriMatcher::new(-1);
        for (path, code) in [("BatteryState", 1), ("appUsageLatestTimestamp", 2),
            ("AppUsageEvent", 3), ("BatteryEvent", 4)] {
            matcher.add_uri(Some(&units("com.android.settings.battery.usage.provider")), Some(&units(path)), code)?;
        }
        Ok(Arc::new(Matcher(matcher)))
    }).clone()
}
fn card_statics() -> Result<Arc<CardStatics>, CallbackFailure> {
    CARD.get_or_init(|| {
        let refresh = content_uri("com.android.settings.homepage.CardContentProvider", "cards");
        let delete = content_uri("com.android.settings.homepage.CardContentProvider", "dismissed_timestamp");
        let mut matcher = native_uri_client::UriMatcher::new(-1);
        matcher.add_uri(Some(&units("com.android.settings.homepage.CardContentProvider")), Some(&units("cards")), 100)?;
        Ok(Arc::new(CardStatics { _refresh: refresh, _delete: delete, _matcher: Matcher(matcher) }))
    }).clone()
}
fn file_failure(error: native_androidx_core_file_provider_client::ClientError) -> CallbackFailure {
    match error {
        native_androidx_core_file_provider_client::ClientError::Attach(original) => original.failure().clone(),
        native_androidx_core_file_provider_client::ClientError::MissingLease => boundary("FileProvider owner omitted its constructor/result lease"),
    }
}
impl Provider {
    fn new(class: Class) -> Result<Self, CallbackFailure> {
        // Java class initialization precedes allocation/constructor. These are actual Uri
        // objects in Framework, not APP byte-string or matching substitutes.
        let matcher = if class == Class::BatteryUsage { Some(battery_matcher()?) } else { None };
        let card = if class == Class::CardContent { Some(card_statics()?) } else { None };
        if class == Class::Slice {
            // Original inner Settings constructor finishes/logs before CoreComponentFactory
            // calls getWrapper. The platform derived superclass is a distinct Frame owner.
            let inner = native_androidx_slice_core::SliceProvider::new(
                vec![Some(units("android.permission.READ_SEARCH_INDEXABLES"))],
                || SettingsSliceStartup { accessor: None, weak_data_cache: None,
                    _pinned_workers: Vec::new(), _night_mode: None,
                    _first_slice_pinned: false, _first_slice_bound: false })?;
            native_log_output::debug_record(native_log_output::MAIN, "SettingsSliceProvider", "init");
            let wrapper = inner.wrapper()?;
            let transport_superclass = wrapper.superclass_reference();
            return Ok(Self { superclass: None, transport_superclass, class,
                body: UnsafeCell::new(Body::Slice(wrapper)) });
        }
        let base = ContentProvider::new()?;
        let body = match class {
            Class::BatteryUsage => Body::Battery(BatteryStartup { _matcher: matcher.unwrap(),
                clock: None, battery_state: None, app_usage_event: None, battery_event: None }),
            Class::File => Body::File(FileProvider::new().map_err(file_failure)?),
            Class::SearchIndexables => Body::Search(SettingsSearchIndexablesStartup::new()),
            Class::Slice => unreachable!("actual Slice constructor handled above"),
            Class::CardContent => Body::Card(NoWorkProvider::from_class(class).unwrap(), card.unwrap()),
            _ => Body::NoWork(NoWorkProvider::from_class(class).expect("original no-work constructor class")),
        };
        let transport_superclass = base.as_reference();
        Ok(Self { superclass: Some(base), transport_superclass, class, body: UnsafeCell::new(body) })
    }
    fn allocation_name(&self) -> &'static str { if self.class == Class::Slice { WRAPPER } else { self.class.name() } }
    fn simple_name(&self) -> &'static str {
        match self.class {
            Class::BatteryUsage => "BatteryUsageContentProvider", Class::BugReport => "BugReportContentProvider",
            Class::File => "FileProvider", Class::ModuleLicense => "ModuleLicenseProvider",
            Class::EmergencyAction => "EmergencyActionContentProvider", Class::SearchIndexables => "SettingsSearchIndexablesProvider",
            Class::SuggestionState => "SuggestionStateProvider", Class::Summary => "SummaryProvider",
            Class::Slice => "SliceProviderWrapper", Class::CardContent => "CardContentProvider",
            Class::ContextualCard => "SettingsContextualCardProvider",
        }
    }
}

/// Only the PM-selected class is constructed here; the declared eleven are not eagerly installed.
/// # Safety
/// Request views/failure slot/output remain borrowed through this synchronous image factory.
// API: M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
#[no_mangle]
pub unsafe extern "C" fn native_settings_instantiate_provider_v2(request: *const image::FactoryRequest,
    output: *mut Component) -> i32 {
    let Some(output) = (unsafe { output.as_mut() }) else { return 1; };
    *output = crate::empty_component();
    let Some(request) = (unsafe { request.as_ref() }) else { return 1; };
    if request.struct_size != size_of::<image::FactoryRequest>() as u32 || request.reserved != 0
        || request.original_failure.is_null() || request.class_name.data.is_null()
        || request.class_name.len > 1024 * 1024
        || (request.split_name.len != 0 && request.split_name.data.is_null()) { return 1; }
    let class = match std::str::from_utf8(unsafe { std::slice::from_raw_parts(request.class_name.data, request.class_name.len) }) {
        Ok(class) => class, Err(_) => return 1,
    };
    let Some(class) = Class::from_expanded_name(class) else { return 2; };
    let constructed = catch_unwind(AssertUnwindSafe(|| Provider::new(class)));
    let provider = match constructed {
        Ok(Ok(provider)) => provider,
        Ok(Err(original)) => { unsafe { *request.original_failure = original.into_owned_handle() }; return 3; }
        Err(_) => { unsafe { *request.original_failure = boundary("Provider constructor panic").into_owned_handle() }; return 3; }
    };
    *output = Component { struct_size: size_of::<Component>() as u32,
        interface_abi_version: class.image_interface_abi(), interface_struct_size: size_of::<image::OperationsV3>() as u32,
        reserved: 0, instance: Box::into_raw(Box::new(provider)).cast(), operations: ptr::addr_of!(OPERATIONS).cast(),
        destroy_instance: Some(destroy), application_base: native_application_abi::ReferenceTransfer::empty() };
    0
}
// API: M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn destroy(instance: *mut c_void) {
    if !instance.is_null() { drop(unsafe { Box::from_raw(instance.cast::<Provider>()) }); }
}
unsafe fn provider<'a>(instance: *mut c_void) -> Result<&'a Provider, CallbackFailure> {
    unsafe { instance.cast::<Provider>().as_ref() }.ok_or_else(|| boundary("missing Settings Provider allocation"))
}
fn finish(body: impl FnOnce() -> Result<(), CallbackFailure>) -> Failure {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(Ok(())) => Failure::success(), Ok(Err(original)) => dispatch_failure(original),
        Err(_) => dispatch_failure(boundary("Provider callback panic")),
    }
}
// API: C:android.content.ContentProvider#<init>()
unsafe extern "C" fn superclass(instance: *mut c_void) -> native_content_provider_abi::Reference {
    unsafe { (*instance.cast::<Provider>()).transport_superclass }
}
// API: M:android.content.ContentProvider#query(android.net.Uri,String[],String,String[],String)
unsafe extern "C" fn provider_name(instance: *mut c_void, output: *mut c_void, receive: image::TextReceiver) -> Failure {
    finish(|| { let name = units(unsafe { provider(instance) }?.allocation_name());
        unsafe { receive(output, image::Text { data: name.as_ptr(), length: name.len() }) }; Ok(()) })
}
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo)
unsafe extern "C" fn provider_simple_name(instance: *mut c_void, output: *mut c_void, receive: image::TextReceiver) -> Failure {
    finish(|| { let name = units(unsafe { provider(instance) }?.simple_name());
        unsafe { receive(output, image::Text { data: name.as_ptr(), length: name.len() }) }; Ok(()) })
}
struct FileContext(Context);
fn source(operation: u32, error: native_context_sdk::Error) -> SourceFailure {
    SourceFailure::Original { operation, failure: error.into_callback_failure() }
}
impl FileProviderContext for FileContext {
    fn get_files_dir(&mut self) -> Result<Option<PathBuf>, SourceFailure> {
        self.0.files_directory().map_err(|error| source(2, error))?.map(|file|
            String::from_utf16(file.as_utf16()).map(PathBuf::from).map_err(|_|
                SourceFailure::Bridge("FileProvider files pathname cannot be represented by its existing Native owner"))).transpose()
    }
    fn resolve_paths_xml(&mut self, authority: &str, key: &str) -> Result<PathsDocument, SourceFailure> {
        let manager = self.0.package_manager().map_err(|error| source(2, error))?
            .ok_or_else(|| SourceFailure::Original { operation: 2, failure: native_throwable_sdk::null_pointer_failure() })?;
        let Some(info) = manager.resolve_content_provider(Some(authority), 128).map_err(|error| source(3, error))?
            else { return Ok(PathsDocument::MissingProvider); };
        // Original argument evaluation repeats getPackageManager even for absent metadata.
        let manager = self.0.package_manager().map_err(|error| source(4, error))?
            .ok_or_else(|| SourceFailure::Original { operation: 4, failure: native_throwable_sdk::null_pointer_failure() })?;
        Ok(match info.load_xml_metadata(&manager, key).map_err(|error| source(5, error))? {
            Some(parser) => PathsDocument::Parser(parser), None => PathsDocument::MissingXml,
        })
    }
    fn get_cache_dir(&mut self) -> Result<PathBuf, SourceFailure> {
        let file = self.0.cache_dir().map_err(|error| source(2, error))?;
        String::from_utf16(file.as_utf16()).map(PathBuf::from)
            .map_err(|_| SourceFailure::Bridge("FileProvider cache pathname cannot be represented by its existing Native owner"))
    }
}
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo), M:android.content.ContentProvider#onCreate()
unsafe extern "C" fn attach(instance: *mut c_void, attachment: *const image::Attachment) -> Failure {
    finish(|| {
        let attachment = unsafe { attachment.as_ref() }.ok_or_else(|| boundary("missing public Provider attachment"))?;
        attachment.validate()?;
        let context = Context::from_borrowed(unsafe { attachment.context.as_ref() }.ok_or_else(|| boundary("missing actual Provider Context"))?);
        unsafe { attachment.code_source.as_ref() }.ok_or_else(|| boundary("missing Provider code source"))?;
        let provider = unsafe { provider(instance) }?;
        let body = unsafe { &mut *provider.body.get() };
        if let Body::Slice(slice) = &mut *body {
            unsafe { slice.attach_info(attachment, &units("SettingsSliceProvider")) }?;
            return Ok(());
        }
        let on_create = unsafe { image::attach_superclass(attachment, provider.transport_superclass, &units(provider.simple_name())) }?;
        if on_create {
            match &mut *body {
                Body::NoWork(body) | Body::Card(body, _) => { let _created = body.on_create_during_super_attach(); },
                Body::Search(body) => { let _created = body.on_create_during_super_attach(); },
                Body::File(body) => { let _created = body.on_create_during_super_attach(); },
                Body::Battery(body) => {
                    // DatabaseUtils class initialization occurs at this actual static method.
                    DATABASE_UTILS.get_or_init(|| ["AppUsageEvent", "BatteryEvent", "BatteryState"]
                        .map(|path| content_uri("com.android.settings.battery.usage.provider", path)));
                    let manager = context.user_manager().map_err(native_context_sdk::Error::into_callback_failure)?
                        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    if manager.is_managed_profile().map_err(native_context_sdk::Error::into_callback_failure)? {
                        native_log_output::warning_record(native_log_output::MAIN, "BatteryUsageContentProvider", "do not create provider for work profile");
                    } else {
                        body.clock = Some(native_clock_client::Clock::system_utc());
                        body.battery_state = Some(databases::BatteryStateDatabase::get_instance(&context)?.dao(databases::DaoKind::BatteryState));
                        body.app_usage_event = Some(databases::BatteryStateDatabase::get_instance(&context)?.dao(databases::DaoKind::AppUsageEvent));
                        body.battery_event = Some(databases::BatteryStateDatabase::get_instance(&context)?.dao(databases::DaoKind::BatteryEvent));
                        let calling = provider.superclass.as_ref().expect("Battery original superclass").calling_package()?;
                        let calling = calling.as_deref().map(String::from_utf16_lossy).unwrap_or_else(|| "null".to_owned());
                        native_log_output::warning_record(native_log_output::MAIN, "BatteryUsageContentProvider", &format!("create content provider from {calling}"));
                    }
                },
                Body::Slice(_) => unreachable!("actual wrapper branch handled above"),
            }
        }
        // FileProvider's override tail is NOT guarded by ContentProvider's once-only block.
        // Security checks run after super; authority/path mutation follows them in the original owner.
        if let Body::File(body) = &mut *body {
            let authority = unsafe { image::string(attachment.authority) }.map_err(|_| boundary("invalid original FileProvider authority"))?;
            body.after_super_attach(attachment.exported, attachment.grant_uri_permissions,
                &authority, &mut FileContext(context)).map_err(file_failure)?;
        }
        Ok(())
    })
}
fn pending(instance: *mut c_void) -> Result<(), CallbackFailure> {
    unsafe { provider(instance)?; }
    Err(boundary("Settings Provider request owner is not migrated by this bind-time component group"))
}
// Unentered requests remain explicit Native gaps, not successful null/zero/empty results.
// API: M:android.content.ContentProvider#query(android.net.Uri,String[],String,String[],String)
unsafe extern "C" fn query(instance: *mut c_void, _: *const image::Attribution, _: *const image::CursorQuery,
    _: *mut c_void, _: image::CursorReceiver) -> Failure { finish(|| pending(instance)) }
// API: M:android.content.ContentProvider#getType(android.net.Uri)
unsafe extern "C" fn get_type(instance: *mut c_void, _: *const image::Attribution, _: *const image::UriReference,
    _: *mut c_void, _: image::TextReceiver) -> Failure { finish(|| pending(instance)) }
// API: M:android.content.ContentProvider#insert(android.net.Uri,android.content.ContentValues)
unsafe extern "C" fn insert(instance: *mut c_void, _: *const image::Attribution, _: *const image::UriReference,
    _: *const native_content_values_abi::Reference, _: *mut c_void, _: image::UriReceiver) -> Failure { finish(|| pending(instance)) }
// API: M:android.content.ContentProvider#delete(android.net.Uri,String,String[])
unsafe extern "C" fn delete(instance: *mut c_void, _: *const image::Attribution, _: *const image::Delete,
    _: *mut i32) -> Failure { finish(|| pending(instance)) }
// API: M:android.content.ContentProvider#call(String,String,String,android.os.Bundle)
unsafe extern "C" fn call(instance: *mut c_void, _: *const image::Attribution, _: *const image::Call,
    _: *mut c_void, _: image::CallReceiver) -> Failure { finish(|| pending(instance)) }

// API: M:android.content.ContentProvider#onLowMemory(), M:android.content.ContentProvider#onTrimMemory(int), M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn dispatch(instance: *mut c_void, request: *const image::DomainRequest,
    response: *mut image::DomainResponse, status: *mut i32) -> *mut c_void {
    let Some(status) = (unsafe { status.as_mut() }) else { return boundary("missing Provider lifecycle status").into_owned_handle(); };
    *status = 1;
    let result = catch_unwind(AssertUnwindSafe(|| {
        unsafe { provider(instance) }?;
        let request = unsafe { request.as_ref() }.ok_or_else(|| boundary("missing Provider lifecycle request"))?;
        let response = unsafe { response.as_mut() }.ok_or_else(|| boundary("missing Provider lifecycle response"))?;
        if request.struct_size != size_of::<image::DomainRequest>() as u32 || request.reserved != 0
            || request.handle_count != 0 || request.payload_size > 1024 * 1024
            || (request.payload_size != 0 && request.payload.is_null())
            || response.struct_size != size_of::<image::DomainResponse>() as u32 || response.reserved != 0
            || (response.payload_capacity != 0 && response.payload.is_null()) {
            return Err(boundary("invalid Provider lifecycle ABI"));
        }
        response.payload_size = 0; response.error_size = 0; response.handle_count = 0;
        let payload: &[u8] = match request.operation {
            3 if request.payload_size == 0 => &[],
            4 if request.payload_size == 4 => &[],
            5 if request.payload_size == 0 => {
                let endpoint = (instance as usize as u64).to_le_bytes();
                if response.payload_capacity < 8 { return Err(boundary("Provider endpoint buffer is short")); }
                unsafe { ptr::copy_nonoverlapping(endpoint.as_ptr(), response.payload, 8) };
                response.payload_size = 8;
                return Ok(());
            },
            6 if request.payload_size == 0 => &[1],
            _ => return Err(boundary("unpaired Provider lifecycle operation")),
        };
        if response.payload_capacity < payload.len() as u64 { return Err(boundary("Provider lifecycle buffer is short")); }
        if !payload.is_empty() { unsafe { ptr::copy_nonoverlapping(payload.as_ptr(), response.payload, payload.len()) }; }
        response.payload_size = payload.len() as u64;
        Ok(())
    })).unwrap_or_else(|_| Err(boundary("Provider lifecycle panic")));
    match result { Ok(()) => { *status = 0; ptr::null_mut() }, Err(original) => original.into_owned_handle() }
}
