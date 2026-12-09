// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Resources.java
// Copyright (C) 2006 The Android Open Source Project

//! XmlBlock.Parser lifetime and narrow Resources.getXml boundary, in the shared Resources owner.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use super::{ensure_system, report_error};
use native_framework_resources::{
    CompiledResourceXml, CompiledXmlEvent, CompiledXmlEventKind, PackageResourcesError, ResourceAssets,
};
use native_resources_read_abi::{ReadFailure, ResourceReadError};
use std::ffi::{c_char, c_void};
use std::cell::UnsafeCell;
use std::sync::Arc;
#[cfg(target_os="android")]
#[path="resource_xml_original.rs"]
mod original_attributes;
#[cfg(target_os="android")]
#[path="xml_attributes.rs"]
pub(crate) mod xml_attributes;

extern "C" {
    #[cfg(target_os = "android")]
    fn native_compiled_xml_string_block(parser: *const c_void) -> *const c_void;
    #[cfg(not(target_os = "android"))]
    fn native_compiled_xml_pooled_string(parser: *mut c_void, index: u32,
        callback: unsafe extern "C" fn(*mut c_void, *const c_char) -> bool, context: *mut c_void,
        error: *mut c_char, capacity: usize) -> bool;
}

struct CursorState {
    // Holding table:
    // strings / same final XmlBlock.mStrings / cached text and borrowed native pool /
    // Cursor's last original Parser/AttributeSet/TypedArray reference.
    // parser / owned original parse state plus source / next and attribute reads /
    // explicit close, END_DOCUMENT or last Cursor reference, whichever occurs first.
    // block / independent same-owner native block / keeps the borrowed pool valid
    // through uncached reads and reentrant close / last Cursor reference.
    // Local lifetime difference: Java destroys the native tree at openCount zero;
    // Native retains that same tree until the last legal Parser/Cursor loan ends.
    // It adds no StringBlock back edge, pool copy, global registry or cleanup thread.
    #[cfg(target_os = "android")]
    strings: Arc<crate::native_apk_assets::StringBlock>,
    parser: Option<CompiledResourceXml>,
    started: bool,
    event: i32,
    depth: i32,
    _block: native_framework_resources::ResourceXmlBlock,
}

// One original XmlBlock.Parser allocation. Only its strong count is shared; parser access
// remains on the caller's original serialized path, never under a lock across APP callbacks.
struct Cursor(UnsafeCell<CursorState>);

impl CursorState {
    fn close(&mut self) {
        self.parser = None;
    }

    fn next(&mut self) -> Result<(i32, CompiledXmlEvent), PackageResourcesError> {
        use CompiledXmlEventKind::*;

        let document_event = |kind| CompiledXmlEvent {
            kind,
            line_number: u32::MAX,
            namespace_uri: None,
            name: None,
            text: None,
        };
        if !self.started {
            self.started = true;
            return Ok((0, document_event(StartDocument)));
        }
        let Some(parser) = self.parser.as_mut() else {
            return Ok((1, document_event(EndDocument)));
        };
        loop {
            let mut event = parser.next_event()?;
            let number = match event.kind {
                StartDocument | StartNamespace | EndNamespace => continue,
                EndDocument => 1,
                StartTag => 2,
                EndTag => 3,
                Text => 4,
            };
            self.depth = parser.depth()?;
            self.event = number;
            if event.kind == EndDocument {
                event.line_number = u32::MAX;
                self.close();
            }
            return Ok((number, event));
        }
    }
}

#[repr(C)]
/// Owned original XmlBlock.Parser reference paired with its borrowed same-cursor API handle.
pub struct XmlParserSdkView {
    object: native_application_abi::Reference,
    handle: *mut c_void,
}

// Resident reference operations of Resources.getLayout's actual returned XmlBlock.Parser.
// API: M:android.content.res.Resources#getLayout(int), M:android.content.res.Resources#getXml(int), M:android.content.res.Resources#getAnimation(int)
unsafe extern "C" fn retain_layout_parser(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Cursor>());
}
// API: M:android.content.res.Resources#getLayout(int), M:android.content.res.Resources#getXml(int), M:android.content.res.Resources#getAnimation(int)
unsafe extern "C" fn release_layout_parser(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Cursor>()));
}

