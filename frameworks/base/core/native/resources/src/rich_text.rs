// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original StringBlock's two static Android lookups at their actual applyStyles
//! points. This unit has no cache, registry, default Context or source override.
#[cfg(native_framework_libcore)]
use crate::native_activity_info_config;
#[cfg(native_framework_libcore)]
use crate::native_integer;
#[cfg(not(native_framework_libcore))]
use native_integer_client as native_integer;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[cfg(native_framework_libcore)]
use crate::native_framework_resources;
use crate::native_apk_assets::{ApkAssetsArray, StringBlockResources, StringBlockSystemResources};
use native_color_state_list_client::ColorStateList;
use native_handler_runtime::CallbackFailure;
use native_framework_resources::ResourceAssets;
use crate::native_spannable::{TextLease, TextRef};
use std::sync::Arc;
use std::ffi::{c_char, c_void};

// Frame's original AssetManager.getResourceValue/getResourceText callers share
// this JNI-replacement leaf, not a stateless APP client rlib or SDK.
fn resource_value_fields(assets: &ResourceAssets, id: u32, resolve: bool)
    -> Result<Option<[u32; 6]>, native_framework_resources::PackageResourcesError> {
    extern "C" {
        // ABI-INTEROP: NativeGetResourceValue
        fn native_resource_manager_get_resource_fields(manager: *const c_void,
            id: u32, density: u16, resolve: bool,
            receive: unsafe extern "C" fn(*mut c_void, i32, u8, u32, u32, u32, u16, *const c_char) -> bool,
            output: *mut c_void) -> bool;
    }
    // ABI-INTEROP: NativeGetResourceValue
    unsafe extern "C" fn receive(output: *mut c_void, cookie: i32, data_type: u8,
        data: u32, id: u32, configurations: u32, density: u16, _string: *const c_char) -> bool {
        unsafe { *output.cast::<Option<[u32; 6]>>() = Some([u32::from(data_type),
            data, cookie as u32, id, configurations, u32::from(density)]) };
        true
    }
    unsafe { assets.with_live_asset_manager(|manager| {
        let mut value = None;
        if native_resource_manager_get_resource_fields(manager, id, 0, resolve,
            receive, (&mut value as *mut Option<[u32; 6]>).cast()) { Ok(value) }
        else { Ok(None) }
    }) }
}

pub(crate) struct ResourcesForStringBlock;
impl StringBlockResources for ResourcesForStringBlock {
    fn font_weight_adjustment(&self) -> Result<i32, CallbackFailure> {
        let application = crate::native_activity_thread_package_manager::current_application_lease()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let object = application.application_object();
        let result = (|| {
            let application = crate::native_application_activity_facet::activity_application_from_owner(object.owner())?;
            let resources = application.application_resources()?
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let configuration = resources.configuration()?;
            let configuration = crate::native_configuration::ConfigurationReference::from_borrowed_reference(
                configuration.as_reference())?;
            Ok(configuration.with_fields_mut(|fields| fields.font_weight_adjustment))
        })();
        // The actual allocating Application and independent image remain live
        // through any returned callback readout and its final release.
        result
    }
    fn system_resources(&self) -> Result<Arc<dyn StringBlockSystemResources>, CallbackFailure> {
        Ok(super::ensure_system()?)
    }
}

impl StringBlockSystemResources for super::SystemResources {
    fn identifier(&self, name: &[u16]) -> Result<u32, CallbackFailure> {
        let identifier = match native_integer::parse_int(Some(name)) {
            Ok(value) => value as u32,
            Err(cause) if native_throwable_sdk::is_exception(&cause) => {
                let assets = ResourceAssets::from(self.assets.clone());
                assets.named_identifier_units(name, &[99,111,108,111,114],
                    &[97,110,100,114,111,105,100]).map_err(super::package_resources::resource_failure)?
            }
            Err(cause) => return Err(cause),
        };
        Ok(identifier)
    }
    fn color_state_list(&self, identifier: u32) -> Result<ColorStateList, CallbackFailure> {
        let value = self.assets.resolve_resource(identifier, 0, true)
            .map_err(super::package_resources::resource_failure)?;
        self.load_color(&value).map_err(super::package_resources::resource_failure)
    }
}

