// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! The physical Map's retained Native data. No class/object protocol lives here.
use super::{raw_map::RawMap, storage::Elements};
use native_application_abi::Reference;
use native_array_map_data_abi::{Borrowed, Input, Stored};
use native_handler_runtime::CallbackFailure;
use std::{
    ffi::c_void,
    sync::{Arc, Weak},
};

pub(super) type Result<T> = std::result::Result<T, CallbackFailure>;

#[derive(Clone)]
pub(super) enum Element {
    Value(Stored),
    SelfMap { map: Weak<RawMap>, data: Stored },
}

impl Element {
    pub fn with_input<R>(&self, receive: impl FnOnce(&Input<'_>) -> Result<R>) -> Result<R> {
        match self.clone().outward()? {
            Self::Value(data) => receive(&unsafe { data.input() }),
            Self::SelfMap { .. } => {
                unreachable!("outward promotion restores an ordinary owning input")
            }
        }
    }
    /// The typed API has already paired this input with its canonical K or V.
    pub unsafe fn input(input: &Input<'_>) -> Self {
        Self::Value(Stored::from_input(input))
    }

    /// A slot's inward self edge becomes an ordinary outward hold before it
    /// can be returned, copied to another Map, or retained across a callback.
    /// Promotion and any final retirement occur outside the array guard.
    pub fn outward(self) -> Result<Self> {
        match self {
            Self::SelfMap { map, data } => {
                let map = map.upgrade().ok_or_else(|| {
                    CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "retired Native Map self member",
                    ))
                })?;
                Ok(Self::Value(unsafe {
                    data.promoted_array_map(reference(map))
                }))
            }
            value => Ok(value),
        }
    }

    /// Only the original direct Map -> current-array -> same-Map edge is weak.
    /// Other Map values and captured old-array results retain their real owner.
    pub fn inward_array(self, array: &Elements) -> Self {
        match self {
            Self::Value(mut data) if data.is_array_map_owner() => unsafe {
                let owner = data.resident_owner().expect("declared resident ArrayMap");
                let pointer = owner.as_ptr().cast::<RawMap>();
                if !(*pointer).owns_array(array) {
                    return Self::Value(data);
                }
                Arc::increment_strong_count(pointer);
                let map = Arc::from_raw(pointer);
                let weak = Arc::downgrade(&map);
                let retired = data.take_array_map_owner();
                drop((retired, map));
                Self::SelfMap { map: weak, data }
            },
            value => value,
        }
    }

    /// Resolves only the original MAIN data receiver. The owning descriptor
    /// and the resolved Reference are distinct contexts and never substituted.
    /// No map/array/field guard is held through the continuation or its error.
    pub fn borrow<R>(&self, call: impl FnOnce(&Borrowed<'_>) -> Result<R>) -> Result<R> {
        let data = match self {
            Self::SelfMap { map, data } => {
                let map = map.upgrade().ok_or_else(|| {
                    CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "retired Native Map self member",
                    ))
                })?;
                let owner = reference(map);
                return call(&unsafe { data.borrowed_array_map(&owner) });
            }
            Self::Value(data) => data,
        };
        unsafe {
            if let Some(local) = data.local_owner() {
                let mut receiver = std::ptr::null();
                check((local.borrow_operation())(local.owner().as_ptr(), &mut receiver))?;
                let receiver = receiver.as_ref().ok_or_else(|| {
                    CallbackFailure::new(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "Native Map data admission returned no receiver",
                    ))
                })?;
                call(&data.borrowed(Some(receiver)))
            } else {
                call(&data.borrowed(None))
            }
        }
    }

    pub fn is_map(&self, map: &RawMap) -> bool {
        match self {
            Self::Value(data) if data.is_array_map_owner() => unsafe {
                data.resident_owner()
                    .is_some_and(|owner| owner.as_ptr() == (map as *const RawMap).cast())
            },
            Self::SelfMap { map: owner, .. } => std::ptr::eq(owner.as_ptr(), map),
            _ => false,
        }
    }
}

// API: C:android.util.ArrayMap#<init>(int)
unsafe extern "C" fn retain_map(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<RawMap>());
}
// API: C:android.util.ArrayMap#<init>(int)
unsafe extern "C" fn release_map(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<RawMap>()));
}
pub(super) fn reference(map: Arc<RawMap>) -> Reference {
    unsafe { Reference::from_raw_parts(
        Arc::into_raw(map).cast(),
        retain_map,
        release_map,
    ) }
}

pub(super) fn check(error: *mut c_void) -> Result<()> {
    if error.is_null() {
        Ok(())
    } else {
        Err(unsafe { CallbackFailure::from_owned_handle(error) })
    }
}
