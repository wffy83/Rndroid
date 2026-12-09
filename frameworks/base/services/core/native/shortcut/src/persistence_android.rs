// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android Shortcut persistence uses the original shared FileInputStream/Xml
//! cursor. Constructors run at their start tag, not after collecting a file.
#[cfg(target_os = "android")]
use native_framework::native_core_oj::native_file_input_stream as file_stream;
#[cfg(not(target_os = "android"))]
use native_file_input_stream_client as file_stream;
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_framework::{native_log_output as log, native_xml::{self as xml, Element, Event, ResolvedReader}};
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk as throwable;
use native_core_oj::native_file_input_stream::FileInputStream;
use crate::native_pm_resilient_file::finish_resource;

struct ReadFailure { cause: CallbackFailure, checked_format: bool, file_not_found: bool }
type ReadResult<T> = Result<T, ReadFailure>;
impl From<ShortcutError> for ReadFailure {
    fn from(error: ShortcutError) -> Self { Self { cause: error.into_callback_failure(), checked_format: false, file_not_found: false } }
}
impl From<CallbackFailure> for ReadFailure {
    fn from(cause: CallbackFailure) -> Self { Self { cause, checked_format: false, file_not_found: false } }
}
impl From<crate::native_pm_resilient_file::ReadOpenError> for ReadFailure {
    fn from(error: crate::native_pm_resilient_file::ReadOpenError) -> Self {
        Self { cause: error.cause, file_not_found: error.file_not_found, checked_format: false }
    }
}
impl From<io::Error> for ReadFailure {
    fn from(error: io::Error) -> Self {
        let error = match xml::into_uncaught(error) {
            Ok(original) => return unsafe { CallbackFailure::from_uncaught(original) }.into(),
            Err(error) => error,
        };
        ShortcutError::from(error).into()
    }
}
impl ReadFailure {
    fn is_exception(&self) -> bool { self.checked_format || self.file_not_found || throwable::is_exception(&self.cause) }
    fn is_io(&self) -> bool { throwable::has_catch_membership(&self.cause, throwable::CatchMembership::IOException) }
    fn is_xml(&self) -> bool { throwable::has_catch_membership(&self.cause, throwable::CatchMembership::XmlPullParser) }
}
fn input_failure(cause: file_stream::Error) -> CallbackFailure {
    match cause.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(cause) => CallbackFailure::new(cause),
    }
}
fn quiet_close(stream: &FileInputStream) -> Result<(), CallbackFailure> {
    match stream.close().map_err(input_failure) {
        Err(cause) if throwable::is_exception(&cause) && !throwable::borrowed_readout(&cause)
            .map_or(false, |readout| readout.operations.runtime_exception) => Ok(()),
        result => result,
    }
}
fn log_message(priority: i32, message: &[u16]) -> Result<(), CallbackFailure> {
    let method = if priority == 5 { log::warning_nullable } else { log::error_nullable };
    method(log::SYSTEM, Some(&"ShortcutService".to_utf16_vec()), Some(message)).map(|_| ())
}
fn log_failure(message: &[u16], cause: &CallbackFailure) -> Result<(), CallbackFailure> {
    let readout = throwable::borrowed_readout(cause).ok_or_else(|| cause.clone())?;
    unsafe { log::write_exception_utf16(log::SYSTEM, 6,
        &"ShortcutService".to_utf16_vec(), message, readout) }
        .map(|_| ()).map_err(log::LogPrintFailure::into_callback_failure)
}
fn invalid_tag(element: &Element) -> ReadFailure {
    throwable::io_message(Some(&format!("Invalid tag '{}' found at depth {}", element.name, element.depth)
        .to_utf16_vec())).into()
}
fn warn_tag(element: &Element) -> ReadResult<()> {
    log_message(5, &format!("Invalid tag '{}' found at depth {}", element.name, element.depth)
        .to_utf16_vec()).map_err(Into::into)
}
fn long(element: &Element, name: &str, default: i64) -> ReadResult<i64> {
    let Some(text) = element.utf16(name).filter(|text| !text.is_empty()) else { return Ok(default); };
    match native_core_oj::native_long_sdk_owner::parse_long(Some(&text)) {
        Ok(value) => Ok(value),
        Err(cause) if throwable::has_catch_membership(&cause, throwable::CatchMembership::NumberFormat) => {
            let mut message = "Error parsing long ".to_utf16_vec();
            message.extend_from_slice(&text); log_message(6, &message)?; Ok(default)
        },
        Err(cause) => Err(cause.into()),
    }
}
fn node(element: Element) -> Node {
    Node { name: element.name, attributes: element.attributes.into_iter()
        .map(|attribute| (attribute.name, attribute.value)).collect(), children: Vec::new() }
}
fn package_info(parser: &mut ResolvedReader, start: Element) -> ReadResult<ShortcutPackageInfo> {
    let version = long(&start, "version", -1)?;
    let update = long(&start, "last_udpate_time", 0)?;
    let shadow = long(&start, "shadow", 0)? == 1;
    let backup_version = long(&start, "bk_src_version", -1)?;
    let _backup_allowed = long(&start, "allow-backup", 1)? == 1;
    let backup_allowed = long(&start, "bk_src_backup-allowed", 1)? == 1;
    loop { match parser.next_event()? {
        Event::Start(child) if child.depth == start.depth + 1 && child.name == "signature" => {
            // This is an original java.util.Base64 String decoder, not ABX's
            // byte/hex projection. No unproven hash is silently discarded.
            return Err(ShortcutError::Dependency("NativeBoundary: selected Shortcut signature Base64 decoder is not paired".into()).into());
        },
        Event::Start(child) => warn_tag(&child)?,
        Event::End { depth, .. } if depth <= start.depth => break,
        Event::EndDocument => break,
        _ => {},
    } }
    Ok(ShortcutPackageInfo { version_code: version, last_update_time: update, shadow,
        signatures: Vec::new(), backup_source_version_code: backup_version,
        backup_source_backup_allowed: backup_allowed, backup_allowed: false,
        backup_allowed_initialized: false })
}
fn parsed_intent(value: Option<&[u16]>) -> ReadResult<Option<crate::native_shortcut_state::ShortcutIntent>> {
    let Some(value) = value.filter(|value| !value.is_empty()) else { return Ok(None); };
    match crate::native_shortcut_state::ShortcutIntent::from_uri(value) {
        Ok(intent) => Ok(Some(intent)),
        Err(cause) if throwable::has_catch_membership(&cause, throwable::CatchMembership::UriSyntax) => {
            log_failure(&"Error parsing intent".to_utf16_vec(), &cause)?;
            Ok(None)
        },
        Err(cause) => Err(cause.into()),
    }
}
fn intent(parser: &mut ResolvedReader, start: Element) -> ReadResult<crate::native_shortcut_state::ShortcutIntent> {
    let value = start.utf16("intent-base");
    let result = match parsed_intent(value.as_deref())? { Some(intent) => intent, None => crate::native_shortcut_state::ShortcutIntent::view() };
    loop { match parser.next_event()? {
        Event::Start(child) if child.name == "extras" => return Err(ShortcutError::Dependency(
            "NativeBoundary: selected Shortcut PersistableBundle restore is not paired".into()).into()),
        Event::Start(child) => return Err(invalid_tag(&child)),
        Event::End { depth, .. } if depth <= start.depth => break,
        Event::EndDocument => break,
        _ => {},
    } }
    Ok(result)
}
fn shortcut(parser: &mut ResolvedReader, start: Element, package: &str, user: u32) -> ReadResult<ShortcutInfo> {
    // Attribute getters are evaluated before the original child loop. In
    // particular a later malformed suffix cannot erase earlier NumberFormat
    // logs or canonical Intent construction/URISyntax catch.
    let mut values = Vec::new();
    for name in ["titleid", "textid", "dmessageid", "disabled-reason"] {
        values.push((name, long(&start, name, 0)?));
    }
    let legacy = start.utf16("intent");
    let legacy = parsed_intent(legacy.as_deref())?;
    for name in ["rank", "timestamp", "flags", "icon-res"] {
        values.push((name, long(&start, name, 0)?));
    }
    let depth = start.depth;
    let mut value = node(start);
    value.attributes.remove("intent");
    for (name, number) in values { value.attributes.insert(name.into(), AttributeValue::Long(number)); }
    let mut intents = Vec::new();
    loop { match parser.next_event()? {
        Event::Start(child) => match child.name.as_str() {
            "intent" => intents.push(intent(parser, child)?),
            "categories" => {}, // XmlUtils' nested string-array is the next pull event.
            "string-array" if child.string("name").as_deref() == Some("categories") => {
                return Err(ShortcutError::Dependency("NativeBoundary: selected Shortcut XmlUtils string-array restore is not paired".into()).into());
            },
            "extras" | "intent-extras" | "map" | "person" => return Err(ShortcutError::Dependency(
                "NativeBoundary: selected Shortcut persisted Bundle/Person/capability restore is not paired".into()).into()),
            _ => return Err(invalid_tag(&child)),
        },
        Event::End { depth: end, .. } if end <= depth => break,
        Event::EndDocument => break,
        _ => {},
    } }
    if let Some(legacy) = legacy { intents.clear(); intents.push(legacy); }
    if string(&value, "id").is_none() {
        return Err(ShortcutError::Dependency("NativeBoundary: nullable persisted ShortcutInfo id is not paired".into()).into());
    }
    let mut info = parse_shortcut(&value, package, user, false)?;
    // Original ShortcutInfo constructor clones the parsed mIntents array and
    // each Intent; it does not retain a parser-local Intent as the new field.
    let copied=intents.iter().map(|intent|intent.copy_original()).collect::<Result<_,_>>()?;
    info.replace_intents(copied);
    Ok(info)
}
fn package(parser: &mut ResolvedReader, start: Element, user: u32,
    new_package: &mut dyn FnMut(&str, u32) -> Result<ShortcutPackage, ShortcutError>) -> ReadResult<ShortcutPackageObject> {
    let name = start.string("name").ok_or_else(|| ReadFailure::from(throwable::null_pointer_failure()))?;
    let package = ShortcutPackageObject::new(new_package(&name, user)?);
    let _monitor = package.monitor().enter();
    let value = long(&start, "schema-version", 0)? == 3;
    package.fields().app_search_schema_up_to_date = value;
    let value = long(&start, "call-count", 0)? as i32 as u32;
    package.fields().api_call_count = value;
    let value = long(&start, "last-reset", 0)?;
    package.fields().last_reset_time = value;
    loop {
        match parser.next_event()? {
            Event::Start(child) if child.depth == start.depth + 1 => {
                match child.name.as_str() {
                    "package-info" => {
                        let value = package_info(parser, child)?;
                        package.fields().package_info = value;
                    },
                    "shortcut" => {
                        match shortcut(parser, child, &name, user) {
                            Ok(info) => { package.fields().shortcuts.insert(info.id(), info); },
                            Err(error) => {
                                if error.is_io() || !error.is_exception() { return Err(error); }
                                log_failure(&"Failed parsing shortcut.".to_utf16_vec(), &error.cause)?;
                            },
                        }
                    },
                    "share-target" => {
                        return Err(ShortcutError::Dependency(
                            "NativeBoundary: selected Shortcut ShareTargetInfo restore is not paired".into()).into());
                    },
                    _ => warn_tag(&child)?,
                }
            },
            Event::Start(child) => warn_tag(&child)?,
            Event::End { depth, .. } if depth <= start.depth => break,
            Event::EndDocument => break,
            _ => {},
        }
    }
    drop(_monitor);
    Ok(package)
}
fn launcher(parser: &mut ResolvedReader, start: Element, owner: u32) -> ReadResult<ShortcutLauncher> {
    let name = start.string("package-name").ok_or_else(|| ReadFailure::from(throwable::null_pointer_failure()))?;
    let user = long(&start, "launcher-user", owner as i32 as i64)? as i32 as u32;
    let mut launcher = ShortcutLauncher::new(name, user, owner);
    let mut pins = None;
    loop {
        match parser.next_event()? {
            Event::Start(child) => {
                if child.depth == start.depth + 1 {
                    match child.name.as_str() {
                        "package-info" => { launcher.package_info = package_info(parser, child)?; continue; },
                        "package" => {
                            let name = child.string("package-name").ok_or_else(|| ReadFailure::from(throwable::null_pointer_failure()))?;
                            let user = long(&child, "package-user", owner as i32 as i64)? as i32 as u32;
                            let key = (user, name);
                            launcher.pinned_shortcuts.insert(key.clone(), BTreeSet::new()); pins = Some(key); continue;
                        },
                        _ => {},
                    }
                }
                if child.depth == start.depth + 2 && child.name == "pin" {
                    if let Some(key) = &pins {
                        let id = child.string("value").ok_or_else(|| ReadFailure::from(ShortcutError::Dependency(
                            "NativeBoundary: nullable persisted Shortcut pin value is not paired".into())))?;
                        launcher.pinned_shortcuts.get_mut(key).expect("same pins").insert(id);
                    } else { log_message(5, &"pin in invalid place".to_utf16_vec())?; }
                    continue;
                }
                warn_tag(&child)?;
            },
            Event::End { depth, .. } if depth <= start.depth => break,
            Event::EndDocument => break,
            _ => {},
        }
    }
    Ok(launcher)
}
fn user_contents(paths: &ShortcutPaths, parser: &mut ResolvedReader, start: Element,
    new_user: &mut dyn FnMut() -> Result<ShortcutUser, ShortcutError>,
    new_package: &mut dyn FnMut(&str, u32) -> Result<ShortcutPackage, ShortcutError>,
    embedded: &mut dyn FnMut() -> Result<(), ShortcutError>, clock: &dyn Fn() -> i64) -> ReadResult<ShortcutUser> {
    // The constructor itself is outside ShortcutUser's catch(RuntimeException).
    let mut user = new_user()?;
    let result = (|| -> ReadResult<bool> {
        user.known_locales = start.string("locales");
        let scan = long(&start, "last-app-scan-time2", 0)?;
        let now = clock(); user.last_app_scan_time = if scan < now { scan } else { 0 };
        user.last_app_scan_os_fingerprint = start.string("last-app-scan-fp");
        user.restore_from_os_fingerprint = start.string("restore-from-fp");
        let mut read_items = false;
        loop {
            match parser.next_event()? {
                Event::Start(child) if child.depth == start.depth + 1 => {
                    match child.name.as_str() {
                        "package" => { let package = package(parser, child, user.user_id, new_package)?;
                            let name = package.fields().package_name.clone(); user.packages.insert(name, package); read_items = true; },
                        "launcher-pins" => { let launcher = launcher(parser, child, user.user_id)?;
                            user.launchers.insert((launcher.package_user_id, launcher.package_name.clone()), launcher); read_items = true; },
                        _ => warn_tag(&child)?,
                    }
                },
                Event::Start(child) => warn_tag(&child)?,
                Event::End { depth, .. } if depth <= start.depth => return Ok(read_items),
                Event::EndDocument => return Ok(read_items),
                _ => {},
            }
        }
    })();
    let read_items = match result {
        Err(error) if throwable::borrowed_readout(&error.cause).map_or(false, |readout| readout.operations.runtime_exception) => {
            let Some(cause) = throwable::retained_cause(&error.cause) else { return Err(error); };
            let result = unsafe { native_core_oj::native_throwable_sdk_owner::exception_declared_message_cause(
                "com.android.server.pm.ShortcutService$InvalidFileFormatException",
                Some(&"Unable to parse file".to_utf16_vec()), cause) };
            // Only a successful original checked wrapper is caught as that Exception.
            let success = result.failure.is_null();
            return Err(ReadFailure { cause: unsafe { throwable::constructor_failure(result) }, checked_format: success, file_not_found: false });
        },
        result => result?,
    };
    if read_items { embedded()?; }
    else {
        for path in xml_files(&paths.user_directory(user.user_id).join("packages"))? {
            if let Some(package) = read_item(&path, |parser, root| package(parser, root, user.user_id, new_package), "package")? {
                let name = package.fields().package_name.clone(); user.packages.insert(name, package);
            }
        }
        for path in xml_files(&paths.user_directory(user.user_id).join("launchers"))? {
            if let Some(launcher) = read_item(&path, |parser, root| launcher(parser, root, user.user_id), "launcher-pins")? {
                user.launchers.insert((launcher.package_user_id, launcher.package_name.clone()), launcher);
            }
        }
    }
    Ok(user)
}
fn read_item<T>(path: &Path, mut read: impl FnMut(&mut ResolvedReader, Element) -> ReadResult<T>, tag: &str)
    -> ReadResult<Option<T>> {
    let scoped = match open_atomic_read(path) {
        Ok(input) => input,
        Err(cause) if native_atomic_file::is_file_not_found(&cause) => return Ok(None),
        Err(cause) => return Err(cause.into()),
    };
    // ScopedInput is the AtomicFile API's close obligation; transfer its same
    // FileInputStream rather than adding a second Drop close around finally.
    let scoped = std::mem::ManuallyDrop::new(scoped);
    let stream = unsafe { std::ptr::read(&scoped.0) };
    let result = (|| -> ReadResult<Option<T>> {
        let mut parser = ResolvedReader::resolve_pull_parser(&stream)?;
        let mut result = None;
        loop { match parser.next_event()? {
            Event::Start(root) if root.depth == 1 && root.name == tag => result = Some(read(&mut parser, root)?),
            Event::Start(root) => return Err(invalid_tag(&root)),
            Event::EndDocument => return Ok(result),
            _ => {},
        } }
    })();
    let result = match result {
        Err(cause) if cause.is_io() || cause.is_xml() => {
            let mut message = "Failed to read file ".to_utf16_vec();
            message.extend(path.to_string_lossy().encode_utf16());
            match log_failure(&message, &cause.cause) { Ok(()) => Ok(None), Err(cause) => Err(cause.into()) }
        },
        result => result,
    };
    // Original finally closeQuietly may replace an escaping exception; it is
    // not try-with-resources suppression at this particular call site.
    quiet_close(&stream)?;
    result
}

