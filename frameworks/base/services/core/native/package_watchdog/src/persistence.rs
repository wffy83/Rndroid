// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 `/data/system/package-watchdog.xml` AtomicFile persistence.

#[cfg(native_services_image)]
use native_framework::native_long as native_long_client;

#[cfg(target_os = "android")]
use native_framework::android_binary_xml;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::model::{MonitoredPackage, ObserverRecord};
use android_binary_xml::AttributeValue;
#[cfg(test)]
use android_binary_xml::{Event, Reader, Writer};
use native_framework::native_atomic_file::{delete_atomic_file, open_atomic_read, start_atomic_write,
    finish_atomic_write, fail_atomic_write};
use native_framework::native_xml::{Element, Event as PullEvent, ResolvedReader};
use native_framework::native_xml::serializer::ResolvedSerializer;
use std::collections::VecDeque;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
#[cfg(test)]
use xml::writer::{EmitterConfig, XmlEvent as WriterEvent};

#[derive(Debug)]
pub(crate) struct WatchdogStore {
    path: PathBuf,
}

impl WatchdogStore {
    pub(crate) fn for_data_root(data_root: impl AsRef<Path>) -> Self {
        Self {
            path: data_root.as_ref().join("system/package-watchdog.xml"),
        }
    }

    pub(crate) fn load(&self, observers: &mut Vec<ObserverRecord>, diagnostics: &mut Vec<String>)
        -> Result<(), super::PackageWatchdogError> {
        let input = match open_atomic_read(&self.path) {
            Ok(input) => input,
            Err(error) if native_framework::native_atomic_file::is_file_not_found(&error) => return Ok(()),
            Err(error) if !native_framework::native_atomic_file::is_io_error(&error) => return Err(error.into()),
            Err(error) => {
                native_framework::native_log_wtf::wtf(native_framework::native_log_output::SYSTEM, "PackageWatchdog",
                    &format!("Unable to read monitored packages, deleting file: {error}"), None);
                diagnostics.push(format!("Unable to read monitored packages, deleting file: {error}"));
                delete_atomic_file(&self.path)?;
                return Ok(());
            }
        };
        // Borrow the original FIS. The outer finally closes only after catch's delete; each
        // fully read observer is committed before attempting the next element.
        let result = (|| {
            let mut parser = ResolvedReader::from_borrowed_input_stream(&input.0)?;
            read_policy(|| parser.next_event(), observers, diagnostics)
        })();
        if let Err(error) = result {
            if !is_read_io_error(&error) { return Err(error.into()); }
            native_framework::native_log_wtf::wtf(native_framework::native_log_output::SYSTEM, "PackageWatchdog",
                &format!("Unable to read monitored packages, deleting file: {error}"), None);
            diagnostics.push(format!("Unable to read monitored packages, deleting file: {error}"));
            delete_atomic_file(&self.path)?;
        }
        Ok(())
    }

    pub(crate) fn write(&self, observers: &[ObserverRecord], now: impl FnMut() -> i64)
        -> Result<(), super::PackageWatchdogError> {
        let (mut output, _) = match start_atomic_write(&self.path) {
            Ok(output) => output,
            Err(error) if native_framework::native_atomic_file::is_io_error(&error) => {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageWatchdog",
                    &format!("Failed to save monitored packages, restoring backup: {error}"));
                // Original failWrite(null) has no effect.
                return Ok(());
            }
            Err(error) => return Err(error.into()),
        };
        let result = write_resolved(&mut output, observers, now);
        match result {
            Ok(()) => finish_atomic_write(&self.path, &output).map_err(Into::into),
            Err(error) if native_framework::native_xml::serializer::is_io_error(error.as_ref()) => {
                // saveToFile catches only IOException. Keep the original cause available to
                // its logger while failWrite syncs/closes/deletes the .new file.
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageWatchdog",
                    &format!("Failed to save monitored packages, restoring backup: {error}"));
                fail_atomic_write(&self.path, &output)?;
                Ok(())
            }
            Err(error) => Err(error),
        }
    }
}

fn is_read_io_error(error: &io::Error) -> bool {
    native_framework::native_xml::is_sniff_io_error(error).unwrap_or_else(|| native_framework::native_atomic_file::is_io_error(error))
}

