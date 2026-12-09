// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AdditionalSubtypeUtils's real per-user restore, on the constructor-selected AtomicFile.

#[cfg(target_os = "android")]
use native_framework::native_core_oj::native_file_input_stream as file_stream;
#[cfg(not(target_os = "android"))]
use native_file_input_stream_client as file_stream;
#[cfg(native_services_image)]
use native_framework::native_core_oj::native_file_output_stream as file_output;
#[cfg(not(native_services_image))]
use native_file_output_stream_client as file_output;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::input_method::{AdditionalSubtypeMap, MethodMap, boundary};
#[cfg(target_os = "android")]
use native_framework::{native_atomic_file, native_environment_root, native_handler_runtime,
    native_input_method_subtype, native_log_output, native_log_wtf, native_xml};
use native_atomic_file::AtomicFile;
use native_file_path_client::{FilePath, OperationError};
use native_handler_runtime::CallbackFailure;
use native_input_method_subtype::InputMethodSubtypeBuilder;
use native_throwable_print_abi::{BorrowedException, FormatCode};
use native_xml::{Element, Event, ResolvedReader};
use std::{ffi::c_void, io, sync::{Arc, Mutex}};

const TAG: &str = "AdditionalSubtypeUtils";

fn child(parent: FilePath, name: &str) -> Result<FilePath, CallbackFailure> {
    parent.child(Some(&name.to_utf16_vec()))
        .map_err(|error| file_failure(OperationError::from(error).into_io()).failure)
}
fn subtype_directory(user: i32) -> Result<FilePath, CallbackFailure> {
    let system = native_environment_root::data_system_directory()
        .map_err(CallbackFailure::new)?;
    let directory = if user == 0 { system } else {
        // Environment.getUserSystemDirectory: data/system/users/<user>, signed ID preserved.
        child(child(system, "users")?, &user.to_string())?
    };
    child(directory, "inputmethod")
}
fn subtype_file_in(directory: FilePath) -> Result<AtomicFile, CallbackFailure> {
    let base = child(directory, "subtypes.xml")?;
    AtomicFile::with_commit_tag(base, "input-subtypes".to_owned())
        .map_err(|error| file_failure(error).failure)
}
fn subtype_file(user: i32) -> Result<AtomicFile, CallbackFailure> {
    subtype_file_in(subtype_directory(user)?)
}