impl ShortcutPaths {
    pub(in crate::native_shortcut_state) fn save_package_reported(&self, path: &Path, package: &ShortcutPackage,
        report: &mut dyn FnMut(&str, &Path, CallbackFailure) -> Result<(), ShortcutError>,
        protect: &mut dyn FnMut() -> Result<(), ShortcutError>) -> Result<(), ShortcutError> {
        save_item(path, |output| write_package(output, package, false), report, protect)
    }
    pub(in crate::native_shortcut_state) fn save_launcher_reported(&self, path: &Path, launcher: &ShortcutLauncher,
        report: &mut dyn FnMut(&str, &Path, CallbackFailure) -> Result<(), ShortcutError>,
        protect: &mut dyn FnMut() -> Result<(), ShortcutError>) -> Result<(), ShortcutError> {
        save_item(path, |output| write_launcher(output, launcher, false).map_err(Into::into), report, protect)
    }
    pub(super) fn load_user_native(&self, user: u32,
        new_user: &mut dyn FnMut() -> Result<ShortcutUser, ShortcutError>,
        new_package: &mut dyn FnMut(&str, u32) -> Result<ShortcutPackage, ShortcutError>,
        embedded: &mut dyn FnMut() -> Result<(), ShortcutError>, clock: &dyn Fn() -> i64)
        -> Result<(Option<ShortcutUser>, Vec<ShortcutStoreDiagnostic>), ShortcutError> {
        fn load(paths: &ShortcutPaths, user: u32, new_user: &mut dyn FnMut() -> Result<ShortcutUser, ShortcutError>,
            new_package: &mut dyn FnMut(&str, u32) -> Result<ShortcutPackage, ShortcutError>,
            embedded: &mut dyn FnMut() -> Result<(), ShortcutError>, clock: &dyn Fn() -> i64)
            -> Result<Option<ShortcutUser>, CallbackFailure> {
            let mut file = paths.stream_file(Some(user)).map_err(ShortcutError::into_callback_failure)?;
            let mut input = None;
            let result = (|| -> ReadResult<Option<ShortcutUser>> {
                input = file.open_read()?;
                let Some(input) = &input else { return Ok(None); };
                let mut parser = ResolvedReader::resolve_pull_parser(input)?;
                let mut result = None;
                loop { match parser.next_event()? {
                    Event::Start(root) if root.depth == 1 && root.name == "user" =>
                        result = Some(user_contents(paths, &mut parser, root, new_user, new_package, embedded, clock)?),
                    Event::Start(root) => return Err(invalid_tag(&root)),
                    Event::EndDocument => return Ok(result),
                    _ => {},
                } }
            })();
            let result = (|| { match result {
                Err(cause) if cause.is_exception() => {
                    file.fail_read(input.as_ref())?;
                    load(paths, user, new_user, new_package, embedded, clock)
                },
                result => result.map_err(|cause| cause.cause),
            } })();
            finish_resource(result, file.close())
        }
        load(self, user, new_user, new_package, embedded, clock)
            .map(|user| (user, Vec::new())).map_err(ShortcutError::Original)
    }

