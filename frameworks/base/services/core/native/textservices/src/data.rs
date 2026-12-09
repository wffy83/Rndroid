// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original per-user TextServicesData, its same Core maps/list and Secure settings.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::textservices::{lock, null, Result};
use native_application_abi::Reference;
use native_array_list_client::ResidentArrayList;
use native_framework::{
    native_content_runtime::NativeContentResolver,
    native_content_settings_client::NativeSettingsIntClient,
    native_context_impl::{NativeApplicationContext, NativeContextPackageManager},
    native_handler_runtime::CallbackFailure,
    native_intent::Intent,
    native_package_client::ServiceResolveInfo,
    native_spell_checker_info::{MetadataContext, MetadataPackageManager, SpellCheckerInfo},
    native_system_resources_client::{PackageResources, XmlResourceParser},
};
use native_hash_map_sdk::HashMap;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex},
};

pub(super) struct TextServicesData {
    user: i32,
    map: HashMap,
    list: ResidentArrayList,
    bind_groups: HashMap,
    context: NativeApplicationContext,
    _resolver: NativeContentResolver,
    settings: NativeSettingsIntClient,
    update_count: Mutex<i32>,
}
impl TextServicesData {
    pub(super) fn new(user: i32, context: &NativeApplicationContext) -> Result<Arc<Self>> {
        let map = HashMap::new()?;
        let list = ResidentArrayList::new()?;
        let bind_groups = HashMap::new()?;
        let resolver = context.content_resolver().map_err(|message| {
            CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Other, message))
        })?;
        let settings = NativeSettingsIntClient::from_resolver(resolver.clone());
        Ok(Arc::new(Self {
            user,
            map,
            list,
            bind_groups,
            context: context.clone(),
            _resolver: resolver,
            settings,
            update_count: Mutex::new(0),
        }))
    }
    pub(super) fn initialize(&self) -> Result<()> {
        self.list.clear()?;
        self.map.clear_objects()?;
        {
            let mut count = lock(&self.update_count);
            *count = count.wrapping_add(1);
        }
        let manager = self
            .context
            .package_manager()
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?
            .ok_or_else(null)?;
        let services = manager.query_intent_services_as_user(
            &Intent {
                action: Some("android.service.textservice.SpellCheckerService".to_owned()),
                ..Default::default()
            },
            0x80,
            self.user,
        )?;
        for service in services {
            let component = native_framework::native_intent::ComponentName::new(
                &service.service.packageName,
                &service.service.className,
            );
            if service.service.permission.as_deref() != Some("android.permission.BIND_TEXT_SERVICE")
            {
                crate::textservices::warn(&format!("Skipping text service {component}: it does not require the permission android.permission.BIND_TEXT_SERVICE"))?;
                continue;
            }
            match SpellCheckerInfo::new(&Context(&self.context), Arc::new(service)) {
                Ok(info) => {
                    if info.subtype_count()? <= 0 {
                        crate::textservices::warn(&format!(
                            "Skipping text service {component}: it does not contain subtypes."
                        ))?;
                        continue;
                    }
                    let reference = info.reference();
                    unsafe {
                        self.list.add_resident(
                            Some(&reference),
                            
                            Arc::as_ptr(&info) as usize as u64,
                        )?;
                    }
                    self.map.put_string(
                        &info.id().to_utf16_vec(),
                        Some(&reference),
                    )?;
                }
                Err(original)
                    if native_framework::native_throwable_sdk::has_catch_membership(
                        &original,
                        native_framework::native_throwable_sdk::CatchMembership::XmlPullParser,
                    ) || native_framework::native_throwable_sdk::has_catch_membership(
                        &original,
                        native_framework::native_throwable_sdk::CatchMembership::IOException,
                    ) =>
                {
                    crate::textservices::warn_cause(
                        &format!("Unable to load the spell checker {component}"),
                        &original,
                    )?;
                }
                Err(original) => return Err(original),
            }
        }
        Ok(())
    }
    pub(super) fn current(&self) -> Result<Option<Arc<SpellCheckerInfo>>> {
        let id = self
            .settings
            .secure_string_for_user("selected_spell_checker", self.user)?
            .unwrap_or_default();
        if id.is_empty() {
            return Ok(None);
        }
        let value = self
            .map
            .get_string(&id.to_utf16_vec())?;
        value
            .as_ref()
            .map(|reference| unsafe { SpellCheckerInfo::from_reference(reference) })
            .transpose()
    }
    pub(super) fn enabled(&self) -> Result<bool> {
        Ok(self
            .settings
            .secure_for_user("spell_checker_enabled", 1, self.user)?
            == 1)
    }
    pub(super) fn set_current(&self, info: Option<&SpellCheckerInfo>) -> Result<()> {
        self.settings.secure_put_string_for_user(
            "selected_spell_checker",
            Some(info.map_or("", SpellCheckerInfo::id)),
            self.user,
        )?;
        self.settings
            .secure_put_int_for_user("selected_spell_checker_subtype", 0, self.user)?;
        Ok(())
    }
    pub(super) fn available_system(&self) -> Result<ResidentArrayList> {
        let selected = ResidentArrayList::new()?;
        let iterator = self.list.iterator()?;
        while iterator.has_next()? {
            let value = unsafe { iterator.next_resident()? }.ok_or_else(null)?;
            let info = unsafe { SpellCheckerInfo::from_reference(value.as_reference()) }?;
            if info.is_system() {
                unsafe {
                    selected.add_resident(
                        Some(value.as_reference()),
                        
                        value.original_identity(),
                    )?;
                }
            }
        }
        Ok(selected)
    }
    pub(super) fn unbind_all(&self) -> Result<()> {
        // This cold group never executes getSpellCheckerService/bind. A real
        // nonempty session map must not be silently discarded as an empty map.
        if !self.bind_groups.string_keys()?.is_empty() {
            return Err(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "TextServices existing spell-checker session unbind is outside the cold group",
            )));
        }
        self.bind_groups.clear_objects()
    }
    pub(super) fn reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_raw_parts(
            Arc::into_raw(self.clone()).cast(),
            retain,
            release,
        ) }
    }
    pub(super) unsafe fn from_reference(reference: &Reference) -> Arc<Self> {
        Arc::increment_strong_count(reference.as_ptr().cast::<Self>());
        Arc::from_raw(reference.as_ptr().cast::<Self>())
    }
}
// API: M:android.util.SparseArray#put(int,E)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::<TextServicesData>::increment_strong_count(data.cast());
}
// API: M:android.util.SparseArray#get(int)
unsafe extern "C" fn release(data: *const c_void) {
    Arc::<TextServicesData>::decrement_strong_count(data.cast());
}

struct Context<'a>(&'a NativeApplicationContext);
impl MetadataContext for Context<'_> {
    fn package_manager(&self) -> Result<Option<Box<dyn MetadataPackageManager>>> {
        Ok(self
            .0
            .package_manager()
            .map_err(native_framework::native_binder_failure_sdk::status_to_callback_failure)?
            .map(|value| Box::new(Manager(value)) as Box<dyn MetadataPackageManager>))
    }
}
struct Manager(NativeContextPackageManager);
impl MetadataPackageManager for Manager {
    fn load_service_xml_metadata(
        &self,
        service: &ServiceResolveInfo,
        name: &str,
    ) -> Result<Option<XmlResourceParser>> {
        self.0.load_service_xml_metadata(service, name)
    }
    fn resolved_service_resources(&self, service: &ServiceResolveInfo) -> Result<PackageResources> {
        self.0.resolved_service_resources(service)
    }
}