// Consumes the one strong cursor obligation returned by open_result. This is a pure Rust
// owner projection, not another allocation, parser factory or independently callable C API.
pub(super) unsafe fn parser_reference(handle: *mut c_void) -> native_application_abi::Reference {
    unsafe { native_application_abi::Reference::from_raw_parts( handle.cast_const(),
        retain_layout_parser, release_layout_parser ) }
}

// Same original mXml field borrow retained by TypedArray.obtainStyledAttributes.
#[cfg(target_os = "android")]
pub(super) unsafe fn borrow_parser_reference(handle: *const c_void) -> native_application_abi::Reference {
    unsafe { Arc::increment_strong_count(handle.cast::<Cursor>()) };
    unsafe { parser_reference(handle.cast_mut()) }
}

#[cfg(target_os = "android")]
pub(super) unsafe fn pooled_text(handle: *const c_void, index: u32)
    -> Result<Option<crate::native_spannable::TextLease>, native_handler_runtime::CallbackFailure> {
    // Clone the SAME final mStrings before callbacks. The borrow of the mutable
    // Cursor does not span StringBlock resources/style lookup or reentrancy.
    let strings = unsafe { (*(*handle.cast::<Cursor>()).0.get()).strings.clone() };
    // Cursor's separate final mBlock member keeps the pool live even after
    // explicit parser close or a resource callback which reenters close.
    unsafe { strings.get_sequence(index as i32, &super::rich_text::ResourcesForStringBlock) }
}

/// Original Resources.getLayout; one same Cursor and its allocating-owner object lease.
/// # Safety
/// Non-null resources is an original retained Resources handle; output and sink are writable
/// for this synchronous call. On success the output transfers one owned parser reference.
#[no_mangle]
// API: M:android.content.res.Resources#getLayout(int)
pub unsafe extern "C" fn native_resources_layout(resources: *const c_void, id: u32,
    output: *mut XmlParserSdkView, failure: *const ReadFailure) -> bool {
    match unsafe { open_layout(resources, id) } {
        Ok(handle) => {
            output.write(XmlParserSdkView {
                object: parser_reference(handle),
                handle,
            });
            true
        }
        Err(error) => { super::package_resources::read_failure(error, &*failure); false }
    }
}

unsafe fn open_layout(resources: *const c_void, id: u32)
    -> Result<*mut c_void, PackageResourcesError> {
    let assets = if resources.is_null() {
        let system = ensure_system().map_err(super::original_resource_error)?;
        ResourceAssets::from(system.assets.clone())
    } else { super::package_resources::resource_reference(resources).assets() };
    open_result(&assets, id, "layout")
}

#[cfg(target_os = "android")]
pub(super) unsafe fn adopt_layout_parser(handle: *mut c_void) -> native_system_resources_client::XmlResourceParser {
    use native_system_resources_client::{XmlParserSdkView, XmlResourceParser};
    let view = unsafe { XmlParserSdkView::from_owner_reference(parser_reference(handle)) };
    XmlResourceParser::from_sdk_view(view).unwrap_or_else(|_| unreachable!("same owner XmlBlock projection"))
}

#[cfg(target_os = "android")]
pub(crate) fn layout_for_resources(resources: &native_system_resources_client::Resources, id: u32)
    -> Result<native_system_resources_client::XmlResourceParser, ResourceReadError> {
    let handle = unsafe { open_layout(resources.borrowed_handle(), id) }
        .map_err(super::package_resources::resource_read_error)?;
    Ok(unsafe { adopt_layout_parser(handle) })
}

/// Resources.getAttributeSetSourceResId on this same original XmlBlock.Parser.
/// # Safety
/// Null denotes a null AttributeSet; nonnull is an exclusively borrowed same-owner Cursor.
// API: M:android.content.res.Resources#getAttributeSetSourceResId(android.util.AttributeSet)
#[no_mangle]
pub unsafe extern "C" fn native_resources_xml_source_resource_id(handle: *const c_void) -> u32 {
    if handle.is_null() { return 0; }
    let cursor = &*(*handle.cast::<Cursor>()).0.get();
    cursor.parser.as_ref().map_or(0, CompiledResourceXml::source_resource_id)
}

/// Original XmlBlock.Parser.getDepth, including its retained mDepth after close.
/// # Safety
/// Handle is a retained same-owner Cursor, serialized on its original caller.
// API: M:org.xmlpull.v1.XmlPullParser#getDepth()
#[no_mangle]
pub unsafe extern "C" fn native_resources_xml_depth(handle: *const c_void) -> i32 {
    (*(*handle.cast::<Cursor>()).0.get()).depth
}