    /// Returns false only for the original invalid-root early return, which
    /// skips getLastResetTimeLocked. Assignment is visible at each parsed tag.
    pub(in crate::native_shortcut_state) fn load_global_native(&self, assign: &mut dyn FnMut(i64)) -> Result<bool, ShortcutError> {
        fn load(paths: &ShortcutPaths, assign: &mut dyn FnMut(i64)) -> Result<bool, CallbackFailure> {
            assign(0);
            let mut file = paths.stream_file(None).map_err(ShortcutError::into_callback_failure)?;
            let mut input = None;
            let result = (|| -> ReadResult<bool> {
                input = file.open_read()?;
                let Some(input) = &input else {
                    let path = file.base_file().as_utf16();
                    let original = unsafe { native_core_oj::native_throwable_sdk_owner::native_file_not_found_exception_sdk_new_message(
                        path.as_ptr(), path.len()) };
                    if !original.failure.is_null() {
                        return Err(unsafe { throwable::constructor_failure(original) }.into());
                    }
                    // Construct and catch the original FNF; releasing it does not
                    // hide a failure of that constructor (including original OOM).
                    drop(unsafe { throwable::constructor_failure(original) });
                    return Ok(true);
                };
                let mut parser = ResolvedReader::resolve_pull_parser(input)?;
                loop { match parser.next_event()? {
                    Event::Start(root) if root.depth == 1 => {
                        if root.name != "root" {
                            log_message(6, &format!("Invalid root tag: {}", root.name).to_utf16_vec())?;
                            return Ok(false);
                        }
                    },
                    Event::Start(element) if element.name == "last_reset_time" => assign(long(&element, "value", 0)?),
                    Event::Start(element) => log_message(6, &format!("Invalid tag: {}", element.name).to_utf16_vec())?,
                    Event::EndDocument => return Ok(true),
                    _ => {},
                } }
            })();
            let result = (|| { match result {
                Err(cause) if cause.file_not_found => Ok(true),
                Err(cause) if cause.is_io() || cause.is_xml() => {
                    file.fail_read(input.as_ref())?;
                    load(paths, assign)
                },
                result => result.map_err(|cause| cause.cause),
            } })();
            finish_resource(result, file.close())
        }
        load(self, assign).map_err(ShortcutError::Original)
    }
}

