// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DeviceManagementResourcesProvider's own lock and persisted resource overrides.
//! Loading inserts records as the parser reaches them; a later parse error keeps that prefix.
#[cfg(target_os = "android")]
use native_framework::android_binary_xml;

#[allow(unused_imports)] // Some consumers are feature/test gated.
#[cfg(native_services_image)]
use native_framework::native_atomic_file;
use native_utf16::EncodeUtf16 as _;
use android_binary_xml::{AttributeValue, Event, Reader};
use native_handler_runtime::CallbackFailure;
use native_device_policy_service_aidl::aidl::com::android::server::devicepolicy::nativedevicepolicy::NativeParcelableResource::NativeParcelableResource;
use std::{cell::RefCell, collections::BTreeMap, io::{self, Read}, path::PathBuf,
    rc::Rc, sync::Mutex};
use xml::reader::{EventReader, XmlEvent};
#[cfg(target_os = "android")]
use native_framework::native_log_output as resource_log;
#[cfg(not(target_os = "android"))]
use native_log_output as resource_log;

const TAG: &str = "DevicePolicyManagerService";
type Key = Option<String>;
type Styles = BTreeMap<Key, NativeParcelableResource>;
type Sources = BTreeMap<Key, Styles>;
#[derive(Default)]
struct Resources {
    styles: BTreeMap<Key, Styles>,
    sources: BTreeMap<Key, Sources>,
    strings: BTreeMap<Key, NativeParcelableResource>,
}
pub(super) struct ManagementResourcesProvider { file: PathBuf, resources: Mutex<Resources> }
impl ManagementResourcesProvider {
    pub(super) fn new(data_root: PathBuf) -> Self {
        Self { file: data_root.join("system/updated_resources.xml"), resources: Mutex::new(Resources::default()) }
    }
    pub(super) fn get_string(&self, id: &str) -> Option<NativeParcelableResource> {
        self.resources.lock().unwrap().strings.get(&Some(id.to_owned())).map(copy_resource)
    }
    pub(super) fn get_drawable(&self, id: &str, style: &str, source: &str)
        -> Option<NativeParcelableResource> {
        // DeviceManagementResourcesProvider.java182–208: the exact source override wins;
        // a missing source or style falls back to the same provider's style-only entry.
        // Keep both lookups under the original provider lock, not the DPMS policy lock.
        let resources = self.resources.lock().unwrap();
        let id = Some(id.to_owned());
        let style = Some(style.to_owned());
        let source = Some(source.to_owned());
        if let Some(resource) = resources.sources.get(&id)
            .and_then(|sources| sources.get(&source))
            .and_then(|styles| styles.get(&style)) {
            return Some(copy_resource(resource));
        }
        resources.styles.get(&id).and_then(|styles| styles.get(&style)).map(copy_resource)
    }
    pub(super) fn load(&self) -> Result<(), CallbackFailure> {
        let mut resources = self.resources.lock().unwrap();
        let file = native_file_path_client::FilePath::from_native_path(&self.file)
            .map_err(uncaught_io)?;
        if !file.exists().map_err(io_failure)? {
            resource_log::debug(resource_log::MAIN, TAG,
                &format!("{} doesn't exist", self.file.display()));
            return Ok(());
        }
        resource_log::debug(resource_log::MAIN, TAG,
            &format!("Reading from {}", self.file.display()));
        // Keep the same input alive through the catch log, then closeQuietly in its Drop.
        let mut input = match native_atomic_file::open_atomic_read(&self.file) {
            Ok(input) => input,
            Err(error) => return catch_io(error),
        };
        let mut magic = [0; 4];
        let mut count = 0;
        while count < magic.len() {
            match input.read(&mut magic[count..]) {
                Ok(0) => break, Ok(read) => count += read,
                Err(error) => return catch_io(error),
            }
        }
        let stream = io::Cursor::new(&magic[..count]).chain(&mut input);
        let result = if magic == *b"ABX\0" && count == 4 {
            read_binary(stream, &mut resources)
        } else { read_text(stream, &mut resources) };
        match result {
            Ok(()) => Ok(()),
            Err(LoadError::Io(error)) => catch_io(error),
            Err(LoadError::Xml(message)) => log_exception("Error parsing resources file",
                &xml_exception(&message)),
            Err(LoadError::Original(error)) => Err(error),
        }
    }
}
fn copy_resource(value: &NativeParcelableResource) -> NativeParcelableResource {
    NativeParcelableResource { resourceId: value.resourceId, packageName: value.packageName.clone(),
        resourceName: value.resourceName.clone(), resourceType: value.resourceType }
}
enum LoadError { Io(io::Error), Xml(String), Original(CallbackFailure) }
fn start(resources: &mut Resources, depth: usize, tag: &str,
    attributes: &BTreeMap<String, AttributeValue>) -> Result<bool, LoadError> {
    if depth == 1 {
        if tag == "root" { return Ok(true); }
        resource_log::error(resource_log::MAIN, TAG, &format!("Invalid root tag: {tag}"));
        return Ok(false);
    }
    if depth > 2 { return Ok(true); }
    if !matches!(tag, "drawable-style-entry" | "drawable-source-entry" | "string-entry") {
        resource_log::error(resource_log::MAIN, TAG, &format!("Unexpected tag: {tag}"));
        return Ok(false);
    }
    let text = |name: &str| attributes.get(name).and_then(AttributeValue::as_string);
    let integer = |name: &str| attributes.get(name).and_then(AttributeValue::as_i32)
        .ok_or_else(|| LoadError::Xml(format!("Missing or invalid integer attribute {name}")));
    // ParcelableResource.createFromXml reads both integers before its constructor's two
    // requireNonNull calls. Those NPEs are not in the reader's XML/IOException catch.
    let resource_id = integer("resource-id")?;
    let package_name = text("package-name");
    let resource_name = text("resource-name");
    let resource_type = integer("resource-type")?;
    let resource = NativeParcelableResource { resourceId: resource_id,
        packageName: package_name.ok_or_else(|| LoadError::Original(native_throwable_sdk::null_pointer_failure()))?,
        resourceName: resource_name.ok_or_else(|| LoadError::Original(native_throwable_sdk::null_pointer_failure()))?,
        resourceType: resource_type };
    match tag {
        "drawable-style-entry" => {
            resources.styles.entry(text("drawable-id")).or_default().insert(text("drawable-style"), resource);
        }
        "drawable-source-entry" => {
            resources.sources.entry(text("drawable-id")).or_default()
                .entry(text("drawable-source")).or_default().insert(text("drawable-style"), resource);
        }
        _ => { resources.strings.insert(text("source-id"), resource); }
    }
    Ok(true)
}
fn read_binary(input: impl Read, resources: &mut Resources) -> Result<(), LoadError> {
    let mut parser = Reader::new(input).map_err(LoadError::Io)?;
    let mut depth = 0;
    loop {
        match parser.next_event().map_err(LoadError::Io)? {
            Event::Start(element) => { depth += 1;
                if !start(resources, depth, &element.name, &element.attributes)? { return Ok(()); } }
            Event::End { .. } => { depth -= 1; }
            Event::EndDocument => return Ok(()), Event::Text(_) => {}
        }
    }
}
// XML-rs otherwise turns a stream error into parser text. Keep the actual File failure
// alongside that temporary parser error so its catch and Throwable lease remain exact.
struct TrackedInput<R> { input: R, failure: Rc<RefCell<Option<io::Error>>> }
impl<R: Read> Read for TrackedInput<R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        self.input.read(bytes).map_err(|error| {
            let kind = error.kind(); *self.failure.borrow_mut() = Some(error);
            io::Error::new(kind, "original resources stream failure")
        })
    }
}
fn read_text(input: impl Read, resources: &mut Resources) -> Result<(), LoadError> {
    let failure = Rc::new(RefCell::new(None));
    let parser = EventReader::new(TrackedInput { input, failure: failure.clone() });
    let mut depth = 0;
    for event in parser {
        let event = event.map_err(|error| match failure.borrow_mut().take() {
            Some(error) => LoadError::Io(error), None => LoadError::Xml(error.to_string()) })?;
        match event {
            XmlEvent::StartElement { name, attributes, .. } => {
                depth += 1;
                let attributes = attributes.into_iter().filter(|attribute| attribute.name.namespace.is_none())
                    .map(|attribute| (attribute.name.local_name, AttributeValue::String(attribute.value))).collect();
                if !start(resources, depth, &name.local_name, &attributes)? { return Ok(()); }
            }
            XmlEvent::EndElement { .. } => { depth -= 1; }
            _ => {}
        }
    }
    Ok(())
}
fn io_failure(error: impl Into<native_file_path_client::OperationError>) -> CallbackFailure {
    match error.into().into_uncaught() {
        Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn catch_io(error: io::Error) -> Result<(), CallbackFailure> {
    if !native_atomic_file::is_io_error(&error) {
        return Err(uncaught_io(error));
    }
    if let Some(readout) = native_atomic_file::exception_readout(&error) {
        return log_readout("Error parsing resources file", readout);
    }
    // ABX's own malformed-data/EOF errors are parser-declared IOException, not a guessed
    // RuntimeException. They have no original File Throwable to unwrap.
    log_exception("Error parsing resources file", &native_throwable_sdk::io_message(Some(
        &error.to_string().to_utf16_vec())))
}
fn uncaught_io(error: io::Error) -> CallbackFailure {
    match native_atomic_file::into_policy_uncaught(error) {
        Ok(error) => unsafe { CallbackFailure::from_uncaught(error) },
        Err(error) => CallbackFailure::new(error),
    }
}
fn xml_exception(message: &str) -> CallbackFailure {
    use native_throwable_print_abi::{leaf, BorrowedException, LocalExceptionReadout};
    extern "C" { fn native_stack_trace_capture() -> *mut std::ffi::c_void; }
    let operations = LocalExceptionReadout { print_no_args: None, describe: Some(leaf::native_throwable_leaf_describe_utf8),
        print_stack: Some(leaf::native_throwable_leaf_print), leaf_view: Some(leaf::native_throwable_leaf_view),
        root_view: None, get_cause: None, unknown_host: false, dead_system: false,
        java_error: false, thread_death: false, runtime_exception: false };
    unsafe {
        let payload = leaf::native_throwable_leaf_create(native_throwable_text_abi::Description::utf8(
            "org.xmlpull.v1.XmlPullParserException", Some(message)), native_stack_trace_capture());
        CallbackFailure::from_uncaught(native_thread_client::UncaughtFailure {
            error: native_thread_client::Failure { payload, destroy: Some(leaf::native_throwable_leaf_release),
                describe: operations.describe }, print_stack: operations.print_stack, thread_death: false,
            readout: BorrowedException { context: payload, operations },
        })
    }
}
fn log_exception(message: &str, error: &CallbackFailure) -> Result<(), CallbackFailure> {
    struct Lease(native_thread_client::UncaughtFailure);
    impl Drop for Lease { fn drop(&mut self) { unsafe {
        (self.0.error.destroy.expect("original exception lease"))(self.0.error.payload); } } }
    let Some(lease) = error.uncaught().map(Lease) else { return Err(error.clone()); };
    log_readout(message, lease.0.readout)
}
fn log_readout(message: &str, readout: native_throwable_print_abi::BorrowedException)
    -> Result<(), CallbackFailure> {
    let result = unsafe { resource_log::write_exception_utf16(resource_log::MAIN, 6,
        &TAG.to_utf16_vec(), &message.to_utf16_vec(), readout) }
        .map(|_| ());
    #[cfg(target_os = "android")]
    { result.map_err(resource_log::LogPrintFailure::into_callback_failure) }
    #[cfg(not(target_os = "android"))]
    { result.map_err(|error| CallbackFailure::new(native_log_wtf::LogPrintFailure::from(error))) }
}