/// AttributeSet.getPositionDescription on this exact parser at the time of the call.
/// # Safety
/// The same Cursor remains retained and exclusively accessed. The callback copies its
/// UTF-16 result synchronously and the ReadFailure sink stays live until return.
#[no_mangle]
// API: M:android.util.AttributeSet#getPositionDescription()
pub unsafe extern "C" fn native_resources_xml_position_description(handle: *const c_void,
    context: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u16, usize),
    failure: *const ReadFailure) -> bool {
    let cursor = &*(*handle.cast::<Cursor>()).0.get();
    match cursor.parser.as_ref().and_then(CompiledResourceXml::position_description) {
        Some(text) => { receive(context, text.as_ptr(), text.len()); true }
        None => {
            // XmlBlock.Parser.getLineNumber's actual ERROR_NULL_DOCUMENT branch.
            super::package_resources::read_failure(PackageResourcesError::Original {
                failure: native_throwable_sdk::null_pointer_message(Some(
                    &"Null document".to_utf16_vec())),
                not_found: false, is_exception: true,
            }, &*failure);
            false
        }
    }
}

/// Borrows the exact live XmlBlock.Parser at its current START_TAG without moving the cursor.
/// # Safety
/// `handle` is a live, exclusively borrowed cursor created by this Resources owner.
#[cfg(not(target_os = "android"))]
pub(super) unsafe fn with_current_native_parser<T>(handle: *const c_void,
    read: impl FnOnce(*mut c_void) -> Result<T, String>) -> Result<T, String> {
    if handle.is_null() { return Err("Resources XML parser is null".to_owned()); }
    let cursor = &*(*handle.cast::<Cursor>()).0.get();
    if cursor.event != 2 { return Err("Resources XML parser is not at a START_TAG".to_owned()); }
    let parser = cursor.parser.as_ref()
        .ok_or_else(|| "Resources XML parser is closed".to_owned())?;
    parser.with_native_parser_read(|native| read(native).map_err(PackageResourcesError::Bridge))
        .map_err(|error| error.to_string())
}

/// Same parser/current-generation borrow, without erasing an original failure
/// into the legacy String-only diagnostic boundary.
/// # Safety
/// Same live, exclusively borrowed Resources Cursor; callback never retains or
/// destroys the mature native parser, and no cursor advancement occurs here.
pub(super) unsafe fn with_current_native_parser_classified<T>(handle: *const c_void,
    read: impl FnOnce(*mut c_void) -> Result<T, PackageResourcesError>)
    -> Result<T, native_handler_runtime::CallbackFailure> {
    let result = (|| {
        if handle.is_null() { return Err(PackageResourcesError::Bridge("Resources XML parser is null".to_owned())); }
        let cursor = &*(*handle.cast::<Cursor>()).0.get();
        if cursor.event != 2 {
            return Err(PackageResourcesError::Bridge("Resources XML parser is not at a START_TAG".to_owned()));
        }
        let parser = cursor.parser.as_ref()
            .ok_or_else(|| PackageResourcesError::Bridge("Resources XML parser is closed".to_owned()))?;
        parser.with_native_parser_read(read)
    })();
    result.map_err(|error| match error {
        PackageResourcesError::Original { failure, .. } => failure,
        error => native_handler_runtime::CallbackFailure::new(error),
    })
}

