// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! IWindowManager.updateStaticPrivacyIndicatorBounds on the original cached
//! service. Rects retain their Frame owners until local consumption or IPC write.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
use super::{LocalWindowManager, Service, DESCRIPTOR, retain};
use native_application_abi::Reference;
use crate::native_display_window_insets::CallFailure;
use native_handler_runtime::CallbackFailure;
use crate::native_privacy_indicator_bounds::StaticBounds;
use std::{ffi::c_void, sync::Arc};

impl Service {
    fn update_static_privacy_indicator_bounds(&self, display: i32, bounds: StaticBounds)
        -> Result<(), CallFailure> {
        if let Some(local) = &self.local {
            return unsafe { (local.table::<LocalWindowManager>().update_static_privacy_indicator_bounds)(
                local.context(), display, bounds) }.map_err(CallFailure::local);
        }
        // Original sequential declaration 71; generated proxy is FLAG_ONEWAY,
        // with no reply/readException. The four original Rect fields are read
        // only when each typed element is written.
        native_binder_failure_sdk::transact_with_descriptor(&self.binder,
            &DESCRIPTOR.encode_utf16().collect::<Vec<_>>(), 71, binder::binder_impl::FLAG_ONEWAY,
            false, |mut data| {
                native_binder_failure_sdk::write_int(&mut data, display)?;
                crate::native_parcel_owner::typed::write_typed_array(&mut data, bounds.as_deref(), 0,
                    &|values| Ok(values.len() as i32),
                    &|values, index| Ok(values[index as usize].clone()),
                    &|rect, data, _flags| {
                        let value = *rect.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                        value.write_to_parcel(data)
                    })
            }).map_err(CallFailure::from)?;
        Ok(())
    }
}

/// Original Android API; no SystemUI-local display or privacy authority.
/// # Safety
/// The service and nullable Rect references are live issuing-owner loans;
/// bounds contains count pointers when present, and remote is writable.
// API: M:android.view.IWindowManager#updateStaticPrivacyIndicatorBounds(int,android.graphics.Rect[])
#[no_mangle]
pub unsafe extern "C" fn native_wm_sdk_update_static_privacy_indicator_bounds(
    service: *const Reference, display: i32, bounds: *const *const Reference,
    count: usize, present: bool, remote: *mut bool) -> *mut c_void {
    remote.write(false);
    let result = (|| {
        let service = service.as_ref().ok_or_else(|| CallFailure::local(native_throwable_sdk::null_pointer_failure()))?;
        if !service.has_class(native_application_abi::ReferenceClass::WINDOW_MANAGER_SERVICE) {
            return Err(CallFailure::local(CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData, "IWindowManager Reference has another issuer"))));
        }
        retain(service.as_ptr());
        let service = Arc::from_raw(service.as_ptr().cast::<Service>());
        let bounds = if present {
            let pointers = if count == 0 { &[][..] } else { std::slice::from_raw_parts(bounds, count) };
            let mut values = Vec::new();
            values.try_reserve_exact(count).map_err(|_| CallFailure::local(native_throwable_sdk::out_of_memory_failure()))?;
            for &rect in pointers {
                values.push(rect.as_ref().map(|rect| crate::native_rect_sdk_owner::acquire(rect))
                    .transpose().map_err(CallFailure::local)?);
            }
            Some(Arc::new(values))
        } else { None };
        service.update_static_privacy_indicator_bounds(display, bounds)
    })();
    match result { Ok(()) => std::ptr::null_mut(), Err(failure) => {
        remote.write(failure.remote_exception); failure.original.into_owned_handle()
    } }
}