fn next_element_within(next: &mut impl FnMut() -> io::Result<PullEvent>, depth: usize)
    -> io::Result<Option<Element>> {
    loop {
        match next()? {
            PullEvent::Start(element) if element.depth == depth + 1 => return Ok(Some(element)),
            PullEvent::End { depth: end, .. } if end == depth => return Ok(None),
            PullEvent::EndDocument => return Ok(None),
            _ => {}
        }
    }
}

fn read_policy(mut next: impl FnMut() -> io::Result<PullEvent>, observers: &mut Vec<ObserverRecord>,
    diagnostics: &mut Vec<String>) -> io::Result<()> {
    let root = loop {
        match next()? {
            PullEvent::Start(element) => break element,
            PullEvent::EndDocument => return Err(io::Error::new(io::ErrorKind::InvalidData, "No start tag found")),
            _ => {}
        }
    };
    if root.name != "package-watchdog" {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "Unexpected package-watchdog start tag"));
    }
    // loadFromFile never reads the root's version attribute.
    while let Some(start) = next_element_within(&mut next, root.depth)? {
        if let Some(observer) = read_observer(&mut next, start, diagnostics)? {
            if let Some(existing) = observers.iter_mut().find(|existing| existing.name == observer.name) {
                *existing = observer;
            } else {
                observers.push(observer);
            }
        }
    }
    Ok(())
}

fn read_observer(next: &mut impl FnMut() -> io::Result<PullEvent>, start: Element,
    diagnostics: &mut Vec<String>) -> io::Result<Option<ObserverRecord>> {
    let name = if start.name == "observer" {
        let Some(name) = start.string("name").filter(|name| !name.is_empty()) else {
            native_framework::native_log_wtf::wtf(native_framework::native_log_output::SYSTEM, "PackageWatchdog", "Unable to read observer name", None);
            diagnostics.push("Unable to read observer name".to_owned());
            return Ok(None);
        };
        Some(name)
    } else { None };
    let mut packages: Vec<MonitoredPackage> = Vec::new();
    let result = (|| {
        while let Some(element) = next_element_within(next, start.depth)? {
            if element.name != "package" { continue; }
            let package_name = element.string("name");
            let duration = typed_long(&element, "duration")?;
            let health_duration = typed_long(&element, "health-check-duration")?;
            let passed = element.attributes.iter().find(|a| a.name == "passed-health-check")
                .and_then(|a| a.value.as_bool()).ok_or_else(||
                    io::Error::new(io::ErrorKind::InvalidData, "invalid passed-health-check"))?;
            let mitigation = match parse_mitigation_calls(&element.string("mitigation-calls").unwrap_or_default()) {
                Ok(calls) => calls,
                // The NumberFormatException-only inner catch skips this package, not its
                // observer or the policy. Strict typed-attribute failures use the outer catch.
                Err(error) => {
                    native_framework::native_log_wtf::wtf(native_framework::native_log_output::SYSTEM, "PackageWatchdog",
                        &format!("Skipping package for observer {name:?}: {error}"), None);
                    diagnostics.push(format!("Skipping package for observer {name:?}: {error}"));
                    continue;
                }
            };
            let package = MonitoredPackage::from_persisted(package_name,
                duration, health_duration, passed, mitigation);
            if let Some(existing) = packages.iter_mut().find(|p| p.name == package.name) {
                *existing = package;
            } else { packages.push(package); }
        }
        Ok(())
    })();
    if let Err(error) = result {
        if !is_read_io_error(&error) { return Err(error); }
        native_framework::native_log_wtf::wtf(native_framework::native_log_output::SYSTEM, "PackageWatchdog",
            &format!("Unable to read observer {name:?}: {error}"), None);
        diagnostics.push(format!("Unable to read observer {name:?}: {error}"));
        return Ok(None);
    }
    if packages.is_empty() { return Ok(None); }
    Ok(Some(ObserverRecord { name, packages }))
}

fn typed_long(element: &Element, name: &str) -> io::Result<i64> {
    element.attributes.iter().find(|a| a.name == name).and_then(|a| match &a.value {
        // BinaryXml's getAttributeLong does not widen TYPE_INT.
        AttributeValue::Int(_) => None,
        value => value.as_i64(),
    }).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, format!("invalid or missing {name}")))
}