/// Resources.obtainAttributes on the current compiled XML cursor, without advancing it. The original
/// AssetManager.retrieveAttributes is already implemented by CompiledResourceXml; this
/// boundary only copies its selected TypedArray rows to the retained Resources client.
/// # Safety
/// Non-null `handle` is uniquely borrowed; null is the original nullable AttributeSet.
/// `attributes` and the callback/context remain valid
/// for the synchronous call, and the callback copies any borrowed string before return.
/// `source` is writable for one owned Reference only on success; `failure` is a live sink.
#[no_mangle]
pub unsafe extern "C" fn native_resources_xml_obtain_unthemed_attributes(
    resources: *const c_void, handle: *mut c_void, attributes: *const u32,
    count: usize, context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const u32, *const u8, usize),
    source: *mut native_application_abi::Reference, failure: *const ReadFailure,
) -> bool {
    let report = |message: &str| {
        super::package_resources::read_failure(PackageResourcesError::Bridge(message.to_owned()), &*failure);
        false
    };
    if count != 0 && attributes.is_null() {
        return report("invalid Resources.obtainAttributes arguments");
    }
    let requested = if count == 0 { &[] } else { std::slice::from_raw_parts(attributes, count) };
    match obtain_unthemed_attributes(resources, handle, requested) {
        Ok((values, retained)) => {
            for value in values {
                let string = value.string_value();
                receive(context, value.native_row().as_ptr(),
                    string.map_or(std::ptr::null(), str::as_ptr),
                    string.map_or(0, str::len));
            }
            #[cfg(target_os = "android")]
            let retained = retained.with_xml(borrow_parser_reference(handle));
            source.write(super::resource_theme::typed_array_source_reference(retained));
            true
        }
        Err(cause) => { super::package_resources::read_failure(cause, &*failure); false }
    }
}

/// The same Resources and mutable parser handles are live for the call.
pub(super) unsafe fn obtain_unthemed_attributes(resources: *const c_void, handle: *const c_void,
    attributes: &[u32]) -> Result<(Vec<native_framework_resources::StyledResourceValue>,
        super::resource_theme::TypedArraySource), PackageResourcesError> {
    use super::resource_theme::{ParentResources, TypedArraySource};
    let parent = if resources.is_null() {
        ParentResources::System(ensure_system().map_err(super::original_resource_error)?)
    } else { ParentResources::Package(super::package_resources::resource_reference(resources)) };
    // TypedArray.obtain captures Assets, then metrics before retrieveAttributes reads the
    // receiver's current Assets again. The retained old Impl must survive replacement.
    let retained = TypedArraySource::capture(&parent);
    let assets = match parent {
        super::resource_theme::ParentResources::System(resources) => ResourceAssets::from(resources.assets.clone()),
        super::resource_theme::ParentResources::Package(resources) => resources.assets(),
    };
    // AssetManager.retrieveAttributes checks parser only after TypedArray.obtain and
    // the receiver's live AssetManager read. Preserve that original prefix for null.
    if handle.is_null() {
        return Err(PackageResourcesError::Original {
            failure: native_throwable_sdk::null_pointer_message(Some(
                &"parser".to_utf16_vec())),
            not_found: false, is_exception: true,
        });
    }
    let cursor = &mut *(*handle.cast::<Cursor>()).0.get();
    let Some(parser) = cursor.parser.as_mut() else {
        return Err(PackageResourcesError::Bridge("Resources XML parser is closed".to_owned()));
    };
    let values = parser.unthemed_attributes_for(&assets, attributes)?;
    Ok((values, retained))
}

/// Reads the current XmlBlock's pooled string while the same parser remains live.
/// # Safety
/// `handle` is live and exclusively borrowed; `callback` and writable error storage remain valid
/// for this synchronous call. The callback must copy the borrowed string before returning.
#[no_mangle]
pub unsafe extern "C" fn native_resources_xml_pooled_string(handle: *const c_void, index: u32,
    callback: unsafe extern "C" fn(*mut c_void, *const c_char) -> bool, context: *mut c_void,
    error: *mut c_char, capacity: usize) -> bool {
    #[cfg(target_os = "android")]
    {
        let result = (|| -> Result<(), native_handler_runtime::CallbackFailure> {
            let text = unsafe { pooled_text(handle, index) }?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let units = text.text().to_utf16()?;
            // Only the existing String-only UTF-8/NUL callback is projected
            // here. Rich TypedArray readers keep the very same TextLease.
            let string = String::from_utf16_lossy(&units);
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(string.len().saturating_add(1))
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            bytes.extend_from_slice(string.as_bytes());
            bytes.push(0);
            if unsafe { callback(context, bytes.as_ptr().cast()) } { Ok(()) }
            else { Err(native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other, "original XML string callback rejected value"))) }
        })();
        match result {
            Ok(()) => true,
            Err(cause) => { unsafe { report_error(error, capacity, &cause.to_string()) }; false }
        }
    }
    #[cfg(not(target_os = "android"))]
    {
    match with_current_native_parser(handle, |native| {
        let mut reason = [0 as c_char; 512];
        if native_compiled_xml_pooled_string(native, index, callback, context,
            reason.as_mut_ptr(), reason.len()) { Ok(()) }
        else { Err(std::ffi::CStr::from_ptr(reason.as_ptr()).to_string_lossy().into_owned()) }
    }) {
        Ok(()) => true,
        Err(cause) => { report_error(error, capacity, &cause); false }
    }
    }
}