fn save_item(path: &Path,
    write: impl FnOnce(&mut native_atomic_file::ScopedOutput) -> WriteResult<()>,
    report: &mut dyn FnMut(&str, &Path, CallbackFailure) -> Result<(), ShortcutError>,
    protect: &mut dyn FnMut() -> Result<(), ShortcutError>) -> Result<(), ShortcutError> {
    let base = FilePath::from_native_path(path)?;
    let parent = base.parent_file().map_err(|cause| ShortcutError::from(
        native_file_path_client::OperationError::from(cause).into_io()))?
        .ok_or_else(|| ShortcutError::Original(throwable::null_pointer_failure()))?;
    let _ = parent.mkdirs().map_err(|cause| ShortcutError::from(cause.into_io()))?;
    let mut file = native_atomic_file::AtomicFile::with_logger(base, None)
        .map_err(ShortcutError::from)?;
    let mut output = None;
    let result = (|| -> Result<(), ShortcutError> {
        output = Some(std::mem::ManuallyDrop::new(file.start_write(0)?));
        let stream = output.as_mut().expect("assigned original output");
        write(stream).map_err(ShortcutWriteError::into_shortcut)?;
        stream.flush()?;
        file.finish_write(Some(&**stream))?;
        match protect() {
            Err(ShortcutError::Original(cause)) if throwable::has_catch_membership(&cause,
                throwable::CatchMembership::IOException) => report("Failed to verity-protect ", path, cause)?,
            result => result?,
        }
        Ok(())
    })();
    let result = match result {
        Err(ShortcutError::Original(cause)) if throwable::has_catch_membership(&cause, throwable::CatchMembership::IOException)
            || throwable::has_catch_membership(&cause, throwable::CatchMembership::XmlPullParser) => (|| {
                // Original logging precedes failWrite. A throwing logger must
                // not run cleanup that the original catch never reached.
                report("Failed to write to file ", path, cause)?;
                file.fail_write(output.as_deref())?;
                Ok(())
            })(),
        result => result,
    };
    if let Some(output) = output {
        // The original method has no finally close. AtomicFile's explicit
        // finish/fail owns close; only retire the same FOS reference here.
        drop(unsafe { std::ptr::read(&output.0) });
    }
    result
}

#[cfg(native_services_image)]
use native_framework::native_atomic_file;