fn write_resolved(output: &mut impl Write, observers: &[ObserverRecord], mut now: impl FnMut() -> i64)
    -> Result<(), super::PackageWatchdogError> {
    let mut writer = ResolvedSerializer::new(output)?;
    writer.start_document_with_indent(false)?;
    writer.start_tag("package-watchdog")?;
    writer.attribute_int("version", 1)?;
    for observer in observers {
        // ObserverInternal.writeLocked has its own IOException-only catch. Its false result
        // is ignored by saveToFile, which continues with the same serializer state.
        let result = (|| -> Result<(), super::PackageWatchdogError> {
            writer.start_tag("observer")?;
            let name = observer.name.as_ref().map(|name| name.to_utf16_vec());
            writer.attribute_optional_utf16("name", name.as_deref())?;
            for package in &observer.packages {
                writer.start_tag("package")?;
                let name = package.name.as_ref().map(|name| name.to_utf16_vec());
                writer.attribute_optional_utf16("name", name.as_deref())?;
                writer.attribute_long("duration", package.duration_millis)?;
                writer.attribute_long("health-check-duration", package.health_check_duration_millis)?;
                writer.attribute_boolean("passed-health-check", package.passed_health_check)?;
                writer.attribute("mitigation-calls", &join_mitigation_calls(&package.normalized_mitigation_calls(now())))?;
                writer.end_tag("package")?;
            }
            writer.end_tag("observer")
        })();
        if let Err(error) = result {
            if !native_framework::native_xml::serializer::is_io_error(error.as_ref()) { return Err(error); }
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, "PackageWatchdog",
                &format!("Cannot save observer: {error}"));
        }
    }
    writer.end_tag("package-watchdog")?;
    writer.end_document()
}

#[cfg(test)]
fn parse(bytes: &[u8]) -> Result<Vec<ObserverRecord>, String> {
    let mut observers = Vec::new();
    let mut diagnostics = Vec::new();
    if bytes.starts_with(b"ABX\0") {
        let mut reader = Reader::new(bytes).map_err(|error| error.to_string())?;
        read_policy(|| Ok(match reader.next_event()? {
            Event::Start(element) => PullEvent::Start(Element {
                name: element.name, depth: element.depth,
                attributes: element.attributes.into_iter().map(|(name, value)|
                    native_xml::Attribute { binary_type: element.attribute_types.get(&name).copied(),
                        name, namespace: None, value }).collect(),
            }),
            Event::End { name, depth } => PullEvent::End { name, depth },
            Event::Text(text) => PullEvent::Text(text),
            Event::EndDocument => PullEvent::EndDocument,
        }), &mut observers, &mut diagnostics).map_err(|error| error.to_string())?;
    } else {
        let mut reader = ResolvedReader::from_utf8_stream(Box::new(std::io::Cursor::new(bytes.to_vec())))
            .map_err(|error| error.to_string())?;
        read_policy(|| reader.next_event(), &mut observers, &mut diagnostics)
            .map_err(|error| error.to_string())?;
    }
    Ok(observers)
}

#[cfg(test)]
fn write_text_xml(
    output: &mut impl Write,
    observers: &[ObserverRecord],
    now: i64,
) -> io::Result<()> {
    let mut writer = EmitterConfig::new()
        .perform_indent(true)
        .write_document_declaration(true)
        .create_writer(output);
    writer
        .write(WriterEvent::start_element("package-watchdog").attr("version", "1"))
        .map_err(writer_error)?;
    for observer in observers {
        writer
            .write(WriterEvent::start_element("observer").attr("name", observer.name.as_deref().unwrap()))
            .map_err(writer_error)?;
        for package in &observer.packages {
            let duration = package.duration_millis.to_string();
            let health_duration = package.health_check_duration_millis.to_string();
            let passed = package.passed_health_check.to_string();
            let mitigation_calls = join_mitigation_calls(&package.normalized_mitigation_calls(now));
            writer
                .write(
                    WriterEvent::start_element("package")
                        .attr("name", package.name.as_deref().unwrap())
                        .attr("duration", &duration)
                        .attr("health-check-duration", &health_duration)
                        .attr("passed-health-check", &passed)
                        .attr("mitigation-calls", &mitigation_calls),
                )
                .map_err(writer_error)?;
            writer
                .write(WriterEvent::end_element())
                .map_err(writer_error)?;
        }
        writer
            .write(WriterEvent::end_element())
            .map_err(writer_error)?;
    }
    writer
        .write(WriterEvent::end_element())
        .map_err(writer_error)
}

