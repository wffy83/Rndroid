// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! AppWidgetServiceImpl's original live group-state load/save. There is no
//! detached decode-and-commit transaction: each original record commits into
//! the service's same mLock graph, including partial state on caught failure.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::appwidget_service::{service_impl::{AppWidgetServiceImpl, Result, atomic_failure, xml_failure},
    service_state::{Host, HostId, LoadedWidget, Provider, ProviderId, Widget, WidgetOptions}};
use native_framework::{native_appwidget_manager_client::provider_info::AppWidgetProviderInfo,
    native_atomic_file::AtomicFile, native_handler_runtime::CallbackFailure,
    native_intent::Utf16ComponentName, native_throwable_sdk as throwable,
    native_xml::{Element, Event, ResolvedReader}, native_xml::serializer::{self, ResolvedSerializer}};
use native_file_path_client::{FilePath, OperationError};
use std::{io, sync::Arc};

fn operation_failure(error: OperationError) -> CallbackFailure {
    match error.into_uncaught() {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(original) => CallbackFailure::new(original),
    }
}
fn directory_failure(error: native_framework::native_environment_root::DirectoryError) -> CallbackFailure {
    use native_framework::native_environment_root::DirectoryError;
    match error {
        DirectoryError::Path(original) => operation_failure(original.into()),
        DirectoryError::Environment(original) => match original.into_uncaught() {
            Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
            Err(original) => CallbackFailure::new(original),
        },
    }
}
fn parsed_option(element: &Element, name: &str) -> Option<i32> {
    let value = element.integer_hex(name, -1);
    (value != -1).then_some(value)
}
fn widget_options(element: &Element) -> WidgetOptions {
    WidgetOptions {
        restore_completed: element.boolean("restore_completed", false),
        min_width: parsed_option(element, "min_width"), min_height: parsed_option(element, "min_height"),
        max_width: parsed_option(element, "max_width"), max_height: parsed_option(element, "max_height"),
        host_category: parsed_option(element, "host_category"),
    }
}
fn parse_catch(error: &CallbackFailure) -> bool {
    use throwable::CatchMembership as C;
    [C::NullPointer, C::NumberFormat, C::XmlPullParser, C::IOException, C::IndexOutOfBounds]
        .into_iter().any(|class| throwable::has_catch_membership(error, class))
}
fn io_catch(error: &CallbackFailure) -> bool {
    throwable::has_catch_membership(error,
        throwable::CatchMembership::IOException)
}

impl AppWidgetServiceImpl {
    fn saved_state_file(&self, user: i32) -> Result<AtomicFile> {
        use native_framework::native_environment_root::user_system_directory;
        let directory = user_system_directory(user).map_err(directory_failure)?;
        // getStateFile calls getUserSystemDirectory again. Keep both original
        // File construction/error positions, rather than sharing the first File.
        let state_file = user_system_directory(user).map_err(directory_failure)?
            .child(Some(&"appwidgets.xml".to_utf16_vec()))
            .map_err(|original| operation_failure(original.into()))?;
        if !state_file.exists().map_err(|original| operation_failure(original.into()))? && user == 0 {
            if !directory.exists().map_err(|original| operation_failure(original.into()))? {
                // A false mkdirs/renameTo is deliberately ignored; a thrown
                // original policy/allocation error is not suppressed here.
                let _ = directory.mkdirs().map_err(operation_failure)?;
            }
            let old = FilePath::new(Some(&"/data/system/appwidgets.xml".to_utf16_vec()))
                .map_err(|original| operation_failure(original.into()))?;
            let _ = old.rename_to(&state_file).map_err(|original| operation_failure(original.into()))?;
        }
        AtomicFile::with_logger(state_file, None).map_err(atomic_failure)
    }