// Preserve the producer's error category until the caller chooses its original catch scope.
// Bridge/stale failures are not proven Resources.NotFoundException and must not become null XML.
// Arc supplies the resident Reference's atomic retain/release only. Cursor access is still
// serialized by the original caller; the non-Send/non-Sync Rust cursor is never sent/shared.
pub(super) fn open_result(assets: &ResourceAssets, id: u32, resource_type: &str)
    -> Result<*mut c_void, PackageResourcesError> {
    let parser = (|| {
        let value = assets.resolve_resource(id, 0, true)?;
        if value.data_type() != 3 {
            return Err(PackageResourcesError::NotFound(format!(
                "Resource ID #0x{id:x} type #0x{:x} is not valid", value.data_type())));
        }
        let path = value.string_value().unwrap_or("<no resource path>");
        value.open_compiled_xml().map_err(|cause| {
            let diagnostic = format!(
                "File {path} from xml type {resource_type} resource ID #0x{id:x}: {cause}");
            match cause {
                original @ PackageResourcesError::Original { .. } => original,
                PackageResourcesError::XmlFileNotFound(mut cause) => {
                    cause.resources_message = Some(format!(
                        "File {path} from xml type {resource_type} resource ID #0x{id:x}"));
                    PackageResourcesError::XmlFileNotFound(cause)
                }
                PackageResourcesError::NotFound(_) => PackageResourcesError::NotFound(diagnostic),
                PackageResourcesError::XmlParser(_) => PackageResourcesError::XmlParser(diagnostic),
                PackageResourcesError::InvalidFacts(_) => PackageResourcesError::InvalidFacts(diagnostic),
                PackageResourcesError::Bridge(_) => PackageResourcesError::Bridge(diagnostic),
                PackageResourcesError::Stale(_) => PackageResourcesError::Stale(diagnostic),
            }
        })
    })()?;
    #[cfg(target_os = "android")]
    let strings = unsafe { parser.with_native_parser_read(|native| Ok(
        crate::native_apk_assets::xml_string_block(native_compiled_xml_string_block(native)))) }?;
    let block = parser.retain_block();
    Ok(Arc::into_raw(Arc::new(Cursor(UnsafeCell::new(CursorState {
            #[cfg(target_os = "android")]
            strings,
            parser: Some(parser), started: false, event: 0, depth: 0, _block: block,
        })))).cast_mut().cast())
}

/// # Safety
/// The synchronous original failure sink must remain valid for this call.
/// `object` is writable and receives one owned same-parser Reference only on non-null return;
/// the returned handle borrows that Reference and does not own a second strong count.
#[no_mangle]
pub unsafe extern "C" fn native_resources_system_xml(id: u32, failure: *const ReadFailure,
    object: *mut native_application_abi::Reference) -> *mut c_void {
    native_resources_system_xml_classified(id, failure, object)
}

/// Resources.getSystem().getXml with the original NotFound producer and retained cause.
/// Unknown bridge or stale-owner failures remain non-NotFound diagnostics.
/// # Safety
/// `failure` is a live synchronous sink and neither it nor its borrowed callback data is retained.
/// `object` is writable for one owned Reference only on non-null return; the handle borrows it.
#[no_mangle]
pub unsafe extern "C" fn native_resources_system_xml_classified(id: u32,
    failure: *const ReadFailure, object: *mut native_application_abi::Reference) -> *mut c_void {
    let result = ensure_system().map_err(super::original_resource_error)
        .and_then(|system| open_result(&ResourceAssets::from(system.assets.clone()), id, "xml"));
    match result {
        Ok(parser) => { object.write(parser_reference(parser)); parser }
        Err(cause) => {
            super::package_resources::read_failure(cause, &*failure);
            std::ptr::null_mut()
        }
    }
}