pub(crate) fn pool_text(assets: &ResourceAssets, cookie: i32, index: u32)
    -> Result<Option<TextLease>, CallbackFailure> {
    let array = assets.apk_assets().ok_or_else(|| CallbackFailure::new(
        std::io::Error::new(std::io::ErrorKind::InvalidData,
            "original AssetManager.mApkAssets field was not issued")))?;
    let array = ApkAssetsArray::from_reference(array.owner_reference())?;
    // AssetManager.getPooledStringForCookie indexes its original mApkAssets
    // after the bridge's existing Java-cookie +1 conversion was removed.
    let apk = array.assets().get(cookie as usize).ok_or_else(||
        native_throwable_sdk::array_index_out_of_bounds_message(Some(
            &format!("length={}; index={cookie}", array.assets().len()).to_utf16_vec())))?;
    // Actual mApkAssets retains the original unopened-by-clients ApkAssets;
    // no close operation is published through this ResourceAssets projection.
    unsafe { apk.string_from_pool(index as i32, &ResourcesForStringBlock) }
}

// A same-owner capture of the actual nullable TypedValue.string field. The
// low-level AssetManager storage never interprets its Rust text allocation.
struct ValueText(TextRef);

pub(crate) fn get_value(assets: &ResourceAssets, id: u32, resolve: bool,
    output: &std::sync::Mutex<crate::native_typed_value_owner::TypedValue>)
    -> Result<(), CallbackFailure> {
    // Up to two original field replacements, retained until the original
    // AssetManager monitor and destination field guards have both ended.
    let mut retired = [None, None];
    let mut loaded_text = None;
    let result = assets.with_asset_monitor(|| -> Result<bool, CallbackFailure> {
        let Some(fields) = resource_value_fields(assets, id, resolve)
            .map_err(super::package_resources::resource_failure)? else { return Ok(false); };
        let previous_string = {
            let mut value = output.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // Original native CopyValue, in field-write order. Missing lookups
            // above leave the caller's previous TypedValue completely unchanged.
            value.data_type = fields[0] as i32;
            value.asset_cookie = if fields[2] == u32::MAX { -1 }
                else { (fields[2] as i32).wrapping_add(1) };
            value.data = fields[1] as i32;
            let previous = value.string.take();
            value.resource_id = fields[3] as i32;
            value.changing_configurations = fields[4] as i32;
            value.density = fields[5] as i32;
            // CopyValue does not write TypedValue.sourceResourceId.
            previous
        };
        retired[0] = previous_string;
        let cookie = if fields[2] == u32::MAX { -1 }
            else { (fields[2] as i32).wrapping_add(1) };
        if cookie <= 0 { return Ok(false); }
        let string_index = {
            let mut value = output.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            value.changing_configurations = native_activity_info_config::from_native(
                value.changing_configurations as u32) as i32;
            if value.data_type == 3 { Some(value.data as u32) } else { None }
        };
        if let Some(index) = string_index {
            // Preserve the same original pool, Java monitor, reentry and failure
            // prefix. No output/native-pointer storage loan crosses StringBlock.
            match pool_text(assets, fields[2] as i32, index)? {
                Some(text) => {
                    let replacement = text.resident();
                    // Even if another caller replaces the just-written field,
                    // this temporary cannot become the final text release under
                    // AssetManager's still-held monitor.
                    loaded_text = Some(text);
                    let old = {
                        let mut value = output.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        std::mem::replace(&mut value.string, Some(replacement))
                    };
                    retired[1] = old;
                },
                None => {
                    let old = output.lock().unwrap_or_else(std::sync::PoisonError::into_inner).string.take();
                    retired[1] = old;
                    return Ok(false);
                }
            }
        }
        Ok(true)
    });
    drop(retired);
    drop(loaded_text);
    let found = result.map_err(super::package_resources::resource_failure)??;
    if found { Ok(()) } else {
        Err(super::preload_read_failure(native_framework_resources::PackageResourcesError::NotFound(
            format!("Resource ID #0x{id:x}"))))
    }
}