/// AdditionalSubtypeUtils.save. The caller already holds ImfLock and has committed the
/// same map mutation; failures here do not restore the previous subtype list.
pub(super) fn save(map: &AdditionalSubtypeMap, methods: &Arc<Mutex<MethodMap>>, user: i32)
    -> Result<(), CallbackFailure> {
    let directory = subtype_directory(user)?;
    if map.is_empty() {
        if !directory.exists().map_err(|e| file_failure(e.into()).failure)? { return Ok(()); }
        let file = subtype_file_in(directory.clone())?;
        if file.exists().map_err(|e| file_failure(e.into()).failure)? {
            file.delete().map_err(|e| file_failure(e).failure)?;
        }
        // FileUtils.listFilesOrEmpty evaluates File.listFiles, including its child objects.
        let files = directory.list_files().map_err(|e| file_failure(e.into()).failure)?;
        if files.as_ref().map_or(true, Vec::is_empty)
            && !directory.delete().map_err(|e| file_failure(e.into()).failure)? {
            log_path(6, "Failed to delete the empty parent directory ", &directory);
        }
        return Ok(());
    }
    if !directory.exists().map_err(|e| file_failure(e.into()).failure)?
        && !directory.mkdirs().map_err(|e| file_failure(e.into_io()).failure)? {
        log_path(6, "Failed to create a parent directory ", &directory);
        return Ok(());
    }
    save_to_file(map, methods, &mut subtype_file_in(directory)?)
}
fn log_path(level: i32, prefix: &str, path: &FilePath) {
    let mut text: Vec<_> = prefix.to_utf16_vec();
    text.extend_from_slice(path.as_utf16());
    native_framework::native_log_println::println_buffer(native_log_output::SYSTEM, level,
        &TAG.to_utf16_vec(), &text);
}
fn save_to_file(map: &AdditionalSubtypeMap, methods: &Arc<Mutex<MethodMap>>, file: &mut AtomicFile)
    -> Result<(), CallbackFailure> {
    let has_methods = !methods.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
        .entries().is_empty();
    let mut output = None;
    let written = (|| -> Result<(), RestoreFailure> {
        output = Some(file.start_write(0).map_err(file_failure)?);
        let stream = output.as_mut().expect("same successful AtomicFile.startWrite");
        let mut serializer = native_xml::serializer::ResolvedSerializer::new(stream)
            .map_err(serializer_failure)?;
        serializer.start_document().map_err(serializer_failure)?;
        serializer.start_tag("subtypes").map_err(serializer_failure)?;
        // Original ArrayMap key iterator fixes its size, then reads each current key/list.
        // No whole-map snapshot or long field mutex spans the serializer's callbacks.
        let count = map.len();
        for index in 0..count {
            let id = map.key_at(index).map_err(uncaught)?;
            if has_methods && methods.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&id).is_none() {
                native_log_output::warning_record(native_log_output::SYSTEM, TAG,
                    &format!("IME uninstalled or not valid.: {id}"));
                continue;
            }
            let Some(list) = map.get(&id) else {
                native_log_output::error_record(native_log_output::SYSTEM, TAG,
                    &format!("Null subtype list for IME {id}"));
                continue;
            };
            serializer.start_tag("imi").map_err(serializer_failure)?;
            serializer.attribute("id", &id).map_err(serializer_failure)?;
            for subtype in list.iter() {
                serializer.start_tag("subtype").map_err(serializer_failure)?;
                let subtype = subtype.as_ref()
                    .ok_or_else(|| uncaught(native_throwable_sdk::null_pointer_failure()))?;
                let value = subtype.values();
                if value.subtype_id != 0 {
                    serializer.attribute_int("subtypeId", value.subtype_id).map_err(serializer_failure)?;
                }
                serializer.attribute_int("icon", value.icon_resource_id).map_err(serializer_failure)?;
                serializer.attribute_int("label", value.name_resource_id).map_err(serializer_failure)?;
                serializer.attribute_utf16("nameOverride", value.name_override).map_err(serializer_failure)?;
                if !value.physical_keyboard_language_tag.is_empty() {
                    serializer.attribute_utf16("pkLanguageTag", value.physical_keyboard_language_tag)
                        .map_err(serializer_failure)?;
                }
                serializer.attribute_utf16("pkLayoutType", value.physical_keyboard_layout_type)
                    .map_err(serializer_failure)?;
                for (name, value) in [("imeSubtypeLocale", subtype.nullable_locale()),
                    ("languageTag", Some(value.language_tag)), ("imeSubtypeMode", subtype.nullable_mode()),
                    ("imeSubtypeExtraValue", subtype.nullable_extra_value())] {
                    serializer.attribute_optional_utf16(name, value).map_err(serializer_failure)?;
                }
                serializer.attribute_int("isAuxiliary", i32::from(value.auxiliary)).map_err(serializer_failure)?;
                serializer.attribute_int("isAsciiCapable", i32::from(value.ascii_capable)).map_err(serializer_failure)?;
                serializer.end_tag("subtype").map_err(serializer_failure)?;
            }
            serializer.end_tag("imi").map_err(serializer_failure)?;
        }
        serializer.end_tag("subtypes").map_err(serializer_failure)?;
        serializer.end_document().map_err(serializer_failure)?;
        drop(serializer);
        file.finish_write(output.as_ref()).map_err(file_failure)
    })();
    // This is catch(IOException), then finally closeQuietly. No failWrite on unchecked
    // serialization failures. A failure in catch itself still passes through this finally.
    let completed = match written {
        Ok(()) => Ok(()),
        Err(error) if error.caught => (|| {
            log_failure("Error writing subtypes", &error.failure)?;
            if let Some(stream) = output.as_ref() { file.fail_write(Some(stream)).map_err(|e| file_failure(e).failure)?; }
            Ok(())
        })(),
        Err(error) => Err(error.failure),
    };
    if let Some(stream) = output.as_ref() {
        if let Err(error) = stream.close() {
            if !error.is_io() { return Err(file_failure(error.into_io()).failure); }
        }
    }
    completed
}
fn uncaught(failure: CallbackFailure) -> RestoreFailure { RestoreFailure { failure, caught: false } }
fn serializer_failure(error: Box<dyn std::error::Error + Send + Sync>) -> RestoreFailure {
    match native_xml::serializer::original_failure(error) {
        native_xml::serializer::OriginalFailure::Io(error) => file_failure(error),
        native_xml::serializer::OriginalFailure::Throwable { failure, io } =>
            RestoreFailure { failure, caught: io },
        native_xml::serializer::OriginalFailure::Native(error) =>
            uncaught(CallbackFailure::from_boxed(error)),
    }
}

/// Original clear occurs before path construction, exists, recovery or open. Caller supplies
/// the same mAdditionalSubtypeMap and holds its original ImfLock for this user.
pub(super) fn load(map: &mut AdditionalSubtypeMap, user: i32) -> Result<(), CallbackFailure> {
    map.clear();
    let file = subtype_file(user)?;
    if file.exists().map_err(|error| file_failure(error.into()).failure)? {
        load_from_file(map, &file)?;
    }
    Ok(())
}

