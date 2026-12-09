// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original VisibilityStore recovery/migration and write-through fields.
//! Framework owns the immutable schema/document classes and builder statics.
//! The store's enclosing Impl is inward; an external service operation retains
//! that actual owner while these calls run, without a Native strong root cycle.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::{AppSearchImpl, converter, error::{Error, Result}, lock, prefix};
use native_framework::{native_array_map::ArrayMap, native_array_set::StringSet};
use native_framework::native_app_search_manager::{model::{Document, SetSchemaRequest, Visibility}, visibility as document_owner};
use native_handler_runtime::CallbackFailure;
use std::sync::{Arc, Mutex, Weak};
const PACKAGE: &str = "VS#Pkg";
const DATABASE: &str = "VS#Db";
pub(crate) struct VisibilityStore { owner: Weak<AppSearchImpl>, documents: Mutex<ArrayMap<String, Arc<Document>>> }
impl VisibilityStore {
    pub(crate) fn new(owner: &Arc<AppSearchImpl>) -> Result<Arc<Self>> {
        let store = Arc::new(Self { owner: Arc::downgrade(owner), documents: Mutex::new(ArrayMap::new()) });
        let (version, schema_protos) = owner.own_schema(PACKAGE, DATABASE)?;
        let schemas = schema_protos.iter().map(converter::model_schema).collect::<Result<Vec<_>>>()?;
        match version {
            0 => {
                let migrated = if schemas.iter().any(|schema| matches!(
                    String::from_utf16_lossy(&schema.schema_type).as_str(), "VisibilityType" | "PackageAccessibleType")) {
                    store.migrate_v0()?
                } else { Vec::new() };
                // The empty migration comes only from the actual schema read,
                // never from absence of a probed directory or missing service.
                store.set_latest(&migrated)?;
            },
            1 => { let migrated = store.migrate_v1()?; store.set_latest(&migrated)?; },
            2 if schemas.contains(&*document_owner::schema()) && schemas.contains(&*document_owner::permission_schema()) => {
                for name in owner.all_prefixed_schema_types()? {
                    if prefix::package(&name) == PACKAGE { continue; }
                    match owner.get_document(PACKAGE, DATABASE, "", &name) {
                        Ok(document) => { lock(&store.documents).insert(name, document); },
                        Err(error) if error.result_code() == Some(6) => (),
                        Err(error) => return Err(error),
                    }
                }
            },
            2 => {
                let result = owner.set_schema(PACKAGE, DATABASE, &Self::request(false), &[])?;
                if !result.success {
                    return Err(Error::app_search(2, Some(&"Fail to set the latest visibility schema to AppSearch. You may need to update the visibility schema version number."
                        .to_utf16_vec())));
                }
            },
            version => return Err(Error::app_search(2, Some(&format!("Found unsupported visibility version: {version}").to_utf16_vec()))),
        }
        Ok(store)
    }
    fn owner(&self) -> Result<Arc<AppSearchImpl>> {
        self.owner.upgrade().ok_or_else(|| Error::Other(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::InvalidData, "NativeBoundary: original VisibilityStore lost its enclosing AppSearchImpl"))))
    }
    fn request(force_override: bool) -> SetSchemaRequest {
        // Original backend call is not the public Builder: the internal
        // visibility version 2 is supplied directly to AppSearchImpl.
        SetSchemaRequest { schemas: vec![document_owner::schema(), document_owner::permission_schema()],
            visibility: Vec::new(), force_override, version: 2 }
    }
    fn set_latest(&self, migrated: &[Arc<Document>]) -> Result<()> {
        let owner = self.owner()?;
        let result = owner.set_schema(PACKAGE, DATABASE, &Self::request(true), &[])?;
        if !result.success { return Err(Error::app_search(2, result.error_message.as_deref())); }
        for document in migrated {
            let name = native_framework::native_app_search_manager::model::proto_text(&document.id);
            // Original migration publishes the map entry BEFORE put, unlike
            // normal setVisibility. A failed put does not undo this commit.
            lock(&self.documents).insert(name, Arc::clone(document));
            owner.put_document(PACKAGE, DATABASE, document, false)?;
        }
        Ok(())
    }
    pub(crate) fn set_visibility(&self, documents: &[Arc<Document>]) -> Result<()> {
        let owner = self.owner()?;
        for document in documents {
            owner.put_document(PACKAGE, DATABASE, document, false)?;
            lock(&self.documents).insert(native_framework::native_app_search_manager::model::proto_text(&document.id), Arc::clone(document));
        }
        owner.persist(1)
    }
    pub(crate) fn remove_visibility(&self, names: &StringSet) -> Result<()> {
        let owner = self.owner()?;
        for name in names.iter() {
            let removed = lock(&self.documents).remove(name);
            if removed.is_some() {
                match owner.remove_document(PACKAGE, DATABASE, "", name) {
                    Ok(()) => (), Err(error) if error.result_code() == Some(6) => {
                        native_log_output::error_record(0, "AppSearchVisibilityStor",
                            &format!("Cannot find visibility document for {name} to remove."));
                        return Ok(());
                    }, Err(error) => return Err(error),
                }
            }
        }
        Ok(())
    }
    fn migrate_v1(&self) -> Result<Vec<Arc<Document>>> {
        let owner = self.owner()?;
        let mut result = Vec::new();
        for name in owner.all_prefixed_schema_types()? {
            if prefix::package(&name) == PACKAGE { continue; }
            let document = match owner.get_document(PACKAGE, DATABASE, "", &name) {
                Ok(document) => document, Err(error) if error.result_code() == Some(6) => continue,
                Err(error) => return Err(error),
            };
            let mut permissions = Vec::new();
            if let Some(roles) = document.longs("role")? {
                let mut roles = roles.iter().map(|value| *value as i32).collect::<Vec<_>>();
                roles.sort_unstable(); roles.dedup();
                for role in roles { permissions.push(match role { 1 => vec![5], 2 => vec![6], _ => Vec::new() }); }
            }
            if let Some(required) = document.longs("permission")? {
                permissions.push(required.iter().map(|value| *value as i32).collect());
            }
            let names = document.strings("packageName")?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let certs = document.bytes("sha256Cert")?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let packages = if names.len() == certs.len() { names.iter().cloned().zip(certs.iter().cloned()).collect() } else { Vec::new() };
            result.push(document_owner::document(&document.id, &Visibility { schema_type: document.id.clone(),
                displayed_by_system: !document.boolean("notPlatformSurfaceable")?, packages, permission_sets: permissions })?);
        }
        Ok(result)
    }
    fn migrate_v0(&self) -> Result<Vec<Arc<Document>>> {
        let owner = self.owner()?;
        let mut values: ArrayMap<String, Visibility> = ArrayMap::new();
        for (package, databases) in owner.package_databases()?.iter() {
            if package == PACKAGE { continue; }
            for database in databases.iter() {
                let id = format!("uri:{}", prefix::create(package, database));
                let document = match owner.get_document(PACKAGE, DATABASE, "", &id) {
                    Ok(document) => document, Err(error) if error.result_code() == Some(6) => continue,
                    Err(error) => return Err(error),
                };
                if let Some(hidden) = document.strings("notPlatformSurfaceable")? {
                    for name in hidden {
                        let key = native_framework::native_app_search_manager::model::proto_text(name);
                        if !values.contains_key(key.as_str()) { values.insert(key.clone(), Visibility {
                            schema_type: name.clone(), displayed_by_system: true, packages: Vec::new(), permission_sets: Vec::new() }); }
                        values.get_mut(key.as_str()).expect("original inserted migration builder").displayed_by_system = false;
                    }
                }
                if let Some(packages) = document.documents("packageAccessible")? {
                    for package in packages {
                        let schema = package.string("accessibleSchema")?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        let key = native_framework::native_app_search_manager::model::proto_text(schema);
                        if !values.contains_key(key.as_str()) { values.insert(key.clone(), Visibility {
                            schema_type: schema.to_vec(), displayed_by_system: true, packages: Vec::new(), permission_sets: Vec::new() }); }
                        let package_name = package.string("packageName")?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        let cert = package.first_bytes("sha256Cert")?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                        values.get_mut(key.as_str()).expect("original inserted migration builder").packages.push((package_name.to_vec(), cert.to_vec()));
                    }
                }
            }
        }
        values.values().map(|value| document_owner::document(&value.schema_type, value).map_err(Error::Other)).collect()
    }
}
