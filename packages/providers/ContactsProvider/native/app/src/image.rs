// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ContactsProvider's one original APP image and six actual Provider factories.
//! Superclasses/transport, Contexts, attribution and outer code roots remain in
//! Framework. No authority selects or suppresses a member of the install batch.
use super::{
    call_composer_location::CallComposerLocationProvider, call_log_provider::CallLogProvider,
    contacts_provider::ContactsProvider2, dump_file::DumpFileProvider,
    voicemail_provider::VoicemailContentProvider, Component,
};
use native_content_provider_image_abi as image;
use native_database_cursor_client::{dispatch_failure, Failure};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, mem::size_of, ptr, sync::Arc};

enum Provider {
    Contacts(Arc<ContactsProvider2>),
    CallLog(Arc<CallLogProvider>),
    Voicemail(Arc<VoicemailContentProvider>),
    Location(CallComposerLocationProvider),
    Dump(DumpFileProvider),
}
impl Provider {
    fn new(class: &[u8]) -> Result<Option<Self>, CallbackFailure> {
        use super::{
            call_composer_location, call_log_provider, contacts_provider, dump_file,
            voicemail_provider,
        };
        Ok(Some(match class {
            value if value == contacts_provider::CLASS.as_bytes() => {
                Self::Contacts(ContactsProvider2::new()?)
            }
            value if value == call_log_provider::CLASS.as_bytes() => {
                Self::CallLog(CallLogProvider::new(false)?)
            }
            value if value == call_log_provider::SHADOW_CLASS.as_bytes() => {
                Self::CallLog(CallLogProvider::new(true)?)
            }
            value if value == voicemail_provider::CLASS.as_bytes() => {
                Self::Voicemail(VoicemailContentProvider::new()?)
            }
            value if value == call_composer_location::CLASS.as_bytes() => {
                Self::Location(CallComposerLocationProvider::new()?)
            }
            value if value == dump_file::CLASS.as_bytes() => Self::Dump(DumpFileProvider::new()?),
            _ => return Ok(None),
        }))
    }
    fn superclass(&self) -> native_content_provider_abi::Reference {
        match self {
            Self::Contacts(value) => value.superclass(),
            Self::CallLog(value) => value.superclass(),
            Self::Voicemail(value) => value.superclass(),
            Self::Location(value) => value.superclass(),
            Self::Dump(value) => value.superclass(),
        }
    }
    fn class_name(&self) -> &'static str {
        match self {
            Self::Contacts(_) => super::contacts_provider::CLASS,
            Self::CallLog(value) => value.class_name(),
            Self::Voicemail(_) => super::voicemail_provider::CLASS,
            Self::Location(_) => super::call_composer_location::CLASS,
            Self::Dump(_) => super::dump_file::CLASS,
        }
    }
    fn simple_name(&self) -> &'static str {
        match self {
            Self::Contacts(_) => super::contacts_provider::SIMPLE_NAME,
            Self::CallLog(value) => value.simple_name(),
            Self::Voicemail(_) => super::voicemail_provider::SIMPLE_NAME,
            Self::Location(_) => super::call_composer_location::SIMPLE_NAME,
            Self::Dump(_) => super::dump_file::SIMPLE_NAME,
        }
    }
    fn on_create(&self, attachment: &image::Attachment) -> Result<bool, CallbackFailure> {
        match self {
            Self::Contacts(value) => value.on_create(unsafe { attachment.source_binding()? }),
            Self::CallLog(value) => value.on_create(unsafe { attachment.source_binding()? }),
            Self::Voicemail(value) => value.on_create(unsafe { attachment.source_binding()? }),
            Self::Location(value) => value.on_create(
                // SAFETY: attach validated this same paired receipt; its
                // resident caller retains code_source until attach returns.
                unsafe { attachment.code_source.as_ref() }
                    .ok_or_else(|| boundary("Contacts Provider code source is absent"))?,
            ),
            Self::Dump(value) => Ok(value.on_create()),
        }
    }
}
static OPERATIONS: image::OperationsV3 = image::OperationsV3 {
    legacy: image::OperationsV1 {
        struct_size: size_of::<image::OperationsV3>() as u32,
        reserved: 0,
        domain: image::DOMAIN,
        dispatch: Some(dispatch),
    },
    attach,
    provider_name,
    query,
    get_type,
    insert,
    delete,
    superclass,
    call,
    provider_simple_name,
};
fn boundary(message: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
}
fn finish(result: Result<(), CallbackFailure>) -> Failure {
    result.map_or_else(dispatch_failure, |_| Failure::success())
}
unsafe fn provider<'a>(instance: *mut c_void) -> Result<&'a Provider, CallbackFailure> {
    instance
        .cast::<Provider>()
        .as_ref()
        .ok_or_else(|| boundary("Contacts Provider allocation is absent"))
}
// API: M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
#[no_mangle]
unsafe extern "C" fn native_contacts_provider_instantiate_provider_v2(
    request: *const image::FactoryRequest,
    output: *mut Component,
) -> i32 {
    let Some(output) = output.as_mut() else { return 1; };
    *output = Component {
        struct_size: 0,
        interface_abi_version: 0,
        interface_struct_size: 0,
        reserved: 0,
        instance: ptr::null_mut(),
        operations: ptr::null(),
        destroy_instance: None,
        application_base: native_application_abi::ReferenceTransfer::empty(),
    };
    let Some(request) = request.as_ref() else { return 1; };
    if request.struct_size != size_of::<image::FactoryRequest>() as u32
        || request.reserved != 0
        || request.original_failure.is_null()
        || request.class_name.data.is_null()
        || (request.split_name.len != 0 && request.split_name.data.is_null())
    {
        return 1;
    }
    let class = std::slice::from_raw_parts(request.class_name.data, request.class_name.len);
    let provider = match Provider::new(class) {
        Ok(Some(value)) => value,
        Ok(None) => return 2,
        Err(original) => {
            *request.original_failure = original.into_owned_handle();
            return 3;
        }
    };
    *output = Component {
        struct_size: size_of::<Component>() as u32,
        interface_abi_version: image::VERSION,
        interface_struct_size: size_of::<image::OperationsV3>() as u32,
        reserved: 0,
        instance: Box::into_raw(Box::new(provider)).cast(),
        operations: ptr::addr_of!(OPERATIONS).cast(),
        destroy_instance: Some(destroy),
        application_base: native_application_abi::ReferenceTransfer::empty(),
    };
    0
}
// API: M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn destroy(instance: *mut c_void) {
    // The resident owner retains the code root independently until all APP
    // field destructors and this final callback have returned.
    if !instance.is_null() {
        drop(Box::from_raw(instance.cast::<Provider>()));
    }
}
// API: C:android.content.ContentProvider#<init>()
unsafe extern "C" fn superclass(instance: *mut c_void) -> native_content_provider_abi::Reference {
    (*instance.cast::<Provider>()).superclass()
}
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo), M:android.content.ContentProvider#onCreate()
unsafe extern "C" fn attach(
    instance: *mut c_void,
    attachment: *const image::Attachment,
) -> Failure {
    finish((|| {
        let attachment = attachment
            .as_ref()
            .ok_or_else(|| boundary("missing Contacts Provider attachment"))?;
        attachment.validate()?;
        let value = provider(instance)?;
        let simple: Vec<_> = value.simple_name().encode_utf16().collect();
        if image::attach_superclass(attachment, value.superclass(), &simple)? {
            let result = value.on_create(attachment)?;
            // Narrow original onCreate operation boundary, not readiness or a
            // new publish wait. A normal false is still ignored by attachInfo.
            native_log_output::info_nullable(
                native_log_output::MAIN,
                Some(&"ContactsProviderStartup".encode_utf16().collect::<Vec<_>>()),
                Some(
                    &format!("onCreate class={} returned={result}", value.class_name())
                        .encode_utf16()
                        .collect::<Vec<_>>(),
                ),
            )?;
        }
        Ok(())
    })())
}
// API: M:android.content.ContentProvider#query(android.net.Uri,String[],String,String[],String)
unsafe extern "C" fn provider_name(
    instance: *mut c_void,
    output: *mut c_void,
    receive: image::TextReceiver,
) -> Failure {
    finish(text_result(
        provider(instance).map(Provider::class_name),
        output,
        receive,
    ))
}
// API: M:android.content.ContentProvider#attachInfo(android.content.Context,android.content.pm.ProviderInfo)
unsafe extern "C" fn provider_simple_name(
    instance: *mut c_void,
    output: *mut c_void,
    receive: image::TextReceiver,
) -> Failure {
    finish(text_result(
        provider(instance).map(Provider::simple_name),
        output,
        receive,
    ))
}
unsafe fn text_result(
    value: Result<&str, CallbackFailure>,
    output: *mut c_void,
    receive: image::TextReceiver,
) -> Result<(), CallbackFailure> {
    let units: Vec<_> = value?.encode_utf16().collect();
    receive(
        output,
        image::Text {
            data: units.as_ptr(),
            length: units.len(),
        },
    );
    Ok(())
}
// API: M:android.content.ContentProvider#query(android.net.Uri,String[],String,String[],String)
unsafe extern "C" fn query(
    instance: *mut c_void,
    attribution: *const image::Attribution,
    input: *const image::CursorQuery,
    output: *mut c_void,
    receive: image::CursorReceiver,
) -> Failure {
    match provider(instance) {
        Ok(Provider::CallLog(value)) => {
            super::call_log_query::dispatch(value, attribution, input, output, receive)
        }
        Ok(_) => dispatch_failure(boundary("Contacts non-startup query entry is not paired")),
        Err(original) => dispatch_failure(original),
    }
}
// API: M:android.content.ContentProvider#call(String,String,String,android.os.Bundle), M:android.content.ContentProvider#call(String,String,android.os.Bundle)
unsafe extern "C" fn call(
    instance: *mut c_void,
    attribution: *const image::Attribution,
    input: *const image::Call,
    output: *mut c_void,
    receive: image::CallReceiver,
) -> Failure {
    match provider(instance) {
        Ok(Provider::CallLog(value)) => {
            super::call_log_sync::dispatch_call(value, attribution, input, output, receive)
        }
        Ok(_) => dispatch_failure(boundary("Contacts non-startup call entry is not paired")),
        Err(original) => dispatch_failure(original),
    }
}
// API: M:android.content.ContentProvider#getType(android.net.Uri)
unsafe extern "C" fn get_type(
    instance: *mut c_void,
    _attribution: *const image::Attribution,
    _uri: *const image::UriReference,
    _output: *mut c_void,
    _receive: image::TextReceiver,
) -> Failure {
    finish(
        provider(instance)
            .and_then(|_| Err(boundary("Contacts non-startup MIME entry is not paired"))),
    )
}
// API: M:android.content.ContentProvider#insert(android.net.Uri,android.content.ContentValues)
unsafe extern "C" fn insert(
    instance: *mut c_void,
    _attribution: *const image::Attribution,
    _uri: *const image::UriReference,
    _values: *const native_content_values_abi::Reference,
    _output: *mut c_void,
    _receive: image::UriReceiver,
) -> Failure {
    finish(
        provider(instance)
            .and_then(|_| Err(boundary("Contacts non-startup insert entry is not paired"))),
    )
}
// API: M:android.content.ContentProvider#delete(android.net.Uri,String,String[])
unsafe extern "C" fn delete(
    instance: *mut c_void,
    attribution: *const image::Attribution,
    input: *const image::Delete,
    output: *mut i32,
) -> Failure {
    match provider(instance) {
        Ok(Provider::CallLog(value)) => {
            super::call_log_query::dispatch_delete(value, attribution, input, output)
        }
        Ok(_) => dispatch_failure(boundary("Contacts non-startup delete entry is not paired")),
        Err(original) => dispatch_failure(original),
    }
}
// API: M:android.content.ContentProvider#onLowMemory(), M:android.content.ContentProvider#onTrimMemory(int), M:android.app.AppComponentFactory#instantiateProvider(ClassLoader,String)
unsafe extern "C" fn dispatch(
    instance: *mut c_void,
    input: *const image::DomainRequest,
    output: *mut image::DomainResponse,
    status: *mut i32,
) -> *mut c_void {
    let Some(status) = status.as_mut() else { return boundary("missing Contacts lifecycle status").into_owned_handle(); };
    *status = 1;
    let result = (|| {
        provider(instance)?;
        let input = input
            .as_ref()
            .ok_or_else(|| boundary("missing Contacts lifecycle request"))?;
        let output = output
            .as_mut()
            .ok_or_else(|| boundary("missing Contacts lifecycle response"))?;
        if input.struct_size != size_of::<image::DomainRequest>() as u32
            || input.reserved != 0
            || input.handle_count != 0
            || output.struct_size != size_of::<image::DomainResponse>() as u32
            || output.reserved != 0
        {
            return Err(boundary("invalid Contacts lifecycle carrier"));
        }
        output.payload_size = 0;
        output.handle_count = 0;
        output.error_size = 0;
        let value = match input.operation {
            3 if input.payload_size == 0 => Vec::new(),
            4 if input.payload_size == 4 && !input.payload.is_null() => Vec::new(),
            5 if input.payload_size == 0 => (instance as usize as u64).to_le_bytes().to_vec(),
            6 if input.payload_size == 0 => vec![1],
            _ => return Err(boundary("Contacts lifecycle operation is not paired")),
        };
        if value.len() as u64 > output.payload_capacity
            || (!value.is_empty() && output.payload.is_null())
        {
            return Err(boundary("Contacts lifecycle output is too small"));
        }
        if !value.is_empty() {
            ptr::copy_nonoverlapping(value.as_ptr(), output.payload, value.len());
        }
        output.payload_size = value.len() as u64;
        Ok(())
    })();
    match result {
        Ok(()) => {
            *status = 0;
            ptr::null_mut()
        }
        Err(original) => original.into_owned_handle(),
    }
}
