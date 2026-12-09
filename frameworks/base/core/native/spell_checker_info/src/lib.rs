// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/textservice/SpellCheckerInfo.java
// Copyright (C) 2011 The Android Open Source Project

//! Original SpellCheckerInfo XML metadata constructor, without loading a spelling APP.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
mod subtype;
use native_application_abi::Reference;
use native_array_list_client::ResidentArrayList;
use native_handler_runtime::CallbackFailure;
use crate::native_package_client::ServiceResolveInfo;
use native_system_resources_client::{
    PackageResources, ResourceReadError, Resources, XmlResourceParser,
};
use std::{ffi::c_void, sync::Arc};
pub use subtype::SpellCheckerSubtype;
type Result<T> = std::result::Result<T, CallbackFailure>;
mod r {
    include!(concat!(env!("OUT_DIR"), "/spell_checker_resource_ids.rs"));
}

/// Same queried ApplicationPackageManager, with no second PM/resource cache.
pub trait MetadataPackageManager {
    /// Original ServiceInfo.loadXmlMetaData on the same returned ServiceInfo.
    fn load_service_xml_metadata(
        &self,
        service: &ServiceResolveInfo,
        name: &str,
    ) -> Result<Option<XmlResourceParser>>;
    /// Original getResourcesForApplication on that ServiceInfo's ApplicationInfo.
    fn resolved_service_resources(&self, service: &ServiceResolveInfo) -> Result<PackageResources>;
}
/// Constructor-only dependency inversion for this original Context's virtual getter.
pub trait MetadataContext {
    /// Evaluated before the original XML try/catch/finally.
    fn package_manager(&self) -> Result<Option<Box<dyn MetadataPackageManager>>>;
}
/// Same immutable metadata object shared by the original list and ID map.
#[repr(C)]
pub struct SpellCheckerInfo {
    declaring: &'static str,
    service: Arc<ServiceResolveInfo>,
    id: String,
    label: i32,
    settings_activity: Option<String>,
    subtypes: ResidentArrayList,
}
fn xml(message: &str) -> CallbackFailure {
    match crate::native_xml::into_uncaught(crate::native_xml::xml_parser_exception(message)) {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(original) => CallbackFailure::new(original),
    }
}
fn resource(error: ResourceReadError) -> CallbackFailure {
    error.into_callback_failure()
}
impl SpellCheckerInfo {
    /// Original Context/ResolveInfo constructor and its broad Exception catch before finally.
    pub fn new(
        context: &dyn MetadataContext,
        service: Arc<ServiceResolveInfo>,
    ) -> Result<Arc<Self>> {
        // The instance field initializer runs before the constructor body.
        let subtypes = ResidentArrayList::new()?;
        let id = crate::native_intent::ComponentName::new(
            &service.service.packageName,
            &service.service.className,
        )
        .flatten_to_short_string();
        let manager = context.package_manager()?;
        let mut parser = None;
        let parsed = (|| -> Result<_> {
            let manager = manager
                .as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            parser = manager.load_service_xml_metadata(&service, "android.view.textservice.scs")?;
            let parser = parser
                .as_mut()
                .ok_or_else(|| xml("No android.view.textservice.scs meta-data"))?;
            let resources = Resources::from_package(manager.resolved_service_resources(&service)?);
            let first = loop {
                let event = parser.next_event_classified().map_err(resource)?;
                if event.event_type == 1 || event.event_type == 2 {
                    break event;
                }
            };
            if first.name.as_deref() != Some("spell-checker") {
                return Err(xml("Meta-data does not start with spell-checker tag"));
            }
            let mut array = resources.obtain_attributes(parser, &r::SPELLCHECKER)?;
            let label = array.get_resource_id_classified(r::SPELLCHECKER_LABEL, 0)?;
            let settings = array.get_string_classified(r::SPELLCHECKER_SETTINGSACTIVITY)?;
            array.recycle_classified()?;
            loop {
                let event = parser.next_event_classified().map_err(resource)?;
                if (event.event_type == 3 && event.depth <= first.depth) || event.event_type == 1 {
                    break;
                }
                if event.event_type != 2 {
                    continue;
                }
                if event.name.as_deref() != Some("subtype") {
                    return Err(xml(
                        "Meta-data in spell-checker does not start with subtype tag",
                    ));
                }
                let mut array = resources.obtain_attributes(parser, &r::SPELLCHECKER_SUBTYPE)?;
                let subtype = SpellCheckerSubtype::new(
                    array.get_resource_id_classified(r::SPELLCHECKER_SUBTYPE_LABEL, 0)?,
                    array.get_string_classified(r::SPELLCHECKER_SUBTYPE_SUBTYPELOCALE)?,
                    array.get_string_classified(r::SPELLCHECKER_SUBTYPE_LANGUAGETAG)?,
                    array.get_string_classified(r::SPELLCHECKER_SUBTYPE_SUBTYPEEXTRAVALUE)?,
                    array.get_int_classified(r::SPELLCHECKER_SUBTYPE_SUBTYPEID, 0)?,
                );
                array.recycle_classified()?;
                let reference = subtype.reference();
                // Declaring code is the process-resident Framework image, not
                // an APP image or a synthetic strong Context capture.
                unsafe {
                    subtypes.add_resident(
                        Some(&reference),
                        Arc::as_ptr(&subtype) as usize as u64,
                    )?;
                }
            }
            Ok((label, settings))
        })();
        let parsed = match parsed {
            Err(original) if native_throwable_sdk::is_exception(&original) => {
                let rendered = native_throwable_sdk::callback_failure_to_string(&original);
                match rendered {
                    Ok(rendered) => {
                        let mut message = "Caught exception: ".to_utf16_vec();
                        message.extend(rendered);
                        crate::native_log_output::error_nullable(
                            crate::native_log_output::SYSTEM,
                            Some(&"SpellCheckerInfo".to_utf16_vec()),
                            Some(&message),
                        )
                        .map(|_| ())
                        .and_then(|_| {
                            Err(xml(&format!(
                                "Unable to create context for: {}",
                                service.service.packageName
                            )))
                        })
                    }
                    Err(error) => Err(error),
                }
            }
            other => other,
        };
        if let Some(parser) = parser.as_mut() {
            parser.close();
        }
        let (label, settings_activity) = parsed?;
        Ok(Arc::new(Self {
            declaring: "android.view.textservice.SpellCheckerInfo",
            service,
            id,
            label,
            settings_activity,
            subtypes,
        }))
    }
    /// Original ID computed from the same queried ServiceInfo.
    pub fn id(&self) -> &str {
        &self.id
    }
    /// Original package name, not a subsequent package lookup.
    pub fn package_name(&self) -> &str {
        &self.service.service.packageName
    }
    /// Original FLAG_SYSTEM on the same queried ApplicationInfo.
    pub fn is_system(&self) -> bool {
        self.service.applicationFlags & 1 != 0
    }
    /// Original label resource ID; discovery does not resolve its text.
    pub fn label(&self) -> i32 {
        self.label
    }
    /// Original nullable settings activity, not instantiated by the service.
    pub fn settings_activity(&self) -> Option<&str> {
        self.settings_activity.as_deref()
    }
    /// Original Core list size.
    pub fn subtype_count(&self) -> Result<i32> {
        self.subtypes.size()
    }
    /// Returns the same original subtype allocation at its checked index.
    pub fn subtype_at(&self, index: i32) -> Result<Arc<SpellCheckerSubtype>> {
        unsafe {
            self.subtypes
                .get_resident(index)?
                .map(|loan| SpellCheckerSubtype::from_reference(loan.as_reference()))
                .transpose()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)
        }
    }
    /// Strong same-object reference for the original service's Core collections.
    pub fn reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(
            Arc::into_raw(self.clone()).cast(),
            retain,
            release, REFERENCE_CLASS.identity()) }
    }
    /// Retains a same-class reference returned by those collections.
    /// # Safety
    /// Input is a live canonical reference emitted by this actual Info constructor.
    pub unsafe fn from_reference(reference: &Reference) -> Result<Arc<Self>> {
        if !reference.has_class(REFERENCE_CLASS.identity())
        {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "SpellCheckerInfo issuer mismatch",
            )));
        }
        if *reference.as_ptr().cast::<&'static str>() != "android.view.textservice.SpellCheckerInfo" {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "SpellCheckerInfo declaration mismatch",
            )));
        }
        Arc::increment_strong_count(reference.as_ptr().cast::<Self>());
        Ok(Arc::from_raw(reference.as_ptr().cast::<Self>()))
    }
}
// API: M:android.view.textservice.TextServicesManager#getCurrentSpellCheckerInfo()
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::<SpellCheckerInfo>::increment_strong_count(data.cast());
}
// API: M:android.view.textservice.TextServicesManager#getCurrentSpellCheckerInfo()
unsafe extern "C" fn release(data: *const c_void) {
    Arc::<SpellCheckerInfo>::decrement_strong_count(data.cast());
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