/// Resources.getAnimation on the original system Resources (same XML cache/parser owner).
/// # Safety
/// The original Throwable failure sink remains live for this synchronous call.
/// `object` is writable for one owned Reference only on non-null return; the handle borrows it.
#[no_mangle]
pub unsafe extern "C" fn native_resources_system_animation(id: u32,
    failure: *const ReadFailure, object: *mut native_application_abi::Reference) -> *mut c_void {
    match ensure_system().map_err(super::original_resource_error).and_then(|system|
        open_result(&ResourceAssets::from(system.assets.clone()), id, "anim")) {
        Ok(parser) => { object.write(parser_reference(parser)); parser }
        Err(cause) => { super::package_resources::read_failure(cause, &*failure); std::ptr::null_mut() }
    }
}

/// # Safety
/// Unique cursor access; callback borrows its name only until return. No reentrant cursor access.
#[no_mangle]
pub unsafe extern "C" fn native_resources_xml_next(handle: *mut c_void, context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, i32, i32, u32, *const u8, usize, *const u8, usize),
    error: *mut c_char, capacity: usize) -> i32 {
    xml_next(handle, context, receive, error, capacity, std::ptr::null())
}

/// XmlBlock.Parser.next with a borrowed, synchronous original Throwable failure sink.
/// # Safety
/// The unique cursor and sink remain live for this call; the receiver retains any exception.
#[no_mangle]
pub unsafe extern "C" fn native_resources_xml_next_classified(handle: *mut c_void,
    context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, i32, i32, u32, *const u8, usize, *const u8, usize),
    failure: *const ReadFailure) -> i32 {
    xml_next(handle, context, receive, std::ptr::null_mut(), 0, failure)
}

unsafe fn xml_next(handle: *mut c_void, context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, i32, i32, u32, *const u8, usize, *const u8, usize),
    error: *mut c_char, capacity: usize, failure: *const ReadFailure) -> i32 {
    let cursor = &mut *(*handle.cast::<Cursor>()).0.get();
    match cursor.next() {
        Ok((kind, event)) => {
            let name = event.name.as_deref();
            let text = event.text.as_deref();
            receive(context, kind, cursor.depth, event.line_number,
                name.map_or(std::ptr::null(), str::as_ptr), name.map_or(0, str::len),
                text.map_or(std::ptr::null(), str::as_ptr), text.map_or(0, str::len));
            1
        }
        Err(cause) => {
            report_error(error, capacity, &cause.to_string());
            let status = if matches!(cause, PackageResourcesError::XmlParser(_)) { -1 } else { 0 };
            if !failure.is_null() { report_xml_read_failure(cause, &*failure); }
            status
        }
    }
}

unsafe fn report_xml_read_failure(cause: PackageResourcesError, sink: &ReadFailure) {
    let error = xml_read_error(cause);
    let code = if error.not_found { 1 } else { 2 };
    (sink.report)(sink.context, code, error.message.as_ptr(), error.message.len(),
        error.original.as_ref().map_or(std::ptr::null(), |original| original));
}

fn xml_read_error(cause: PackageResourcesError) -> ResourceReadError {
    use native_throwable_print_abi::{leaf, LocalExceptionReadout};
    use native_throwable_text_abi::{CatchMembership, Description};
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    static PARSER: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), java_error: false,
        thread_death: false, runtime_exception: false, root_view: None, get_cause: None,
        unknown_host: false, dead_system: false,
    };
    static INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout { describe: None, ..PARSER };
    if let PackageResourcesError::XmlParser(message) = &cause {
        // XmlBlock.Parser.next throws only after nativeNext reports BAD_DOCUMENT. Capture here,
        // after that operation, and hand a borrowed reference to the synchronous sink.
        let description = Description::utf8("org.xmlpull.v1.XmlPullParserException", Some(message))
            .with_catch_membership(CatchMembership::XmlPullParser);
        let readout = if description.code() == 0 { &PARSER } else { &INCOMPLETE };
        let original = unsafe { binder::LocalException::from_owned(
            leaf::native_throwable_leaf_create(description, native_stack_trace_capture()),
            (readout as *const LocalExceptionReadout).cast(),
            leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release) };
        ResourceReadError { not_found: false, message: cause.to_string(), original: Some(original) }
    } else {
        super::package_resources::resource_read_error(cause)
    }
}

