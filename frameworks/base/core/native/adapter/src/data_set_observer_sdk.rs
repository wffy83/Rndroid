// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/database/DataSetObserver.java
//   Copyright (C) 2007 The Android Open Source Project

//! The original Adapter data-set observer, with one identity for each registration.
use super::{abi, adapter, callback_result, finish, Result};
use super::super::callback_owner::DeclaredCallback;
use crate::native_database_observable::DataSetObserver;
use native_application_abi::{DeclaredReferenceClass, Reference};
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::Arc};

static OBSERVER: DeclaredReferenceClass = DeclaredReferenceClass::new();

struct Observer {
    callback: DeclaredCallback<(Reference, abi::DataSetEvent)>,
}

impl Observer {
    fn notify(&self, invalidated: bool) -> Result<()> {
        self.callback
            .with(|(instance, callback)| {
                callback_result(unsafe { callback(instance.as_ptr(), invalidated) })
            })
            .map_err(CallbackFailure::new)?
    }
}

impl DataSetObserver for Observer {
    fn on_changed(&self) -> Result<()> {
        self.notify(false)
    }
    fn on_invalidated(&self) -> Result<()> {
        self.notify(true)
    }

    fn object_to_string(&self) -> Result<Option<Vec<u16>>> {
        let identity = std::ptr::from_ref(self) as usize as u32;
        Ok(Some(
            format!("android.database.DataSetObserver@{identity:x}")
                .encode_utf16()
                .collect(),
        ))
    }
}

struct Lease(Arc<dyn DataSetObserver>);

// API: C:android.database.DataSetObserver#<init>()
unsafe extern "C" fn retain(data: *const c_void) {
    unsafe { Arc::increment_strong_count(data.cast::<Lease>()) };
}

// API: C:android.database.DataSetObserver#<init>()
unsafe extern "C" fn release(data: *const c_void) {
    drop(unsafe { Arc::from_raw(data.cast::<Lease>()) });
}

/// # Safety
/// The callback and writable result slot are valid on their issuing thread.
// API: C:android.database.DataSetObserver#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_data_set_observer_sdk_new(
    instance: &Reference,
    callback: abi::DataSetEvent,
    output: *mut Reference,
) -> *mut c_void {
    finish((|| {
        let callback = DeclaredCallback::bind((instance.clone(), callback))
            .map_err(CallbackFailure::new)?;
        let lease = Arc::new(Lease(Arc::new(Observer { callback })));
        unsafe {
            output.write(Reference::from_class_parts(
                Arc::into_raw(lease).cast(),
                retain,
                release,
                OBSERVER.identity(),
            ));
        }
        Ok(())
    })())
}

/// # Safety
/// The original adapter and optional observer survive synchronous registration and release.
// API: M:android.widget.Adapter#registerDataSetObserver(android.database.DataSetObserver), M:android.widget.Adapter#unregisterDataSetObserver(android.database.DataSetObserver)
#[no_mangle]
pub unsafe extern "C" fn native_list_adapter_sdk_observe(
    reference: &Reference,
    observer: Option<&Reference>,
    install: bool,
) -> *mut c_void {
    finish((|| {
        let adapter = adapter(reference)?;
        let observer = observer
            .map(|observer| {
                if !observer.has_class(OBSERVER.identity()) {
                    return Err(native_throwable_sdk::class_cast_message(None));
                }
                Ok(&unsafe { &*observer.as_ptr().cast::<Lease>() }.0)
            })
            .transpose()?;
        if install {
            adapter.register_data_set_observer(observer)
        } else {
            adapter.unregister_data_set_observer(observer)
        }
    })())
}
