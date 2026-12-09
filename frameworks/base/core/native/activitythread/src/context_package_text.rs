// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! ApplicationPackageManager.getText's original process-wide weak String cache and catches.
//! Current selected CharSequence transport is plain UTF-16; spans remain outside this projection.
#[cfg(native_framework_libcore)]
use crate::native_activity_info_config;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::NativeContextPackageManager;
use native_handler_runtime::CallbackFailure;
use native_throwable_text_abi::CatchMembership;
use std::{collections::BTreeMap, sync::{Arc, Mutex, Weak}};
use native_monitor_client::Monitor;

type Text = Arc<Vec<u16>>;
type ResourceName = (Vec<u16>, u32);
static STRING_CACHE: Mutex<BTreeMap<ResourceName, Weak<Vec<u16>>>> = Mutex::new(BTreeMap::new());
// Original ApplicationPackageManager.sSync, shared by icon AND String cache
// operations. A getCachedIcon newDrawable callback may reenter either API.
static CACHE_MONITOR: once_cell::sync::Lazy<Monitor> = once_cell::sync::Lazy::new(Monitor::new);
pub(super) fn cache_monitor() -> &'static Monitor { &CACHE_MONITOR }

/// Original ApplicationPackageManager.configurationChanged at ActivityThread's call point.
/// This clears the same sStringCache; it does not add generation keys or another cache owner.
pub fn application_package_manager_configuration_changed() {
    let _sync = cache_monitor().enter();
    super::package_icons::clear_icon_cache();
    let retired = std::mem::take(&mut *STRING_CACHE.lock().unwrap_or_else(|error| error.into_inner()));
    drop(retired);
}

struct ExceptionLease(native_thread_client::UncaughtFailure);
impl Drop for ExceptionLease {
    fn drop(&mut self) {
        if !self.0.error.payload.is_null() {
            if let Some(destroy) = self.0.error.destroy { unsafe { destroy(self.0.error.payload); } }
        }
    }
}

fn caught_runtime(error: &CallbackFailure) -> Option<ExceptionLease> {
    let lease = error.uncaught().map(ExceptionLease)?;
    let view = lease.0.readout;
    (!view.context.is_null() && view.operations.runtime_exception && !view.operations.java_error)
        .then_some(lease)
}

fn log_runtime_utf16(package: &[u16], id: u32, view: native_throwable_print_abi::BorrowedException)
    -> Result<(), CallbackFailure> {
    let tag: Vec<u16> = "PackageManager".to_utf16_vec();
    let mut message: Vec<u16> = format!("Failure retrieving text 0x{id:x} in package ")
        .to_utf16_vec();
    message.extend_from_slice(package);
    unsafe { crate::native_log_output::write_exception_utf16(crate::native_log_output::MAIN, 5, &tag, &message, view) }
        .map_err(|failure| {
            #[cfg(target_os = "android")]
            let failure = crate::native_log_output::LogPrintFailure::into_callback_failure(failure);
            #[cfg(not(target_os = "android"))]
            let failure = CallbackFailure::new(crate::native_log_wtf::LogPrintFailure::from(failure));
            failure
        })?;
    Ok(())
}

fn resource_failure(mut error: native_system_resources_client::ResourceReadError) -> CallbackFailure {
    if let Some(original) = error.original.take() {
        native_binder_death::failure::status_to_callback_failure(
            binder::Status::from(binder::StatusCode::UNKNOWN_ERROR).with_local_exception(original))
    } else { CallbackFailure::new(error) }
}

pub(super) fn trim(value: &[u16]) -> Vec<u16> {
    // Java String.trim uses UTF-16 units <= U+0020, not Rust's Unicode whitespace set.
    let start = value.iter().position(|unit| *unit > 0x20).unwrap_or(value.len());
    let end = value.iter().rposition(|unit| *unit > 0x20).map_or(start, |index| index + 1);
    value[start..end].to_vec()
}