pub(crate) fn resource_text(assets: &ResourceAssets, id: u32)
    -> Result<Option<TextLease>, CallbackFailure> {
    assets.with_text_value(|value| {
        let Some(fields) = resource_value_fields(assets, id, true)
            .map_err(super::package_resources::resource_failure)? else { return Ok(None); };
        let old_string = unsafe { value.with_fields(|value| {
            // Native CopyValue prefix, including mString=null before resId.
            value.data_type = fields[0] as i32;
            value.asset_cookie = if fields[2] == u32::MAX { -1 }
                else { (fields[2] as i32).wrapping_add(1) };
            value.data = fields[1] as i32;
            let previous = value.string.take();
            value.resource_id = fields[3] as i32;
            value.changing_configurations = fields[4] as i32;
            value.density = fields[5] as i32;
            previous
        }) };
        drop(old_string);
        let cookie = if fields[2] == u32::MAX { -1 } else { (fields[2] as i32).wrapping_add(1) };
        if cookie <= 0 { return Ok(None); }
        unsafe { value.with_fields(|value| {
            value.changing_configurations =
                native_activity_info_config::from_native(value.changing_configurations as u32) as i32;
        }) };
        let _loaded = if fields[0] == 3 {
            let text = pool_text(assets, fields[2] as i32, fields[1])?;
            let replacement = text.as_ref().map(|text|
                Arc::new(ValueText(text.resident())) as Arc<dyn std::any::Any + Send + Sync>);
            let old = unsafe { value.with_fields(|value| std::mem::replace(&mut value.string, replacement)) };
            drop(old);
            // getResourceValue returns false when this assignment was null,
            // even if a callback had mutated other fields in the same mValue.
            if text.is_none() { return Ok(None); }
            text
        } else { None };
        // Do NOT restore/snapshot the outer fields after applyStyles. A real
        // Application/Resources reentry may have changed this SAME mValue.
        let (kind, data, string) = unsafe { value.with_fields(|value|
            (value.data_type, value.data, value.string.clone())) };
        let result = if kind == 3 {
            match string {
                Some(string) => match string.downcast_ref::<ValueText>() {
                    // ValueText is private and only stores StringBlock's
                    // immutable resource-only String/style output above.
                    Some(text) => Ok(Some(text.0.rooted())),
                    None => Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                        "AssetManager.mValue.string has another allocating text owner"))),
                },
                None => Ok(None),
            }
        } else { super::resource_theme::coerced_text(kind as u32, data as u32) };
        result
    }).map_err(super::package_resources::resource_failure)?
}

pub(crate) fn required_resource_text(assets: &ResourceAssets, id: u32)
    -> Result<TextLease, CallbackFailure> {
    resource_text(assets, id)?.ok_or_else(|| super::package_resources::resource_failure(
        native_framework_resources::PackageResourcesError::NotFound(format!("String resource ID #0x{id:x}"))))
}

/// Original Resources.getText on this exact same Resources/AssetManager.
/// # Safety
/// Same owner/component/image is retained across StringBlock's original
/// Application/Resources callbacks, as for the synchronous constructor reader.
pub unsafe fn resources_text(resources: &native_system_resources_client::Resources, id: u32)
    -> Result<TextLease, CallbackFailure> {
    let assets = unsafe { super::package_resources::source(resources.borrowed_handle()) }?;
    required_resource_text(&assets, id)
}

pub(crate) fn string(assets: &ResourceAssets, id: u32) -> Result<String, CallbackFailure> {
    let text = required_resource_text(assets, id)?;
    // This is only the existing String/UTF-8 convenience projection. The real
    // CharSequence getter returns text itself, preserving UTF-16 and spans.
    text.text().to_utf16().map(|units| String::from_utf16_lossy(&units))
}
