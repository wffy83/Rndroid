// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! LowPowerStandbyController's lazy policy file; no constructor I/O or external storage owner.
use crate::native_power::{LowPowerStandbyPolicy, PowerError};
use native_framework::native_atomic_file as atomic;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_xml::{Event, ResolvedReader, serializer::ResolvedSerializer};
use std::{collections::BTreeSet, io, path::PathBuf};

type Failure = Box<dyn std::error::Error + Send + Sync>;
const ROOT: &str = "low-power-standby-policy";

pub(in crate::native_power) struct PolicyFile(PathBuf);
impl PolicyFile {
    pub(in crate::native_power) fn new() -> Result<Self, PowerError> {
        native_framework::native_environment_root::data_system_platform_path()
            .map(|directory| Self(directory.join("low_power_standby_policy.xml")))
            .map_err(|e| PowerError::Persistence(CallbackFailure::new(e)))
    }

    pub(in crate::native_power) fn load(&self) -> Result<Option<LowPowerStandbyPolicy>, PowerError> {
        // Original exists() is outside loadPolicy's catch.
        if !atomic::atomic_file_exists(&self.0).map_err(retain)? { return Ok(None); }
        let result = (|| {
            let input = atomic::open_atomic_read(&self.0)?;
            // The parser retains this same stream; the caller owns explicit close/error handling.
            let parsed: io::Result<Option<LowPowerStandbyPolicy>> = (|| {
                let mut parser = ResolvedReader::from_borrowed_input_stream(&input.0)?;
                let (mut identifier, mut reasons) = (None, 0);
                let (mut packages, mut features) = (BTreeSet::new(), BTreeSet::new());
                loop {
                    let element = match parser.next_event()? {
                        Event::Start(element) => element,
                        Event::EndDocument => break,
                        _ => continue,
                    };
                    if element.depth == 1 {
                        if element.name != ROOT {
                            log_error(&format!("Invalid root tag: {}", element.name));
                            return Ok(None);
                        }
                        continue;
                    }
                    match element.name.as_str() {
                        "identifier" => identifier = element.string("value"),
                        "exempt-package" => { packages.insert(element.string("value")); },
                        "allowed-features" => { features.insert(element.string("value")); },
                        "allowed-reasons" => {
                            reasons = element.attributes.iter().find(|a| a.name == "value")
                                .and_then(|a| a.value.as_i32())
                                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData,
                                    "invalid or missing allowed-reasons value"))? as u32;
                        }
                        tag => log_error(&format!("Invalid tag: {tag}")),
                    }
                }
                let identifier = identifier.ok_or_else(|| io::Error::new(
                    io::ErrorKind::InvalidData, "policy identifier is null"))?;
                Ok(Some(LowPowerStandbyPolicy { identifier, exempt_packages: packages,
                    allowed_reasons: reasons, allowed_features: features }))
            })();
            let closed = input.close().map_err(|e| e.into_io());
            match parsed {
                Err(primary) => match closed {
                    Ok(()) => Err(primary),
                    Err(close) => Err(io::Error::new(primary.kind(), ReadFailure { primary, close })),
                },
                Ok(policy) => { closed?; Ok(policy) },
            }
        })();
        match result {
            Ok(policy) => Ok(policy),
            Err(error) if atomic::is_file_not_found(primary(&error)) => Ok(None),
            Err(error) if read_catch(&error) => {
                log_error(&format!("Failed to read policy file {}: {error}", self.0.display()));
                Ok(None)
            }
            Err(error) => Err(retain(error)),
        }
    }

    pub(in crate::native_power) fn save(&self, policy: Option<&LowPowerStandbyPolicy>) -> Result<(), Failure> {
        let Some(policy) = policy else {
            // delete() is outside savePolicy's IOException catch.
            atomic::delete_atomic_file(&self.0)?;
            return Ok(());
        };
        let mut output = None;
        let result: Result<(), Failure> = (|| {
            // Keep the original base-file mkdirs(), even though it is not the parent directory.
            native_file_path_client::FilePath::from_native_path(&self.0)?
                .mkdirs().map_err(|e| e.into_io())?;
            output = Some(atomic::start_atomic_write(&self.0)?.0);
            {
                let mut writer = ResolvedSerializer::new(output.as_mut().unwrap())?;
                writer.start_document_with_indent(false)?;
                writer.start_tag(ROOT)?;
                write_string(&mut writer, "identifier", Some(&policy.identifier))?;
                for package in &policy.exempt_packages {
                    write_string(&mut writer, "exempt-package", package.as_deref())?;
                }
                writer.start_tag("allowed-reasons")?;
                writer.attribute_int("value", policy.allowed_reasons as i32)?;
                writer.end_tag("allowed-reasons")?;
                for feature in &policy.allowed_features {
                    write_string(&mut writer, "allowed-features", feature.as_deref())?;
                }
                writer.end_tag(ROOT)?;
                writer.end_document()?;
            }
            atomic::finish_atomic_write(&self.0, output.as_ref().unwrap())?;
            Ok(())
        })();
        match result {
            Err(error) if write_catch(error.as_ref()) => {
                log_error(&format!("Failed to write policy to file {}: {error}", self.0.display()));
                if let Some(output) = output.as_ref() { atomic::fail_atomic_write(&self.0, output)?; }
                Ok(())
            }
            result => result,
        }
    }
}

fn write_string(writer: &mut ResolvedSerializer<'_>, tag: &str, value: Option<&str>) -> Result<(), Failure> {
    if let Some(value) = value.filter(|value| !value.is_empty()) {
        writer.start_tag(tag)?;
        writer.attribute("value", value)?;
        writer.end_tag(tag)?;
    }
    Ok(())
}
fn read_catch(error: &io::Error) -> bool {
    let error = primary(error);
    error.kind() != io::ErrorKind::OutOfMemory &&
        native_framework::native_xml::is_sniff_io_error(error).unwrap_or_else(|| atomic::is_io_error(error))
}
// try-with-resources preserves the primary failure and attaches close() as suppressed.
#[derive(Debug)]
struct ReadFailure { primary: io::Error, close: io::Error }
impl std::fmt::Display for ReadFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}; suppressed close: {}", self.primary, self.close)
    }
}
impl std::error::Error for ReadFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> { Some(&self.primary) }
}
fn primary(error: &io::Error) -> &io::Error {
    error.get_ref().and_then(|e| e.downcast_ref::<ReadFailure>())
        .map_or(error, |e| &e.primary)
}
fn write_catch(error: &(dyn std::error::Error + 'static)) -> bool {
    if let Some(error) = error.downcast_ref::<io::Error>() { return read_catch(error); }
    native_framework::native_xml::serializer::is_io_error(error)
}
fn retain(error: io::Error) -> PowerError {
    PowerError::Persistence(CallbackFailure::new(error))
}
fn log_error(message: &str) {
    native_framework::native_log_output::error(native_framework::native_log_output::SYSTEM, "LowPowerStandbyController", message);
}