/// Reads one retained compiled attribute at its original getAttributeValue call site.
/// # Safety
/// Raw UTF-8 bytes and the synchronous callback/sink remain valid through this call. Null raw
/// bytes mean an absent rawValue, while a non-null zero-length view is a present empty value.
#[no_mangle]
pub unsafe extern "C" fn native_resources_xml_attribute(index: u32,
    raw: *const u8, raw_len: usize, data_type: u8, data: u32,
    context: *mut c_void, receive: unsafe extern "C" fn(*mut c_void, *const u8, usize),
    error: *mut c_char, capacity: usize, failure: *const ReadFailure) -> bool {
    // The client retains only an immutable current-attribute projection. Coercion and the
    // Throwable construction remain in Resources and run only at the original getter call.
    if raw.is_null() && data_type == 0 {
        let message = index.to_string();
        report_error(error, capacity, &message);
        if !failure.is_null() {
            report_attribute_index_failure(&message, &*failure);
        }
        return false;
    }
    let result = (|| {
        let raw_value = if raw.is_null() { None } else {
            Some(std::str::from_utf8(std::slice::from_raw_parts(raw, raw_len))
                .map_err(|error| PackageResourcesError::Bridge(error.to_string()))?.to_owned())
        };
        native_framework_resources::CompiledXmlAttribute {
            name_resource_id: 0, namespace_uri: None, name: String::new(),
            data_type, data, string_value: None, raw_value,
        }.xml_value()
    })();
    match result {
        Ok(value) => {
            receive(context, value.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()),
                value.as_ref().map_or(0, String::len));
            true
        }
        Err(cause) => {
            report_error(error, capacity, &cause.to_string());
            if !failure.is_null() { report_xml_read_failure(cause, &*failure); }
            false
        }
    }
}

unsafe fn report_attribute_index_failure(message: &str, sink: &ReadFailure) {
    use native_throwable_print_abi::{leaf, LocalExceptionReadout};
    extern "C" { fn native_stack_trace_capture() -> *mut c_void; }
    static INDEX: LocalExceptionReadout = LocalExceptionReadout { print_no_args: None,
        describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print),
        leaf_view: Some(leaf::native_throwable_leaf_view), java_error: false,
        thread_death: false, runtime_exception: true, root_view: None, get_cause: None,
        unknown_host: false, dead_system: false,
    };
    static INCOMPLETE: LocalExceptionReadout = LocalExceptionReadout { describe: None, ..INDEX };
    let trace = native_stack_trace_capture();
    let description = native_throwable_text_abi::Description::utf8(
        "java.lang.IndexOutOfBoundsException", Some(message));
    let operations = if description.code() == 0 { &INDEX } else { &INCOMPLETE };
    let original = binder::LocalException::from_owned(
        leaf::native_throwable_leaf_create(description, trace),
        (operations as *const LocalExceptionReadout).cast(),
        leaf::native_throwable_leaf_retain, leaf::native_throwable_leaf_release);
    (sink.report)(sink.context, 2, message.as_ptr(), message.len(), &original);
}

/// Enumerates the current XmlBlock.Parser START_TAG in the compiled parser's original index
/// order. Namespace and rawValue are nullable; no value getter or coercion runs during this read.
/// Borrowed UTF-8 views last only for each callback.
/// # Safety
/// `handle` is a live cursor, `receive` and its context remain valid for each synchronous call,
/// and the callback copies all borrowed views before returning. No concurrent cursor access.
#[no_mangle]
pub unsafe extern "C" fn native_resources_xml_attributes(handle: *const c_void,
    context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, u32, *const u8, usize, *const u8, usize,
        *const u8, usize, u8, u32),
    error: *mut c_char, capacity: usize) -> i32 {
    xml_attributes(handle, context, receive, error, capacity, std::ptr::null())
}

/// Enumerates the current START_TAG with the same typed failure sink as `next_classified`.
/// # Safety
/// The cursor is live, callback views are borrowed only through the call, and the sink retains
/// any exception synchronously before the producer releases it.
#[no_mangle]
pub unsafe extern "C" fn native_resources_xml_attributes_classified(handle: *const c_void,
    context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, u32, *const u8, usize, *const u8, usize,
        *const u8, usize, u8, u32), failure: *const ReadFailure) -> i32 {
    xml_attributes(handle, context, receive, std::ptr::null_mut(), 0, failure)
}

