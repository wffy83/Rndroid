// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Four PM-selected Launcher3QuickStep Providers. Each instance has the SAME
//! Framework ContentProvider base/Transport; attach/onCreate is not AppState
//! publication or a fake query result. Request bodies outside initial loading
//! remain explicit boundaries, not successful null/empty stand-ins.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_application_client::image_factory::{Component, empty_component};
use native_application_client::{ApplicationContext, InwardApplicationContext};
use native_content_provider_client::ContentProvider;
use native_content_provider_image_abi as image;
use native_context_sdk::Context;
use native_database_cursor_client::{dispatch_failure, Failure};
use native_handler_runtime::CallbackFailure;
use native_androidx_core_file_provider_client::{FileProvider, FileProviderContext, PathsDocument, SourceFailure};
use std::{cell::UnsafeCell, ffi::c_void, mem::size_of, panic::{catch_unwind, AssertUnwindSafe}, path::PathBuf, ptr};

#[derive(Clone, Copy, PartialEq)]
enum Class { Search, File, Launcher, Grid }
impl Class {
    fn name(self) -> &'static str { match self {
        Self::Search => "com.android.quickstep.LauncherSearchIndexablesProvider",
        Self::File => "androidx.core.content.FileProvider",
        Self::Launcher => "com.android.launcher3.LauncherProvider",
        Self::Grid => "com.android.launcher3.graphics.GridCustomizationsProvider",
    } }
    fn simple(self) -> &'static str { match self {
        Self::Search => "LauncherSearchIndexablesProvider", Self::File => "FileProvider",
        Self::Launcher => "LauncherProvider", Self::Grid => "GridCustomizationsProvider",
    } }
    fn selected(name: &str) -> Option<Self> {
        [Self::Search, Self::File, Self::Launcher, Self::Grid].into_iter().find(|class| class.name() == name)
    }
}
/// Holding table:
/// - superclass / member / original ContentProvider and Transport / provider destruction.
/// - transport_superclass / borrowed projection / attach to that same superclass / superclass lifetime.
/// - body.file / member / original FileProvider fields / provider destruction.
/// - body.application / backedge / attached original Application / provider destruction.
struct Provider {
    superclass: ContentProvider,
    transport_superclass: native_content_provider_abi::Reference,
    class: Class,
    // Only original exclusive attachInfo mutates these fields. A request never
    // aliases a mutable lifecycle loan or adds a foreign-call storage monitor.
    body: UnsafeCell<Fields>,
}
struct Fields { file: Option<FileProvider>, application: Option<InwardApplicationContext> }
impl Provider {
    fn new(class: Class) -> Result<Self, CallbackFailure> {
        let superclass = ContentProvider::new()?;
        let file = if class == Class::File { Some(FileProvider::new().map_err(file_failure)?) } else { None };
        let transport_superclass = superclass.as_reference();
        Ok(Self { superclass, transport_superclass, class,
            body: UnsafeCell::new(Fields { file, application: None }) })
    }
    unsafe fn model_db_controller(&self) -> Result<std::sync::Arc<crate::model::model_db_controller::ModelDbController>, CallbackFailure> {
        let context = unsafe { (*self.body.get()).application.as_ref().ok_or_else(|| boundary("LauncherProvider was not attached")) }?;
        Ok(crate::image::class_fields()?.launcher_app_state(context)?.model().model_db_controller().clone())
    }
}
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, message))
}
fn file_failure(error: native_androidx_core_file_provider_client::ClientError) -> CallbackFailure {
    match error {
        native_androidx_core_file_provider_client::ClientError::Attach(original) => original.failure().clone(),
        native_androidx_core_file_provider_client::ClientError::MissingLease => boundary("FileProvider owner omitted its result lease"),
    }
}
fn finish(body: impl FnOnce() -> Result<(), CallbackFailure>) -> Failure {
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(Ok(())) => Failure::success(), Ok(Err(original)) => dispatch_failure(original),
        Err(_) => dispatch_failure(boundary("Launcher Provider callback panicked")),
    }
}
unsafe fn provider<'a>(instance: *mut c_void) -> Result<&'a Provider, CallbackFailure> {
    unsafe { instance.cast::<Provider>().as_ref() }.ok_or_else(|| boundary("missing original Launcher Provider"))
}
static OPERATIONS: image::OperationsV3 = image::OperationsV3 {
    legacy: image::OperationsV1 { struct_size: size_of::<image::OperationsV3>() as u32,
        reserved: 0, domain: image::DOMAIN, dispatch: Some(dispatch) },
    attach, provider_name, query, get_type, insert, delete, superclass, call, provider_simple_name,
};
/// Constructs only the exact PM-selected Provider, not the other manifest entries.
/// # Safety
/// Request and failure/output slots are paired synchronous image-factory loans.
// API: M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
#[no_mangle]
pub unsafe extern "C" fn native_launcher3_instantiate_provider_v2(request: *const image::FactoryRequest,
    output: *mut Component) -> i32 {
    let Some(output) = (unsafe { output.as_mut() }) else { return 1; };
    *output = empty_component();
    let Some(request) = (unsafe { request.as_ref() }) else { return 1; };
    if request.struct_size != size_of::<image::FactoryRequest>() as u32 || request.reserved != 0
        || request.original_failure.is_null() || request.class_name.data.is_null()
        || request.class_name.len > 1024 * 1024
        || (request.split_name.len != 0 && request.split_name.data.is_null()) { return 1; }
    let class = match std::str::from_utf8(unsafe { std::slice::from_raw_parts(request.class_name.data, request.class_name.len) }) {
        Ok(class) => class, Err(_) => return 1,
    };
    let Some(class) = Class::selected(class) else { return 2; };
    let instance = match catch_unwind(AssertUnwindSafe(|| Provider::new(class))) {
        Ok(Ok(instance)) => instance,
        Ok(Err(original)) => { unsafe { request.original_failure.write(original.into_owned_handle()) }; return 3; },
        Err(_) => { unsafe { request.original_failure.write(boundary("Launcher Provider constructor panicked").into_owned_handle()) }; return 3; },
    };
    *output = Component { struct_size: size_of::<Component>() as u32,
        interface_abi_version: if class == Class::Search { image::SEARCH_INDEXABLES_VERSION } else { image::VERSION },
        interface_struct_size: size_of::<image::OperationsV3>() as u32, reserved: 0,
        instance: Box::into_raw(Box::new(instance)).cast(), operations: ptr::addr_of!(OPERATIONS).cast(),
        destroy_instance: Some(destroy), application_base: native_application_abi::ReferenceTransfer::empty() };
    0
}
// API: M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn destroy(instance: *mut c_void) {
    if !instance.is_null() { drop(unsafe { Box::from_raw(instance.cast::<Provider>()) }); }
}
// API: C:android.content.ContentProvider#<init>()
unsafe extern "C" fn superclass(instance: *mut c_void) -> native_content_provider_abi::Reference {
    unsafe { (*instance.cast::<Provider>()).superclass.as_reference() }
}
// API: M:android.content.ContentProvider#query(android.net.Uri,String[],String,String[],String)
unsafe extern "C" fn provider_name(instance: *mut c_void, output: *mut c_void, receive: image::TextReceiver) -> Failure {
    finish(|| { let name = unsafe { provider(instance) }?.class.name().to_utf16_vec();
        unsafe { receive(output, image::Text { data: name.as_ptr(), length: name.len() }) }; Ok(()) })
}
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo)
unsafe extern "C" fn provider_simple_name(instance: *mut c_void, output: *mut c_void, receive: image::TextReceiver) -> Failure {
    finish(|| { let name = unsafe { provider(instance) }?.class.simple().to_utf16_vec();
        unsafe { receive(output, image::Text { data: name.as_ptr(), length: name.len() }) }; Ok(()) })
}
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo)
unsafe extern "C" fn attach(instance: *mut c_void, attachment: *const image::Attachment) -> Failure {
    finish(|| {
        let attachment = unsafe { attachment.as_ref() }.ok_or_else(|| boundary("missing original Provider attachment"))?;
        attachment.validate()?;
        let context = unsafe { attachment.context.as_ref() }.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let provider = unsafe { provider(instance) }?;
        let on_create = unsafe { image::attach_superclass(attachment, provider.transport_superclass,
            &provider.class.simple().to_utf16_vec()) }?;
        if on_create {
            // All four original bodies return true. Only LauncherProvider has
            // Android initialization work, at this exact once-only super site.
            if provider.class == Class::Launcher {
                let application = ApplicationContext::from_context(context)
                    .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let application = application.into_inward(&unsafe { attachment.source_binding() }?)?;
                unsafe { (*provider.body.get()).application = Some(application.clone()) };
                // This actual Application is already published before Providers. Capture
                // its validated inward issuer before initialization reads class fields;
                // Application.onCreate later verifies this same issuer again.
                crate::image::class_fields()?.capture_application_binding(application.source_binding())?;
                crate::main_process_initializer::initialize(&application)?;
            } else if let Some(file) = unsafe { (*provider.body.get()).file.as_ref() } {
                let _created = file.on_create_during_super_attach();
            }
        }
        // FileProvider's override tail runs even when super's once-only block
        // was not selected. Security/cache/parser mutations stay in that owner.
        if let Some(file) = unsafe { (*provider.body.get()).file.as_mut() } {
            let authority = unsafe { image::string(attachment.authority) }.map_err(|_| boundary("FileProvider authority is not paired"))?;
            file.after_super_attach(attachment.exported, attachment.grant_uri_permissions,
                &authority, &mut FileContext(Context::from_borrowed(context))).map_err(file_failure)?;
        }
        Ok(())
    })
}
struct FileContext(Context);
fn source(operation: u32, error: native_context_sdk::Error) -> SourceFailure {
    SourceFailure::Original { operation, failure: error.into_callback_failure() }
}
impl FileProviderContext for FileContext {
    fn resolve_paths_xml(&mut self, authority: &str, key: &str) -> Result<PathsDocument, SourceFailure> {
        let manager = self.0.package_manager().map_err(|error| source(2, error))?
            .ok_or_else(|| SourceFailure::Original { operation: 2, failure: native_throwable_sdk::null_pointer_failure() })?;
        let Some(info) = manager.resolve_content_provider(Some(authority), 128).map_err(|error| source(3, error))?
            else { return Ok(PathsDocument::MissingProvider); };
        let manager = self.0.package_manager().map_err(|error| source(4, error))?
            .ok_or_else(|| SourceFailure::Original { operation: 4, failure: native_throwable_sdk::null_pointer_failure() })?;
        Ok(match info.load_xml_metadata(&manager, key).map_err(|error| source(5, error))? {
            Some(parser) => PathsDocument::Parser(parser), None => PathsDocument::MissingXml,
        })
    }
    fn get_cache_dir(&mut self) -> Result<PathBuf, SourceFailure> {
        let file = self.0.cache_dir().map_err(|error| source(2, error))?;
        path(&file)
    }
    fn get_files_dir(&mut self) -> Result<Option<PathBuf>, SourceFailure> {
        self.0.files_directory().map_err(|error| source(2, error))?.as_ref().map(path).transpose()
    }
}
fn path(file: &native_file_path_client::FilePath) -> Result<PathBuf, SourceFailure> {
    String::from_utf16(file.as_utf16()).map(PathBuf::from).map_err(|_|
        SourceFailure::Bridge("FileProvider directory is not representable by its existing path owner"))
}
unsafe fn pending(instance: *mut c_void) -> Result<(), CallbackFailure> {
    unsafe { provider(instance) }?;
    Err(boundary("Launcher Provider request is outside the paired initial loading methods"))
}
// API: M:android.content.ContentProvider#query(android.net.Uri,String[],String,String[],String)
unsafe extern "C" fn query(instance: *mut c_void, _: *const image::Attribution, _: *const image::CursorQuery,
    _: *mut c_void, _: image::CursorReceiver) -> Failure { finish(|| unsafe { pending(instance) }) }
