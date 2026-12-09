// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! RemoteTransition and TransitionFilter's API-34 Parcelable bodies.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
use crate::native_remote_transition::{RemoteEndpoint, RemoteTransition, Requirement, TransitionFilter};
use binder::{binder_impl::BorrowedParcel, SpIBinder, StatusCode};
use native_binder_death::proxy;
use native_binder_failure_sdk::status_to_callback_failure;
use native_handler_runtime::CallbackFailure;
use crate::native_intent::component_reference::ComponentReference;
use std::sync::{Arc, Mutex, PoisonError};

type Result<T> = std::result::Result<T, CallbackFailure>;

impl RemoteTransition {
    pub(in crate::native_remote_transition) fn binder(&self) -> Result<SpIBinder> {
        match &self.remote {
            RemoteEndpoint::Native(peer) => Ok(peer.clone()),
            RemoteEndpoint::Logical(original) => {
                crate::native_framework_binder::binder_from_logical(original.as_reference())
            }
        }
    }

    /// Original writeToParcel body; the enclosing caller owns its typed marker.
    pub fn write(&self, parcel: &mut BorrowedParcel<'_>) -> Result<()> {
        let flags = (i32::from(self.app_thread.is_some()) << 1)
            | (i32::from(self.debug_name.is_some()) << 2);
        write_int(parcel, flags)?;
        let binder = self.binder()?;
        native_binder_failure_sdk::write_strong_binder(parcel, Some(&binder))?;
        if let Some(thread) = &self.app_thread {
            native_binder_failure_sdk::write_strong_binder(parcel, Some(thread))?;
        }
        if let Some(name) = &self.debug_name {
            proxy::write_string16(parcel, Some(name)).map_err(status_to_callback_failure)?;
        }
        Ok(())
    }

    /// Original CREATOR body and required remote Binder.
    pub fn read(parcel: &BorrowedParcel<'_>) -> Result<Self> {
        let flags = read_int(parcel)?;
        let remote = parcel.read::<Option<SpIBinder>>().map_err(|status| status_to_callback_failure(status.into()))?;
        let app_thread = if flags & 0x2 == 0 {
            None
        } else {
            parcel.read::<Option<SpIBinder>>().map_err(|status| status_to_callback_failure(status.into()))?
        };
        let debug_name = if flags & 0x4 == 0 { None } else { proxy::read_string16(parcel) };
        let remote = remote.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok(Self { remote: RemoteEndpoint::Native(remote), app_thread, debug_name })
    }
}

impl TransitionFilter {
    pub(in crate::native_remote_transition) fn write(&self, parcel: &mut BorrowedParcel<'_>) -> Result<()> {
        write_int_array(parcel, self.type_set.as_deref().map(Vec::as_slice))?;
        write_int(parcel, self.flags)?;
        write_int(parcel, self.not_flags)?;
        write_array_length(parcel, self.requirements.as_deref().map(Vec::len))?;
        if let Some(requirements) = &self.requirements {
            for requirement in requirements.iter() {
                write_int(parcel, i32::from(requirement.is_some()))?;
                if let Some(requirement) = requirement {
                    requirement.lock().unwrap_or_else(PoisonError::into_inner).write(parcel)?;
                }
            }
        }
        Ok(())
    }

    pub(in crate::native_remote_transition) fn read(parcel: &BorrowedParcel<'_>) -> Result<Self> {
        let type_set = read_int_array(parcel)?;
        let flags = read_int(parcel)?;
        let not_flags = read_int(parcel)?;
        let requirements = if let Some(count) = read_array_length(parcel)? {
            let mut requirements = Vec::new();
            requirements.try_reserve_exact(count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            for _ in 0..count {
                let item = if read_int(parcel)? != 0 {
                    Some(Arc::new(Mutex::new(Requirement::read(parcel)?)))
                } else {
                    None
                };
                requirements.push(item);
            }
            Some(Arc::new(requirements))
        } else {
            None
        };
        Ok(Self { type_set, flags, not_flags, requirements })
    }
}

impl Requirement {
    fn write(&self, parcel: &mut BorrowedParcel<'_>) -> Result<()> {
        write_int(parcel, self.activity_type)?;
        write_int(parcel, i32::from(self.must_be_independent))?;
        write_int(parcel, i32::from(self.not))?;
        write_int_array(parcel, self.modes.as_deref().map(Vec::as_slice))?;
        write_int(parcel, self.flags)?;
        write_int(parcel, i32::from(self.must_be_task))?;
        write_int(parcel, self.order)?;
        write_int(parcel, i32::from(self.top_activity.is_some()))?;
        if let Some(component) = &self.top_activity {
            component.write_to_parcel(parcel)?;
        }
        Ok(())
    }

    fn read(parcel: &BorrowedParcel<'_>) -> Result<Self> {
        Ok(Self {
            activity_type: read_int(parcel)?,
            must_be_independent: read_int(parcel)? != 0,
            not: read_int(parcel)? != 0,
            modes: read_int_array(parcel)?,
            flags: read_int(parcel)?,
            must_be_task: read_int(parcel)? != 0,
            order: read_int(parcel)?,
            top_activity: if read_int(parcel)? != 0 {
                Some(ComponentReference::read_from_parcel(parcel)?)
            } else {
                None
            },
        })
    }
}

fn read_int(parcel: &BorrowedParcel<'_>) -> Result<i32> {
    parcel.read().map_err(|status| status_to_callback_failure(status.into()))
}

fn write_int(parcel: &mut BorrowedParcel<'_>, value: i32) -> Result<()> {
    native_binder_failure_sdk::write_int(parcel, value)
}

fn write_array_length(parcel: &mut BorrowedParcel<'_>, count: Option<usize>) -> Result<()> {
    let count = count.map(i32::try_from).transpose()
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    write_int(parcel, count.unwrap_or(-1))
}

fn read_array_length(parcel: &BorrowedParcel<'_>) -> Result<Option<usize>> {
    let count = read_int(parcel)?;
    if count < 0 {
        return Ok(None);
    }
    let remaining = parcel.get_data_size().saturating_sub(parcel.get_data_position());
    if count > remaining / 4 {
        return Err(status_to_callback_failure(StatusCode::BAD_VALUE.into()));
    }
    Ok(Some(count as usize))
}

fn read_int_array(parcel: &BorrowedParcel<'_>) -> Result<Option<Arc<Vec<i32>>>> {
    let Some(count) = read_array_length(parcel)? else { return Ok(None); };
    let mut values = Vec::new();
    values.try_reserve_exact(count).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    for _ in 0..count {
        values.push(read_int(parcel)?);
    }
    Ok(Some(Arc::new(values)))
}

fn write_int_array(parcel: &mut BorrowedParcel<'_>, values: Option<&[i32]>) -> Result<()> {
    write_array_length(parcel, values.map(<[i32]>::len))?;
    for value in values.unwrap_or_default() {
        write_int(parcel, *value)?;
    }
    Ok(())
}