impl NativeContextPackageManager {
    /// ActivityInfo.loadLabel for AppWidget's same Package-issued receiver.
    /// This is ComponentInfo's label fallback, NOT ResolveInfo's filter label.
    pub fn resolved_widget_receiver_label(&self,
        info: &crate::native_appwidget_manager_client::provider_info::ProviderActivityInfo)
        -> Result<Option<Text>, CallbackFailure> {
        generated_widget_receiver_label(Some(self), info)
    }
    /// ActivityInfo.loadLabel on the launch query's actual Component/ApplicationInfo.
    /// Resource lookup retains that same Computer snapshot, not a second PM query.
    pub fn resolved_activity_label(&self, info: &crate::native_package_manager_internal_client::ResolvedActivity)
        -> Result<Option<Text>, CallbackFailure> {
        let safe = crate::native_package_item_info::safe_labels_forced()
            && crate::native_activity_thread_package_manager::current_activity_thread()
                .and_then(|current| current.package_name()).as_deref()
                != Some(info.package_name.as_str());
        let label = if let Some(label) = info.activity_non_localized_label.as_ref() {
            Some(Arc::new(label.to_utf16_vec()))
        } else if info.activity_label_resource_id != 0 {
            self.text_for_resolved_application(&info.package_name,
                info.activity_label_resource_id, &info.application_resources)?
        } else { None };
        let label = match label {
            Some(label) => label,
            None => {
                if let Some(label) = info.application_non_localized_label.as_ref() {
                    Arc::new(label.to_utf16_vec())
                } else if info.application_label_resource_id != 0 {
                    self.text_for_resolved_application(&info.package_name,
                        info.application_label_resource_id, &info.application_resources)?
                        .unwrap_or_else(|| Arc::new(info.class_name.to_utf16_vec()))
                } else { Arc::new(info.class_name.to_utf16_vec()) }
            }
        };
        let label = crate::native_package_item_info::finish_component_label(&label, safe)
            .map_err(super::super::context_failure::boundary)?;
        Ok(Some(Arc::new(label)))
    }

    /// getText(package,id,appInfo) with the actual query's same non-null ApplicationInfo.
    /// The weak entry cannot keep resource text alive after its last real CharSequence reader.
    pub fn text_for_resolved_application(&self, package: &str, id: u32,
        info: &crate::native_package_client::ApplicationResources) -> Result<Option<Text>, CallbackFailure> {
        let mut buffer = [0; 64];
        self.text_for_resolved_application_utf16(&native_utf16::encode_utf16_in(package, &mut buffer), id, info)
    }
    /// The same getText/package cache with Java String units. LauncherActivityInfo
    /// must not round-trip a component's received String through a UTF-8 key.
    pub fn text_for_resolved_application_utf16(&self, package: &[u16], id: u32,
        info: &crate::native_package_client::ApplicationResources) -> Result<Option<Text>, CallbackFailure> {
        let key = (package.to_vec(), id);
        {
            let _sync = cache_monitor().enter();
            let mut cache = STRING_CACHE.lock().unwrap_or_else(|error| error.into_inner());
            if let Some(entry) = cache.get(&key) {
                if let Some(text) = entry.upgrade() { return Ok(Some(text)); }
                cache.remove(&key);
            }
        }
        let result = (|| {
            let resources = self.resources_for_resolved_application(info)?;
            native_system_resources_client::Resources::from_package(resources).text(id).map_err(resource_failure)
        })();
        match result {
            Ok(text) => {
                let text = Arc::new(text);
                let _sync = cache_monitor().enter();
                let retired = STRING_CACHE.lock().unwrap_or_else(|error| error.into_inner())
                    .insert(key, Arc::downgrade(&text));
                drop(retired);
                Ok(Some(text))
            }
            Err(error) if native_throwable_sdk::has_catch_membership(&error, CatchMembership::NameNotFound) => {
                crate::native_log_output::warning(crate::native_log_output::MAIN, "PackageManager",
                    &format!("Failure retrieving resources for {}", info.packageName));
                Ok(None)
            }
            Err(error) => {
                if let Some(lease) = caught_runtime(&error) {
                    log_runtime_utf16(package, id, lease.0.readout)?;
                    Ok(None)
                } else { Err(error) }
            }
        }
    }