    pub(in crate::appwidget_service) fn load_group_state_locked(&self, profiles: &[i32]) -> Result<()> {
        let mut loaded = Vec::new();
        let mut version = 0;
        for &profile in profiles {
            // Original getSavedStateFile is OUTSIDE the IOException-only try.
            let file = self.saved_state_file(profile)?;
            let read = (|| {
                let stream = file.open_read().map_err(atomic_failure)?;
                let body = self.read_profile_state(&stream.0, profile, &mut loaded);
                // The original assignment is inside try-with-resources: a
                // returned -1 is committed even if the subsequent close fails.
                if let Ok(value) = &body { version = *value; }
                let closed = stream.close().map_err(|error| atomic_failure(error.into_io()));
                match (body, closed) {
                    (Ok(value), Ok(())) => Ok(value),
                    (Ok(_), Err(error)) => Err(error),
                    (Err(primary), Ok(())) => Err(primary),
                    (Err(primary), Err(suppressed)) => {
                        // Original try-with-resources adds the actual close
                        // Throwable to the same primary, without recapturing it.
                        let view = throwable::borrowed_readout(&primary).ok_or_else(|| primary.clone())?;
                        let cause = throwable::retained_cause(&suppressed).ok_or(suppressed)?;
                        unsafe { throwable::add_suppressed(view, cause)?; }
                        Err(primary)
                    },
                }
            })();
            match read {
                Ok(_) => {},
                Err(error) if io_catch(&error) => self.log_concatenated(5, "Failed to read state: ", &error)?,
                Err(error) => return Err(error),
            }
        }
        if version >= 0 {
            while let Some(record) = loaded.pop() {
                let provider = self.state.lock().provider_by_tag(record.provider_tag);
                record.widget.fields.lock().provider = provider.as_ref().map(Arc::downgrade);
                let Some(provider) = provider else { continue; };
                let host = self.state.lock().host_by_tag(record.host_tag);
                record.widget.fields.lock().host = host.as_ref().map(Arc::downgrade);
                let Some(host) = host else { continue; };
                provider.fields.lock().widgets.push(crate::appwidget_service::service_state::ProviderWidget {
                    widget: record.widget.clone(), _host_root: Some(host.clone()) });
                host.fields.lock().widgets.push(record.widget.clone());
                self.add_widget_locked(record.widget)?;
            }
            self.upgrade_state_locked(version)?;
        } else {
            self.log(5, "Failed to read state, clearing widgets and hosts.")?;
            let retired = std::mem::take(&mut self.state.lock().widgets);
            drop(retired);
            self.widget_packages.lock().clear();
            let retired = std::mem::take(&mut self.state.lock().hosts);
            drop(retired);
            let count = self.state.lock().providers.len();
            for index in 0..count {
                let provider = self.provider_at(index)?;
                let retired = std::mem::take(&mut provider.fields.lock().widgets);
                drop(retired);
            }
        }
        Ok(())
    }

    fn read_profile_state(&self, stream: &impl native_framework::native_xml::FileInput,
        user: i32, loaded: &mut Vec<LoadedWidget>) -> Result<i32> {
        let read = (|| {
            let mut version = -1;
            let mut reader = ResolvedReader::resolve_pull_parser(stream).map_err(xml_failure)?
                .with_utf16_attributes();
            let mut provider_index = -1_i32;
            let mut host_index = -1_i32;
            loop {
                let element = match reader.next_event().map_err(xml_failure)? {
                    Event::Start(element) => element,
                    Event::EndDocument => break,
                    _ => continue,
                };
                match element.name.as_str() {
                    "gs" => version = element.integer("version", 0),
                    "p" => {
                        provider_index = provider_index.wrapping_add(1);
                        let package = element.utf16("pkg");
                        let class = element.utf16("cl");
                        let Some(package) = self.canonical_package_name(package.as_deref(), class.as_deref(), user)?
                            else { continue; };
                        let uid = self.uid_for_package(Some(&package), user)?;
                        if uid < 0 { continue; }
                        let component = Utf16ComponentName::from_utf16(package,
                            class.ok_or_else(throwable::null_pointer_failure)?);
                        let Some(receiver) = self.provider_receiver(&component, user)? else { continue; };
                        let id = ProviderId { uid, component };
                        let mut provider = self.state.lock().provider(&id);
                        if provider.is_none() && self.safe_mode() {
                            let info = AppWidgetProviderInfo { provider: Some(Arc::new(id.component.clone())),
                                provider_info: Some(receiver.clone()), ..AppWidgetProviderInfo::default() };
                            let value = Provider::new(id.clone(), info, true);
                            self.state.lock().providers.push(value.clone());
                            provider = Some(value);
                        } else if self.persist_provider_info() {
                            let info = crate::appwidget_service::provider_info_xml::read(&element, &self.fingerprint()?);
                            if info.is_none() {
                                let mut message = "Unable to load widget provider info from xml for ".to_utf16_vec();
                                message.extend(id.component.java_to_string_utf16());
                                self.log_units(3, &message)?;
                            }
                            if let Some(mut info) = info {
                                info.provider = Some(Arc::new(id.component.clone()));
                                info.provider_info = Some(receiver);
                                provider.as_ref().ok_or_else(throwable::null_pointer_failure)?.set_info(info, true);
                            }
                        }
                        let tag = element.integer_hex("tag", provider_index);
                        let provider = provider.ok_or_else(throwable::null_pointer_failure)?;
                        provider.fields.lock().tag = tag;
                        provider.fields.lock().info_tag = element.utf16("info_tag");
                    },
                    "h" => {
                        host_index = host_index.wrapping_add(1);
                        let package = element.utf16("pkg");
                        let uid = self.uid_for_package(package.as_deref(), user)?;
                        let zombie = uid < 0;
                        if !zombie || self.safe_mode() {
                            let id = element.strict_integer_hex_exception("id").map_err(xml_failure)?;
                            let tag = element.integer_hex("tag", host_index);
                            self.state.lock().hosts.push(Host::new(HostId { uid, id, package }, zombie, tag));
                        }
                    },
                    "b" => {
                        let package = element.utf16("packageName");
                        if self.uid_for_package(package.as_deref(), user)? >= 0 {
                            self.state.lock().add_bind_permission(user,
                                package.ok_or_else(throwable::null_pointer_failure)?);
                        }
                    },
                    "g" => {
                        let id = element.strict_integer_hex_exception("id").map_err(xml_failure)?;
                        let widget = Widget::new(id);
                        self.state.lock().set_min_widget_id(user, id.wrapping_add(1));
                        widget.fields.lock().restored_id = element.integer_hex("rid", 0);
                        widget.fields.lock().options = Some(widget_options(&element));
                        let host_tag = element.strict_integer_hex_exception("h").map_err(xml_failure)?;
                        let provider_tag = if element.utf16("p").is_some() {
                            element.strict_integer_hex_exception("p").map_err(xml_failure)?
                        } else { -1 };
                        loaded.push(LoadedWidget { widget, host_tag, provider_tag });
                    },
                    _ => {},
                }
            }
            Ok(version)
        })();
        match read {
            Err(error) if parse_catch(&error) => { self.log_concatenated(5, "failed parsing ", &error)?; Ok(-1) },
            original => original,
        }
    }