struct RestoreFailure { failure: CallbackFailure, caught: bool }

fn load_from_file(map: &mut AdditionalSubtypeMap, file: &AtomicFile) -> Result<(), CallbackFailure> {
    let input = match file.open_read() {
        Ok(input) => input,
        Err(error) => return finish(file_failure(error)),
    };
    // The parser retains the same FIS while alive. Its Drop does not perform this original
    // try-with-resources close; we close explicitly on success and every failure below.
    let parsed = (|| {
        let mut parser = ResolvedReader::resolve_pull_parser(&input.0)
            .map_err(file_failure)?.with_utf16_attributes();
        parse(map, &mut parser)
    })();
    let closed = input.close().map_err(|error| file_failure(error.into_io()));
    let result = match (parsed, closed) {
        (Ok(()), Ok(())) => return Ok(()),
        (Err(primary), Ok(())) => primary,
        (Ok(()), Err(close)) => close,
        (Err(primary), Err(close)) => {
            let readout = native_throwable_sdk::borrowed_readout(&primary.failure)
                .ok_or_else(|| boundary("AdditionalSubtype primary Throwable readout is unavailable"))?;
            let cause = native_throwable_sdk::retained_cause(&close.failure)
                .ok_or_else(|| boundary("AdditionalSubtype close Throwable readout is unavailable"))?;
            unsafe { native_throwable_sdk::add_suppressed(readout, cause) }?;
            primary
        },
    };
    finish(result)
}

fn parse(map: &mut AdditionalSubtypeMap, parser: &mut ResolvedReader) -> Result<(), RestoreFailure> {
    let depth = loop {
        match parser.next_event().map_err(file_failure)? {
            Event::Start(element) if element.name == "subtypes" => break element.depth,
            Event::Start(_) | Event::EndDocument => return Err(parser_failure("Xml doesn't start with subtypes")),
            _ => {},
        }
    };
    let mut current_id = None::<String>;
    let mut has_list = false;
    loop {
        let element = match parser.next_event().map_err(file_failure)? {
            Event::End { depth: end, .. } if end <= depth => return Ok(()),
            Event::EndDocument => return Ok(()),
            Event::Start(element) => element,
            _ => continue,
        };
        match element.name.as_str() {
            "imi" => {
                // Invalid current ID does not clear the previous temporary list, as in Java.
                current_id = element.string("id");
                let Some(id) = current_id.as_ref().filter(|id| !id.is_empty()) else {
                    native_log_output::warning_record(native_log_output::SYSTEM, TAG,
                        "Invalid imi id found in subtypes.xml");
                    continue;
                };
                map.insert(id.clone(), Vec::new());
                has_list = true;
            },
            "subtype" => {
                let Some(id) = current_id.as_ref().filter(|id| !id.is_empty() && has_list) else {
                    native_log_output::warning_record(native_log_output::SYSTEM, TAG,
                        &format!("IME uninstalled or not valid.: {}", current_id.as_deref().unwrap_or("null")));
                    continue;
                };
                let subtype = subtype(&element)?;
                map.append_restored(id, subtype);
            },
            _ => {},
        }
    }
}

fn subtype(element: &Element) -> Result<std::sync::Arc<native_input_method_subtype::InputMethodSubtype>, RestoreFailure> {
    let icon = element.strict_integer_exception("icon").map_err(file_failure)?;
    let label = element.strict_integer_exception("label").map_err(file_failure)?;
    let name = element.utf16("nameOverride");
    let keyboard_tag = element.utf16("pkLanguageTag");
    let keyboard_layout = element.utf16("pkLayoutType");
    let locale = element.utf16("imeSubtypeLocale");
    let language = element.utf16("languageTag");
    let mode = element.utf16("imeSubtypeMode");
    let extra = element.utf16("imeSubtypeExtraValue");
    let one = [u16::from(b'1')];
    let auxiliary = element.utf16("isAuxiliary").as_deref() == Some(&one[..]);
    let ascii = element.utf16("isAsciiCapable").as_deref() == Some(&one[..]);
    let mut builder = InputMethodSubtypeBuilder::new();
    builder.set_name_resource_id(label);
    if keyboard_tag.is_some() {
        // This restoration branch requires original new ULocale→toLanguageTag. It is not
        // the selected subtype-matching addLikelySubtags path and remains explicitly unpaired.
        return Err(RestoreFailure { caught: false, failure: boundary(
            "AdditionalSubtype non-null physical keyboard ULocale hint is not yet paired") });
    }
    builder.set_physical_keyboard_hint(None, keyboard_layout.unwrap_or_default());
    builder.set_icon_resource_id(icon);
    builder.set_locale(locale);
    builder.set_language_tag(language);
    builder.set_mode(mode);
    builder.set_extra_value(extra);
    builder.set_auxiliary(auxiliary);
    builder.set_ascii_capable(ascii);
    let id = element.integer("subtypeId", 0);
    if id != 0 { builder.set_subtype_id(id); }
    if let Some(name) = name { builder.set_name_override(name); }
    Ok(builder.build())
}