    /// ResolveInfo.loadLabel and its ComponentInfo.loadUnsafeLabel virtual branch. The
    /// selected filter/service/Application labels all belong to the same Computer snapshot.
    pub fn resolved_service_label(&self, service: &crate::native_package_client::ServiceResolveInfo)
        -> Result<Option<Text>, CallbackFailure> {
        if let Some(intent_match) = &service.intentMatch {
            if let Some(text) = &intent_match.nonLocalizedLabel {
                return Ok(Some(Arc::new(text.to_utf16_vec())));
            }
            // The implicit query leaves ResolveInfo.resolvePackageName null, so the
            // selected filter label uses the same ComponentInfo ApplicationInfo.
            if intent_match.labelResourceId != 0 {
                if let Some(text) = self.text_for_resolved_application(&service.service.packageName,
                    intent_match.labelResourceId as u32, &service.applicationResources)? {
                    return Ok(Some(Arc::new(trim(&text))));
                }
            }
        }
        // Original loadLabel evaluates FORCE_SAFE_LABELS/currentPackage before loadUnsafeLabel.
        let safe = crate::native_package_item_info::safe_labels_forced()
            && crate::native_activity_thread_package_manager::current_activity_thread()
                .and_then(|current| current.package_name()).as_deref()
                != Some(service.service.packageName.as_str());
        let unsafe_label = if let Some(label) = service.serviceNonLocalizedLabel.as_ref() {
            Some(Arc::new(label.clone()))
        } else if service.serviceLabelResourceId != 0 {
            self.text_for_resolved_application(&service.service.packageName,
                service.serviceLabelResourceId as u32, &service.applicationResources)?
        } else { None };
        let unsafe_label = match unsafe_label {
            Some(label) => label,
            None => {
                if let Some(label) = &service.applicationDeclaration.nonLocalizedLabel {
                    Arc::new(label.to_utf16_vec())
                } else if service.applicationDeclaration.labelResourceId != 0 {
                    match self.text_for_resolved_application(&service.service.packageName,
                        service.applicationDeclaration.labelResourceId as u32, &service.applicationResources)? {
                        Some(label) => label,
                        None => Arc::new(service.service.className.to_utf16_vec()),
                    }
                } else { Arc::new(service.service.className.to_utf16_vec()) }
            }
        };
        let label = crate::native_package_item_info::finish_component_label(&unsafe_label, safe)
            .map_err(super::super::context_failure::boundary)?;
        Ok(Some(Arc::new(trim(&label))))
    }
}

/// The same received widget ActivityInfo loadLabel virtual branch. A null
/// PackageManager is dereferenced only by loadSafeLabel's original precheck
/// or an actual getText, not before a nonlocalized/ordinary fallback label.
pub(super) fn generated_widget_receiver_label(manager: Option<&NativeContextPackageManager>,
    info: &crate::native_appwidget_manager_client::provider_info::ProviderActivityInfo)
    -> Result<Option<Text>, CallbackFailure> {
    let package=info.component.package_utf16();
    let safe=crate::native_package_item_info::safe_labels_forced()
        && crate::native_activity_thread_package_manager::current_activity_thread()
            .and_then(|current|current.package_name())
            .map(|value|value.to_utf16_vec()).as_deref()!=Some(package);
    if safe{manager.ok_or_else(native_throwable_sdk::null_pointer_failure)?;}
    let text=|id:i32|->Result<Option<Text>,CallbackFailure>{
        manager.ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .text_for_resolved_application_utf16(package,id as u32,&info.application_resources)
    };
    let label=if let Some(label)=info.nonlocalized_label.as_ref(){Some(label.clone())}
        else if info.label_resource!=0{text(info.label_resource)?}else{None};
    let label=match label{
        Some(label)=>label,
        None=>if let Some(label)=info.application_nonlocalized_label.as_ref(){label.clone()}
            else if info.application_label_resource!=0{
                text(info.application_label_resource)?
                    .unwrap_or_else(||Arc::new(info.component.class_utf16().to_vec()))
            }else{Arc::new(info.component.class_utf16().to_vec())},
    };
    if !safe&&label.len()<=1000{return Ok(Some(label));}
    crate::native_package_item_info::finish_component_label(&label,safe)
        .map(|label|Some(Arc::new(label))).map_err(super::super::context_failure::boundary)
}