    fn upgrade_state_locked(&self, from: i32) -> Result<()> {
        if from < 1 { self.log(2, &format!("Upgrading widget database from {from} to 1"))?; }
        let mut version = from;
        if version == 0 {
            let id = HostId { uid: native_framework::native_process_uid::my_uid(), id: 0x4b45_5947,
                package: Some("android".to_utf16_vec()) };
            let host = self.state.lock().hosts.iter().find(|host| host.fields.lock().id == id).cloned();
            if let Some(host) = host {
                let package = "com.android.keyguard".to_utf16_vec();
                let uid = self.uid_for_package(Some(&package), 0)?;
                if uid >= 0 { host.fields.lock().id = HostId { uid, id: 0x4b45_5947, package: Some(package) }; }
            }
            version = 1;
        }
        if version != 1 {
            return Err(throwable::illegal_state_message(Some(&"Failed to upgrade widget database".to_utf16_vec())));
        }
        Ok(())
    }

    pub(in crate::appwidget_service) fn save_state_locked(&self, user: i32) -> Result<()> {
        self.state.lock().tag_providers_hosts();
        let profiles = self.enabled_group_profiles(user)?;
        for profile in profiles {
            let mut file = self.saved_state_file(profile)?;
            let save = (|| {
                let mut stream = file.start_write(0).map_err(atomic_failure)?;
                if self.write_profile_state(&mut stream, profile)? {
                    file.finish_write(Some(&stream)).map_err(atomic_failure)?;
                } else {
                    file.fail_write(Some(&stream)).map_err(atomic_failure)?;
                    self.log(5, "Failed to save state, restoring backup.")?;
                }
                Ok(())
            })();
            match save {
                Err(error) if io_catch(&error) => self.log_concatenated(5, "Failed open state file for write: ", &error)?,
                original => original?,
            }
        }
        Ok(())
    }