// API: M:android.content.ContentProvider#getType(android.net.Uri)
unsafe extern "C" fn get_type(instance: *mut c_void, _: *const image::Attribution, _: *const image::UriReference,
    _: *mut c_void, _: image::TextReceiver) -> Failure { finish(|| unsafe { pending(instance) }) }
// API: M:android.content.ContentProvider#insert(android.net.Uri,android.content.ContentValues)
unsafe extern "C" fn insert(instance: *mut c_void, _: *const image::Attribution, _: *const image::UriReference,
    _: *const native_content_values_abi::Reference, _: *mut c_void, _: image::UriReceiver) -> Failure { finish(|| unsafe { pending(instance) }) }
// API: M:android.content.ContentProvider#delete(android.net.Uri,String,String[])
unsafe extern "C" fn delete(instance: *mut c_void, _: *const image::Attribution, request: *const image::Delete,
    count: *mut i32) -> Failure { finish(|| {
    let provider=unsafe { provider(instance) }?;
    if provider.class!=Class::Launcher{return unsafe { pending(instance) };}
    let request=unsafe { request.as_ref() }.ok_or_else(||boundary("missing Provider delete arguments"))?;
    let uri=native_uri_client::Uri::from_reference(unsafe { request.uri.as_ref() }
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?);
    let where_value=if request.selection.is_null{None}else if request.selection.len==0{Some(&[][..])}
        else{Some(unsafe { std::slice::from_raw_parts(request.selection.data,request.selection.len) })};
    // Original SqlArguments evaluates getPathSegments at each original branch,
    // without replacing the Uri object with an APP path parser.
    let (table,selection,arguments)=if uri.path_segments()?.len()==1{
        let table=uri.path_segments()?[0].clone();
        let arguments=if request.has_selection_args{
            let input=if request.selection_args_len==0{&[][..]}
                else{unsafe { std::slice::from_raw_parts(request.selection_args,request.selection_args_len) }};
            input.iter().map(|value|if value.is_null{None}else if value.len==0{Some(&[][..])}
                else{Some(unsafe { std::slice::from_raw_parts(value.data,value.len) })}).collect::<Vec<_>>()
        }else{Vec::new()};
        (table,where_value.map(<[u16]>::to_vec),arguments)
    }else if uri.path_segments()?.len()!=2{
        let mut message="Invalid URI: ".to_utf16_vec();message.extend(uri.spelling()?);
        return Err(native_throwable_sdk::illegal_argument_message(Some(&message)));
    }else if where_value.map_or(false,|value|!value.is_empty()){
        let mut message="WHERE clause not supported: ".to_utf16_vec();message.extend(uri.spelling()?);
        return Err(native_throwable_sdk::unsupported_operation_message(Some(&message)));
    }else{
        let table=uri.path_segments()?[0].clone();
        let last=uri.last_path_segment()?;
        let id=match last{None=>-1,Some(last)=>native_long_sdk::parse_long(Some(&last))?};
        (table,Some(format!("_id={id}").to_utf16_vec()),Vec::new())
    };
    let result=unsafe { provider.model_db_controller() }?.delete(&table,selection.as_deref(),&arguments)?;
    if result>0&&binder::ThreadState::get_calling_pid()!=unsafe { libc::getpid() }{
        if let Some(app)=crate::image::class_fields()?.launcher_app_state_no_create(){app.model().force_reload()?;}
    }
    *unsafe { count.as_mut() }.ok_or_else(||boundary("missing Provider delete result"))?=result;
    Ok(())
}) }
// API: M:android.content.ContentProvider#call(String,String,String,android.os.Bundle)
unsafe extern "C" fn call(instance: *mut c_void, _: *const image::Attribution, request: *const image::Call,
    output: *mut c_void, receive: image::CallReceiver) -> Failure {
    finish(|| {
        let provider = unsafe { provider(instance) }?;
        if provider.class != Class::Launcher { return unsafe { pending(instance) }; }
        if binder::ThreadState::get_calling_uid() != unsafe { libc::getuid() } { unsafe { receive(output, ptr::null()) }; return Ok(()); }
        let request = unsafe { request.as_ref() }.ok_or_else(|| boundary("missing Provider call"))?;
        let method = unsafe { image::string(request.method) }.map_err(|_| boundary("Provider method is not paired"))?;
        match method.as_str() {
            "delete_empty_folders" => {
                let mut values=native_content_types::ContentArguments::default();
                let folders=unsafe { provider.model_db_controller() }?.delete_empty_folders()?.to_array()?;
                values.0.insert("value".into(),native_content_types::ContentValue::IntArray(folders));
                let view=image::BundleView::new(Some(&values));
                let (entries,count,present)=view.entries();
                // The synchronous result receiver retains/copies its real int[]
                // before these temporary Bundle/value loans end.
                unsafe { receive(output,&image::CallResult{values:entries,values_len:count,has_values:present,generation:0}) };
                return Ok(());
            },
            "load_default_favorites" => unsafe { provider.model_db_controller() }?.load_default_favorites_if_necessary()?,
            "create_empty_db" => unsafe { provider.model_db_controller() }?.create_empty_db()?,
            "remove_ghost_widgets" => unsafe { provider.model_db_controller() }?.remove_ghost_widgets()?,
            "new_db_transaction" => {
                // The real transaction is the original local Binder subclass,
                // not a database pointer, Parcelable substitute or direct call
                // which bypasses ContentProvider's same-UID/transport boundary.
                let transaction=unsafe { provider.model_db_controller() }?.new_transaction()?;
                let mut values=native_content_types::ContentArguments::default();
                values.0.insert("value".into(),native_content_types::ContentValue::Binder(transaction.binder_value()));
                let view=image::BundleView::new(Some(&values));
                let (entries,count,present)=view.entries();
                unsafe { receive(output,&image::CallResult{values:entries,values_len:count,has_values:present,generation:0}) };
                return Ok(());
            },
            // Unentered known mutations do not become the original unknown-
            // method null result merely because this first load does not use them.
            "clear_empty_db_flag" | "generate_new_item_id" |
            "generate_new_screen_id" | "restore_hotseat_table" => return unsafe { pending(instance) },
            _ => {},
        }
        unsafe { receive(output, ptr::null()) };
        Ok(())
    })
}
// API: M:android.content.ContentProvider#onLowMemory(), M:android.content.ContentProvider#onTrimMemory(int)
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
            || (response.payload_capacity != 0 && response.payload.is_null()) { return Err(boundary("unpaired Provider lifecycle ABI")); }
        response.payload_size = 0; response.error_size = 0; response.handle_count = 0;
        let payload: &[u8] = match request.operation {
            3 if request.payload_size == 0 => &[], 4 if request.payload_size == 4 => &[],
            5 if request.payload_size == 0 => {
                if response.payload_capacity < 8 { return Err(boundary("Provider endpoint output is short")); }
                let endpoint = (instance as usize as u64).to_le_bytes();
                unsafe { ptr::copy_nonoverlapping(endpoint.as_ptr(), response.payload, 8) }; response.payload_size = 8;
                return Ok(());
            },
            6 if request.payload_size == 0 => &[1],
            _ => return Err(boundary("Provider lifecycle operation is not paired")),
        };
        if response.payload_capacity < payload.len() as u64 { return Err(boundary("Provider lifecycle output is short")); }
        if !payload.is_empty() { unsafe { ptr::copy_nonoverlapping(payload.as_ptr(), response.payload, payload.len()) }; }
        response.payload_size = payload.len() as u64;
        Ok(())
    })).unwrap_or_else(|_| Err(boundary("Provider lifecycle panicked")));
    match result { Ok(()) => { *status = 0; ptr::null_mut() }, Err(original) => original.into_owned_handle() }
}