// Same current START_TAG metadata for the original StateListAnimator inflater.
// Its original AttributeSet.getAttributeNameResource/boolean reads need the
// compiled ID and typed value, not a name table or the SDK's textual snapshot.
// Caller retains this exact serialized parser's SDK view through RETURN.
#[cfg(target_os = "android")]
pub(super) unsafe fn attribute_metadata(handle: *const c_void)
    -> Result<Vec<native_framework_resources::CompiledXmlAttribute>, native_handler_runtime::CallbackFailure> {
    let result = (|| {
        if handle.is_null() {
            return Err(PackageResourcesError::Bridge("Resources XML parser is null".to_owned()));
        }
        let cursor = &*(*handle.cast::<Cursor>()).0.get();
        if cursor.event != 2 {
            return Err(PackageResourcesError::Bridge("Resources XML attributes require START_TAG".to_owned()));
        }
        let parser = cursor.parser.as_ref().ok_or_else(||
            PackageResourcesError::Bridge("Resources XML parser is closed".to_owned()))?;
        // The metadata is owned, including original resource IDs/raw values.
        // Do not coerce unknown or skipped values while enumerating this tag.
        parser.attributes()
    })();
    result.map_err(|cause| {
        let mut failure = None;
        report_xml_read_failure(cause, &ReadFailure::receiver(&mut failure));
        let mut failure = failure.expect("same XML owner supplies its original attribute failure");
        match failure.original.take() {
            Some(original) => native_binder_failure_sdk::status_to_callback_failure(
                binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original)),
            None => native_handler_runtime::CallbackFailure::new(failure),
        }
    })
}

unsafe fn xml_attributes(handle: *const c_void, context: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, u32, *const u8, usize, *const u8, usize,
        *const u8, usize, u8, u32), error: *mut c_char, capacity: usize,
    failure: *const ReadFailure) -> i32 {
    if handle.is_null() {
        let cause = PackageResourcesError::Bridge("Resources XML parser is null".to_owned());
        report_error(error, capacity, "Resources XML parser is null");
        if !failure.is_null() { report_xml_read_failure(cause, &*failure); }
        return 0;
    }
    let cursor = &*(*handle.cast::<Cursor>()).0.get();
    if cursor.event != 2 {
        let cause = PackageResourcesError::Bridge("Resources XML attributes require START_TAG".to_owned());
        report_error(error, capacity, "Resources XML attributes require START_TAG");
        if !failure.is_null() { report_xml_read_failure(cause, &*failure); }
        return 0;
    }
    let Some(parser) = cursor.parser.as_ref() else {
        let cause = PackageResourcesError::Bridge("Resources XML parser is closed".to_owned());
        report_error(error, capacity, "Resources XML parser is closed");
        if !failure.is_null() { report_xml_read_failure(cause, &*failure); }
        return 0;
    };
    // Metadata enumeration is not a getAttributeValue call. Unknown/skipped attributes must
    // not coerce or construct exceptions before a consumer actually reads their values.
    let result = parser.attributes();
    match result {
        Ok(attributes) => {
            for (index, attribute) in attributes.iter().enumerate() {
                let namespace = &attribute.namespace_uri;
                let name = &attribute.name;
                let raw = &attribute.raw_value;
                receive(context, index as u32, namespace.as_ref().map_or(std::ptr::null(), |text| text.as_ptr()),
                    namespace.as_ref().map_or(0, String::len), name.as_ptr(), name.len(),
                    raw.as_ref().map_or(std::ptr::null(), |text| text.as_ptr()),
                    raw.as_ref().map_or(0, String::len), attribute.data_type, attribute.data);
            }
            1
        }
        Err(cause) => {
            report_error(error, capacity, &cause.to_string());
            let status = if matches!(cause, PackageResourcesError::XmlParser(_)) { -1 } else { 0 };
            if !failure.is_null() { report_xml_read_failure(cause, &*failure); }
            status
        }
    }
}

/// # Safety
/// Close once or repeatedly while the cursor handle remains live; no concurrent access.
#[no_mangle]
pub unsafe extern "C" fn native_resources_xml_close(handle: *mut c_void) {
    (*(*handle.cast::<Cursor>()).0.get()).close();
}

/// # Safety
/// Consumes exactly one live cursor handle, after all synchronous calls have returned.
#[no_mangle]
pub unsafe extern "C" fn native_resources_xml_release(handle: *mut c_void) {
    drop(Arc::from_raw(handle.cast::<Cursor>()));
}
