// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! API 34 TransitionRequestInfo and its original display change payload.

#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy::read_int;
use native_binder_failure_sdk::write_int;
use native_handler_runtime::CallbackFailure;
use crate::native_parcel_owner::typed::write_typed_object;
use crate::native_rect::Rect;
use crate::native_remote_transition::RemoteTransition;
use std::sync::Arc;

use crate::native_activity_task_manager_framework::{task_organizer::RunningTaskInfo, transition_info::read_typed};

type Result<T> = std::result::Result<T, CallbackFailure>;

/// Original partially specified display rotation, resize or physical switch.
#[derive(Clone, Copy)]
pub struct DisplayChange {
    /// Display being rotated or resized.
    pub display_id: i32,
    /// Original optional bounds before display reconfiguration.
    pub start_bounds: Option<Rect>,
    /// Original optional bounds after display reconfiguration.
    pub end_bounds: Option<Rect>,
    /// Initial Surface rotation or ROTATION_UNDEFINED.
    pub start_rotation: i32,
    /// Final Surface rotation or ROTATION_UNDEFINED.
    pub end_rotation: i32,
    /// This request comes from a change in the physical display.
    pub physical_display_changed: bool,
}

impl DisplayChange {
    /// Original constructor used for a display change without rotation information.
    pub fn new(display_id: i32) -> Self {
        Self {
            display_id, start_bounds: None, end_bounds: None,
            start_rotation: -1, end_rotation: -1, physical_display_changed: false,
        }
    }

    fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self> {
        // Parcel.writeByte occupies the same 32-bit slot as writeInt.
        let presence = read_int(parcel) as u8;
        let display_id = read_int(parcel);
        let start_bounds = if presence & 0x02 != 0 {
            read_typed(parcel, |parcel| Ok(Rect::read_from_parcel(parcel)))?
        } else {
            None
        };
        let end_bounds = if presence & 0x04 != 0 {
            read_typed(parcel, |parcel| Ok(Rect::read_from_parcel(parcel)))?
        } else {
            None
        };
        Ok(Self {
            display_id, start_bounds, end_bounds,
            start_rotation: read_int(parcel), end_rotation: read_int(parcel),
            physical_display_changed: presence & 0x20 != 0,
        })
    }

    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32) -> Result<()> {
        let presence = (i32::from(self.start_bounds.is_some()) << 1)
            | (i32::from(self.end_bounds.is_some()) << 2)
            | (i32::from(self.physical_display_changed) << 5);
        write_int(parcel, presence)?;
        write_int(parcel, self.display_id)?;
        for bounds in [self.start_bounds.as_ref(), self.end_bounds.as_ref()].into_iter().flatten() {
            write_typed_object(parcel, Some(bounds), flags, &|bounds, parcel, _| bounds.write_to_parcel(parcel))?;
        }
        write_int(parcel, self.start_rotation)?;
        write_int(parcel, self.end_rotation)
    }
}

/// The original request to start a Transition on the player. Task and remote
/// values are retained aliases of their allocating Framework objects.
pub struct TransitionRequestInfo {
    /// Original WindowManager transition type.
    pub transition_type: i32,
    /// Task whose activity caused the transition, if any.
    pub trigger_task: Option<Arc<RunningTaskInfo>>,
    /// Original ActivityOptions-provided remote, if any.
    pub remote: Option<Arc<RemoteTransition>>,
    /// Display geometry known to the original caller, if any.
    pub display_change: Option<DisplayChange>,
}

impl TransitionRequestInfo {
    /// Original API 34 CREATOR order and presence mask, including nested typed-object markers.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Arc<Self>> {
        let presence = read_int(parcel) as u8;
        let transition_type = read_int(parcel);
        let trigger_task = if presence & 0x02 != 0 {
            crate::native_activity_task_manager_framework::task_info_parcel::read_typed(parcel)?
        } else {
            None
        };
        let remote = if presence & 0x04 != 0 {
            read_typed(parcel, |parcel| RemoteTransition::read(parcel).map(Arc::new))?
        } else {
            None
        };
        let display_change = if presence & 0x08 != 0 {
            read_typed(parcel, DisplayChange::read_from_parcel)?
        } else {
            None
        };
        Ok(Arc::new(Self { transition_type, trigger_task, remote, display_change }))
    }

    /// Original API 34 writer including both layers of nullable presence.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32) -> Result<()> {
        let presence = (i32::from(self.trigger_task.is_some()) << 1)
            | (i32::from(self.remote.is_some()) << 2)
            | (i32::from(self.display_change.is_some()) << 3);
        write_int(parcel, presence)?;
        write_int(parcel, self.transition_type)?;
        if let Some(task) = self.trigger_task.as_deref() {
            write_typed_object(parcel, Some(task), flags, &crate::native_activity_task_manager_framework::task_info_parcel::write)?;
        }
        if let Some(remote) = self.remote.as_deref() {
            write_typed_object(parcel, Some(remote), flags, &|remote, parcel, _| remote.write(parcel))?;
        }
        if let Some(display) = self.display_change.as_ref() {
            write_typed_object(parcel, Some(display), flags, &DisplayChange::write_to_parcel)?;
        }
        Ok(())
    }
}