    fn write_profile_state(&self, output: &mut dyn io::Write, user: i32) -> Result<bool> {
        let write = (|| -> std::result::Result<(), Box<dyn std::error::Error + Send + Sync>> {
            let mut out = ResolvedSerializer::new(output)?;
            // AppWidget does not enable indent-output after startDocument.
            out.start_document_with_indent(false)?;
            out.start_tag("gs")?;
            out.attribute_int("version", 1)?;
            let count = self.state.lock().providers.len();
            for index in 0..count {
                let provider = self.provider_at(index)?;
                if provider.user_id() != user { continue; }
                let persist = self.persist_provider_info();
                let include = persist || { let fields = provider.fields.lock();
                    !fields.widgets.is_empty() || fields.info_tag.as_ref().map_or(false, |tag| !tag.is_empty()) };
                if !include { continue; }
                out.start_tag("p")?;
                let package = provider.fields.lock().id.component.package_utf16().to_vec();
                out.attribute_utf16("pkg", &package)?;
                let class = provider.fields.lock().id.component.class_utf16().to_vec();
                out.attribute_utf16("cl", &class)?;
                let tag = provider.fields.lock().tag;
                out.attribute_int_hex("tag", tag)?;
                let info_tag = provider.fields.lock().info_tag.clone().filter(|tag| !tag.is_empty());
                if let Some(tag) = info_tag {
                    out.attribute_utf16("info_tag", &tag)?;
                }
                if persist && !provider.fields.lock().info_parsed {
                    let mut message = "Provider info from ".to_utf16_vec();
                    message.extend(provider.fields.lock().id.component.java_to_string_utf16());
                    message.extend(" won't be persisted.".encode_utf16());
                    self.log_units(3, &message)?;
                }
                if persist && provider.fields.lock().info_parsed {
                    let info = provider.fields.lock().info.clone();
                    let info = info.ok_or_else(throwable::null_pointer_failure)?;
                    crate::appwidget_service::provider_info_xml::write(&mut out, &info, &self.fingerprint()?)?;
                }
                out.end_tag("p")?;
            }
            let count = self.state.lock().hosts.len();
            for index in 0..count {
                let host = self.host_at(index)?;
                if host.user_id() != user { continue; }
                out.start_tag("h")?;
                let package = host.fields.lock().id.package.clone();
                out.attribute_optional_utf16("pkg", package.as_deref())?;
                let id = host.fields.lock().id.id;
                out.attribute_int_hex("id", id)?;
                let tag = host.fields.lock().tag;
                out.attribute_int_hex("tag", tag)?;
                out.end_tag("h")?;
            }
            let count = self.state.lock().widgets.len();
            for index in 0..count {
                let widget = self.widget_at(index)?;
                let host = widget.host()?.ok_or_else(throwable::null_pointer_failure)?;
                if host.user_id() != user { continue; }
                out.start_tag("g")?;
                let id = widget.fields.lock().id;
                out.attribute_int_hex("id", id)?;
                let restored_id = widget.fields.lock().restored_id;
                out.attribute_int_hex("rid", restored_id)?;
                let host_tag = host.fields.lock().tag;
                out.attribute_int_hex("h", host_tag)?;
                let provider = widget.provider()?;
                if let Some(provider) = provider {
                    let tag = provider.fields.lock().tag;
                    out.attribute_int_hex("p", tag)?;
                }
                if widget.fields.lock().options.is_some() {
                    let positive = |value: Option<i32>| value.filter(|value| *value > 0).unwrap_or(0);
                    let option = |read: fn(&WidgetOptions) -> Option<i32>| widget.fields.lock().options.as_ref()
                        .and_then(read);
                    out.attribute_int_hex("min_width", positive(option(|value| value.min_width)))?;
                    out.attribute_int_hex("min_height", positive(option(|value| value.min_height)))?;
                    out.attribute_int_hex("max_width", positive(option(|value| value.max_width)))?;
                    out.attribute_int_hex("max_height", positive(option(|value| value.max_height)))?;
                    out.attribute_int_hex("host_category", option(|value| value.host_category).unwrap_or(0))?;
                    let restored = widget.fields.lock().options.as_ref().map_or(false, |value| value.restore_completed);
                    out.attribute_boolean("restore_completed", restored)?;
                }
                out.end_tag("g")?;
            }
            // Iterate the SAME original ArraySet, not a detached binding array.
            let count = self.state.lock().bind_permissions.len();
            for index in 0..count {
                let binding = self.bind_permission_at(index)?;
                if binding.0 != user { continue; }
                out.start_tag("b")?;
                out.attribute_utf16("packageName", &binding.1)?;
                out.end_tag("b")?;
            }
            out.end_tag("gs")?;
            out.end_document()?;
            Ok(())
        })();
        match write {
            Ok(()) => Ok(true),
            Err(error) => {
                // Service/Log errors already use the canonical Runtime lease.
                // Do not wrap them into an opaque Native capture and lose their
                // exact root, catch facts, formatter or supplying owner.
                let failure = match error.downcast::<CallbackFailure>() {
                    Ok(original) => *original,
                    Err(error) => match serializer::original_failure(error) {
                    serializer::OriginalFailure::Io(original) => atomic_failure(original),
                    serializer::OriginalFailure::Throwable { failure, .. } => failure,
                    serializer::OriginalFailure::Native(original) => CallbackFailure::from_boxed(original),
                    },
                };
                if io_catch(&failure) { self.log_concatenated(5, "Failed to write state: ", &failure)?; Ok(false) }
                else { Err(failure) }
            },
        }
    }
}
