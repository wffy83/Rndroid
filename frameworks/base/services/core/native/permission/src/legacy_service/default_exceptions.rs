// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DefaultPermissionGrantPolicy's exception-file state machine, not an XML implementation.

use super::{NativeDefaultPermissionGrantPolicy, DefaultPermissionPolicyError as PolicyError};
use super::delaying_cache::DelayingPackageManagerCache;
use native_framework::native_xml::{Event, ResolvedReader};
use std::fs::File;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::sync::Arc;

#[derive(Default)]
pub(super) struct DefaultPolicyState {
    pub exceptions: Option<Arc<DefaultGrantExceptions>>,
    pub providers: super::providers::ProviderReferences,
}

pub(in crate::native_permission_manager) struct DefaultPermissionGrant {
    pub name: String,
    pub fixed: bool,
    pub whitelisted: bool,
}

#[derive(Default)]
pub(in crate::native_permission_manager) struct DefaultGrantExceptions {
    // Original ArrayMap traversal order; each package's grants retain file/parse order.
    pub packages: Vec<(String, Vec<DefaultPermissionGrant>)>,
}

enum ReadError {
    Xml(io::Error),
    Authority(PolicyError),
}

impl From<io::Error> for ReadError {
    fn from(error: io::Error) -> Self { Self::Xml(error) }
}

impl NativeDefaultPermissionGrantPolicy {
    pub(super) fn load_default_permission_exceptions_with_cache(&self,
        mut cache: Option<&mut DelayingPackageManagerCache<'_>>)
        -> Result<DefaultGrantExceptions, PolicyError> {
        let mut grants = DefaultGrantExceptions::default();
        for path in self.default_permission_files().map_err(PolicyError::Authority)? {
            if !path.as_os_str().as_bytes().ends_with(b".xml") {
                log::info!("Non-xml file {} in default permission directory, ignoring", path.display());
                continue;
            }
            let readable = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()
                .map(|path| {
                    // SAFETY: the path remains alive throughout access; this opens no resource.
                    unsafe { libc::access(path.as_ptr(), libc::R_OK) == 0 }
                }).unwrap_or(false);
            if !readable {
                log::warn!("Default permissions file {} cannot be read", path.display());
                continue;
            }
            let result = File::open(&path).and_then(ResolvedReader::from_file)
                .map_err(ReadError::Xml)
                .and_then(|mut reader| self.parse_document(&mut reader, &mut grants, cache.as_deref_mut()));
            match result {
                Ok(()) => {},
                Err(ReadError::Xml(error)) => {
                    // Keep entries already parsed from this file, then continue with the next.
                    log::warn!("Error reading default permissions file {}: {error}", path.display());
                }
                Err(ReadError::Authority(error)) => return Err(error),
            }
        }
        Ok(grants)
    }

    fn parse_document(&self, reader: &mut ResolvedReader, grants: &mut DefaultGrantExceptions,
        mut cache: Option<&mut DelayingPackageManagerCache<'_>>) -> Result<(), ReadError> {
        loop {
            match reader.next_event()? {
                Event::EndDocument => return Ok(()),
                Event::Start(element) if element.name == "exceptions" => {
                    self.parse_exceptions(reader, element.depth, grants, cache.as_deref_mut())?;
                }
                Event::Start(element) => log::error!("Unknown tag {}", element.name),
                _ => {},
            }
        }
    }

    fn parse_exceptions(&self, reader: &mut ResolvedReader, depth: usize,
        grants: &mut DefaultGrantExceptions, mut cache: Option<&mut DelayingPackageManagerCache<'_>>)
        -> Result<(), ReadError> {
        loop {
            let element = match reader.next_event()? {
                Event::EndDocument => return Ok(()),
                Event::End { depth: closed, .. } if closed <= depth => return Ok(()),
                Event::Start(element) => element,
                _ => continue,
            };
            if element.name != "exception" {
                log::error!("Unknown tag {} under <exceptions>", element.name);
                continue;
            }
            let Some(package_name) = element.string("package") else {
                log::warn!("No such package:null");
                skip_tag(reader, element.depth)?;
                continue;
            };
            let index = if let Some(index) = grants.packages.iter().position(|(name, _)| *name == package_name) {
                index
            } else {
                // Async preload uses NO_PM_CACHE; synchronous startup passes its same
                // delayed PackageInfo cache through the XML reader, as the original does.
                let facts = if let Some(cache) = cache.as_deref_mut() {
                    cache.package_info(Some(&package_name)).map_err(ReadError::Authority)?
                        .map(|package| {
                            let package = package.borrow();
                            (package.name.clone(), package.facts.clone())
                        })
                } else {
                    self.environment.default_permission_package_facts(&package_name)
                        .map_err(|error| ReadError::Authority(PolicyError::Binder(error)))?
                };
                let Some((canonical_name, facts)) = facts.filter(|(_, facts)| facts.system) else {
                    log::warn!("No such package:{package_name}");
                    skip_tag(reader, element.depth)?;
                    continue;
                };
                let component = super::is_sys_component_or_persistent_platform_priv_app(
                    self.environment.as_ref(), &canonical_name, &facts, cache.as_deref_mut())
                    .map_err(ReadError::Authority)?;
                if component {
                    log::warn!("Unknown system package:{package_name}");
                    skip_tag(reader, element.depth)?;
                    continue;
                }
                if facts.target_sdk_version <= 22 {
                    log::warn!("Skipping non supporting runtime permissions package:{package_name}");
                    skip_tag(reader, element.depth)?;
                    continue;
                }
                let hash = java_hash(&package_name);
                let index = grants.packages.partition_point(|(name, _)| java_hash(name) <= hash);
                // AOSP inserts the empty list before parsing: malformed later contents do not
                // make a subsequent entry repeat package validation or erase earlier grants.
                grants.packages.insert(index, (package_name, Vec::new()));
                index
            };
            parse_permissions(reader, element.depth, &mut grants.packages[index].1)?;
        }
    }
}

fn parse_permissions(reader: &mut ResolvedReader, depth: usize,
    grants: &mut Vec<DefaultPermissionGrant>) -> Result<(), ReadError> {
    loop {
        match reader.next_event()? {
            Event::EndDocument => return Ok(()),
            Event::End { depth: closed, .. } if closed <= depth => return Ok(()),
            Event::Start(element) if "permission".contains(element.name.as_str()) => {
                let Some(name) = element.string("name") else {
                    log::warn!("Mandatory name attribute missing for permission tag");
                    skip_tag(reader, element.depth)?;
                    continue;
                };
                grants.push(DefaultPermissionGrant {
                    name,
                    fixed: element.boolean("fixed", false),
                    whitelisted: element.boolean("whitelisted", false),
                });
            }
            Event::Start(element) => log::error!("Unknown tag {} under <exception>", element.name),
            _ => {},
        }
    }
}

fn skip_tag(reader: &mut ResolvedReader, depth: usize) -> Result<(), ReadError> {
    loop {
        match reader.next_event()? {
            Event::EndDocument => return Ok(()),
            Event::End { depth: closed, .. } if closed <= depth => return Ok(()),
            _ => {},
        }
    }
}

pub(super) fn java_hash(name: &str) -> i32 {
    name.encode_utf16().fold(0_i32, |hash, unit| hash.wrapping_mul(31).wrapping_add(i32::from(unit)))
}