#[cfg(test)]
fn write_abx(output: &mut impl Write, observers: &[ObserverRecord], now: i64) -> io::Result<()> {
    let mut writer = Writer::new(output)?;
    writer.start_document()?;
    writer.start_tag("package-watchdog")?;
    writer.attribute_int("version", 1)?;
    for observer in observers {
        writer.start_tag("observer")?;
        writer.attribute_string("name", observer.name.as_deref().unwrap())?;
        for package in &observer.packages {
            writer.start_tag("package")?;
            writer.attribute_string("name", package.name.as_deref().unwrap())?;
            writer.attribute_long("duration", package.duration_millis)?;
            writer.attribute_long(
                "health-check-duration",
                package.health_check_duration_millis,
            )?;
            writer.attribute_boolean("passed-health-check", package.passed_health_check)?;
            writer.attribute_string(
                "mitigation-calls",
                &join_mitigation_calls(&package.normalized_mitigation_calls(now)),
            )?;
            writer.end_tag("package")?;
        }
        writer.end_tag("observer")?;
    }
    writer.end_tag("package-watchdog")?;
    writer.end_document()
}


fn parse_mitigation_calls(value: &str) -> Result<VecDeque<i64>, String> {
    if value.is_empty() {
        return Ok(VecDeque::new());
    }
    // Java String.split(",") drops trailing empty entries, including all entries of ",".
    let value = value.trim_end_matches(',');
    if value.is_empty() { return Ok(VecDeque::new()); }
    value
        .split(',')
        .map(|part| {
            native_long_client::parse_decimal(&part.to_utf16_vec())
                .ok_or_else(|| format!("invalid mitigation call {part:?}"))
        })
        .collect()
}

fn join_mitigation_calls(calls: &VecDeque<i64>) -> String {
    calls
        .iter()
        .map(i64::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(test)]
fn writer_error(error: xml::writer::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn records() -> Vec<ObserverRecord> {
        let mut package = MonitoredPackage::new("com.test".to_owned(), 5_000);
        package.mitigation_calls = VecDeque::from([900, 950]);
        vec![ObserverRecord {
            name: Some("observer".to_owned()),
            packages: vec![package],
        }]
    }

    #[test]
    fn text_and_abx_preserve_relative_mitigation_times() {
        for binary in [false, true] {
            let mut bytes = Vec::new();
            let mut saved = records();
            // The current recovery XML contains observer names but no package children.
            // ObserverInternal.read intentionally drops those records without registering an
            // observer callback or inventing packages/readiness.
            saved.push(ObserverRecord { name: Some("rescue-party-observer".to_owned()), packages: Vec::new() });
            saved.push(ObserverRecord { name: Some("rollback-observer".to_owned()), packages: Vec::new() });
            if binary {
                write_abx(&mut bytes, &saved, 1_000).unwrap();
            } else {
                write_text_xml(&mut bytes, &saved, 1_000).unwrap();
            }
            let parsed = parse(&bytes).unwrap();
            assert_eq!(parsed.len(), 1);
            assert_eq!(
                parsed[0].packages[0].mitigation_calls,
                VecDeque::from([-100, -50])
            );
        }
        // XmlUtils.nextElementWithin does not turn a later damaged observer into an
        // all-or-nothing snapshot: the previously read complete observer remains committed.
        let bytes = b"<package-watchdog version=\"1\"><observer name=\"prefix\"><package name=\"p\" duration=\"1\" health-check-duration=\"1\" passed-health-check=\"false\" mitigation-calls=\"\"/></observer><observer name=\"broken\"><package";
        let mut reader = ResolvedReader::from_utf8_stream(Box::new(std::io::Cursor::new(bytes.to_vec()))).unwrap();
        let mut restored = Vec::new();
        let mut diagnostics = Vec::new();
        assert!(read_policy(|| reader.next_event(), &mut restored, &mut diagnostics).is_err());
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].name.as_deref(), Some("prefix"));
    }
}