/// ComponentInfo.loadUnsafeLabel followed by PackageItemInfo.loadLabel on the
/// same received ActivityInfo/ApplicationInfo. The nullable PM is dereferenced
/// only at the original calls (or the safe-label precondition), not at entry.
pub(super) fn generated_activity_label(manager: Option<&NativeContextPackageManager>,
    info: &native_activity_info_config::Utf16ActivityInfo) -> Result<Option<Text>, CallbackFailure> {
    let package = info.original_package_name().map(Vec::as_slice);
    let safe = crate::native_package_item_info::safe_labels_forced()
        && crate::native_activity_thread_package_manager::current_activity_thread()
            .and_then(|current| current.package_name())
            .map(|name| name.to_utf16_vec()).as_deref() != package;
    if safe { manager.ok_or_else(native_throwable_sdk::null_pointer_failure)?; }
    let application = info.original_application_info();
    let application_fields = application.generated_fields().expect("received package ApplicationInfo");
    let get_text = |id: i32| -> Result<Option<Text>, CallbackFailure> {
        let manager = manager.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let resources = application_fields.resources.as_ref().ok_or_else(||
            super::super::context_failure::boundary("received ApplicationInfo resource fields are unavailable"))?;
        manager.text_for_resolved_application_utf16(package.expect("received package ActivityInfo"), id as u32, resources)
    };
    let label = if let Some(label) = info.non_localized_label() { Some(Arc::new(label.clone())) }
        else if info.label_resource_id() != 0 { get_text(info.label_resource_id())? }
        else { None };
    let label = match label {
        Some(label) => Some(label),
        None => if let Some(label) = application_fields.non_localized_label.as_ref() {
            Some(Arc::new(label.clone()))
        } else if application_fields.label_resource_id != 0 {
            get_text(application_fields.label_resource_id)?
                .or_else(|| info.original_name().cloned().map(Arc::new))
        } else { info.original_name().cloned().map(Arc::new) },
    };
    let Some(label) = label else {
        return if safe { Err(native_throwable_sdk::null_pointer_failure()) } else { Ok(None) };
    };
    if !safe && label.len() <= 1000 { return Ok(Some(label)); }
    crate::native_package_item_info::finish_component_label(&label, safe)
        .map(|label| Some(Arc::new(label))).map_err(super::super::context_failure::boundary)
}

/// Original PackageItemInfo.loadLabel/loadUnsafeLabel on an ApplicationInfo.
/// Its resource-only branch trims the returned String before safe/max-length
/// processing; nonlocalized and name fallbacks do not acquire a Resources.
pub(super) fn generated_application_label(manager:Option<&NativeContextPackageManager>,
    info:&native_application_info_client::ApplicationInfo)->Result<Option<Text>,CallbackFailure>{
    let fields=info.generated_fields().expect("received ApplicationInfo");
    application_label_fields(manager, Some(&fields.package_name), fields.name.as_deref(),
        fields.label_resource_id, fields.non_localized_label.as_deref(), fields.resources.as_ref())
}

impl NativeContextPackageManager {
    /// The same PackageItemInfo.loadLabel body on the fields retained by AMS's original
    /// ApplicationInfo. No new ApplicationInfo or later Package snapshot is produced.
    /// Same original loadLabel on the supplied ApplicationInfo, retaining its actual fields.
    pub fn application_label_for_info(&self, info: &native_application_info_client::ApplicationInfo)
        -> Result<Option<Text>, CallbackFailure> {
        generated_application_label(Some(self), info)
    }
    pub fn application_label_for_process(&self,
        fields: &native_application_info_client::ApplicationLabelFields)
        -> Result<Option<Text>, CallbackFailure> {
        application_label_fields(Some(self), fields.package_name.as_deref(), fields.name.as_deref(),
            fields.label_resource_id, fields.non_localized_label.as_deref(), fields.resources.as_ref())
    }
}

fn application_label_fields(manager:Option<&NativeContextPackageManager>, package:Option<&[u16]>,
    name:Option<&[u16]>, label_resource_id:i32, non_localized_label:Option<&[u16]>,
    resources:Option<&native_package_permission_controller_aidl::aidl::com::android::server::pm::nativepackage::
        NativeApplicationResources::NativeApplicationResources>) -> Result<Option<Text>,CallbackFailure> {
    let safe=crate::native_package_item_info::safe_labels_forced()
        &&crate::native_activity_thread_package_manager::current_activity_thread().and_then(|current|current.package_name())
            .map(|name|name.to_utf16_vec()).as_deref()!=package;
    if safe{manager.ok_or_else(native_throwable_sdk::null_pointer_failure)?;}
    let label=if let Some(label)=non_localized_label{Some(Arc::new(label.to_vec()))}
        else if label_resource_id!=0{
            let manager=manager.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let resources=resources.ok_or_else(||super::super::context_failure::boundary(
                "received ApplicationInfo resource fields are unavailable"))?;
            manager.text_for_resolved_application_utf16(package.ok_or_else(native_throwable_sdk::null_pointer_failure)?,label_resource_id as u32,resources)?
                .map(|label|Arc::new(trim(&label)))
        }else{None};
    let label=match label { Some(label)=>label,
        None=>match name.or(package) { Some(value)=>Arc::new(value.to_vec()), None=>return if safe {
            Err(native_throwable_sdk::null_pointer_failure()) } else { Ok(None) } } };
    if !safe&&label.len()<=1000{return Ok(Some(label));}
    crate::native_package_item_info::finish_component_label(&label,safe)
        .map(|label|Some(Arc::new(label))).map_err(super::super::context_failure::boundary)
}