fn finish(error: RestoreFailure) -> Result<(), CallbackFailure> {
    if !error.caught { return Err(error.failure); }
    log_failure("Error reading subtypes", &error.failure)
}
fn log_failure(message: &str, failure: &CallbackFailure) -> Result<(), CallbackFailure> {
    // Log only borrows this readout; the original failure stays alive through the call
    // and its error return. Do not retain a separate owned Cause for a borrowed sink.
    let readout = native_throwable_sdk::borrowed_readout(failure)
        .ok_or_else(|| boundary("AdditionalSubtype caught Throwable readout is unavailable"))?;
    unsafe { native_log_output::write_exception_utf16(native_log_output::SYSTEM, 5,
        &TAG.to_utf16_vec(), &message.to_utf16_vec(),
        readout) }.map_err(|error| native_log_wtf::LogPrintFailure::from(error).into_callback_failure())?;
    Ok(())
}

fn file_failure(error: io::Error) -> RestoreFailure {
    let caught = native_xml::file_exception(&error).is_some()
        || error.get_ref().and_then(|source| source.downcast_ref::<file_output::Error>())
            .map_or(false, file_output::Error::is_io)
        || error.get_ref().and_then(|source| source.downcast_ref::<file_stream::Error>())
            .map_or(false, file_stream::Error::is_io)
        || error.get_ref().and_then(|source| source.downcast_ref::<OperationError>())
            .map_or(false, OperationError::is_io);
    let readout = native_xml::exception_readout(&error)
        .or_else(|| native_atomic_file::exception_readout(&error));
    let failure = match readout {
        Some(readout) => unsafe { NativeIoFailure::into_callback(error, readout) },
        None => CallbackFailure::new(error),
    };
    RestoreFailure { failure, caught }
}
fn parser_failure(message: &str) -> RestoreFailure {
    file_failure(native_xml::xml_parser_exception(message))
}

// Only the owning source and its real readout cross the existing Handler failure bridge.
// This SS-resident release never depends on an APP image or on a temporary Rust borrow.
struct NativeIoFailure;
impl NativeIoFailure {
    unsafe fn into_callback(error: io::Error, readout: BorrowedException) -> CallbackFailure {
        use native_thread_abi::{Failure, UncaughtFailure, OutputResult};
        // Original AtomicFile/XML API failure lease; these callbacks add no IMMS operation.
        // API: M:android.util.AtomicFile#openRead(), M:org.xmlpull.v1.XmlPullParser#nextToken()
        unsafe extern "C" fn release(source: *mut c_void) { drop(Box::from_raw(source.cast::<io::Error>())); }
        // API: M:android.util.AtomicFile#openRead(), M:org.xmlpull.v1.XmlPullParser#nextToken()
        unsafe extern "C" fn describe(source: *const c_void, sink: *mut c_void,
            emit: native_throwable_text_abi::Text) {
            let message = (*source.cast::<io::Error>()).to_string();
            emit(sink, message.as_ptr(), message.len());
        }
        // API: M:android.util.AtomicFile#openRead(), M:org.xmlpull.v1.XmlPullParser#nextToken()
        unsafe extern "C" fn print(source: *const c_void, target: *const native_throwable_print_abi::PrintStreamOrWriter) -> OutputResult {
            let error = &*source.cast::<io::Error>();
            match native_xml::exception_readout(error).or_else(|| native_atomic_file::exception_readout(error)) {
                Some(readout) => match readout.operations.print_stack {
                    Some(print) if !readout.context.is_null() => print(readout.context, target),
                    _ => OutputResult::FormatCode(FormatCode::UnsupportedReadout),
                },
                None => OutputResult::FormatCode(FormatCode::UnsupportedReadout),
            }
        }
        CallbackFailure::from_uncaught(UncaughtFailure { error: Failure {
            payload: Box::into_raw(Box::new(error)).cast(), destroy: Some(release), describe: Some(describe),
        }, thread_death: readout.operations.thread_death, print_stack: Some(print), readout })
    }
}
