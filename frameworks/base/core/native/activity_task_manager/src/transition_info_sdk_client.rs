// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! APP access to original TransitionInfo and its actual Framework members.

use super::{complete, value_abi};
use binder::{binder_impl::BorrowedParcel, unstable_api::AsNative};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_surface_control_sdk::SurfaceControl;
use crate::native_task_organizer_sdk::{TaskInfo, WindowContainerToken};
use std::{ffi::c_void, mem::MaybeUninit};

type Result<T> = std::result::Result<T, CallbackFailure>;

/// One animation target from IRecentsAnimationRunner, retaining its own leashes.
pub struct RemoteAnimationTarget {
    /// Original task ID.
    pub task_id: i32,
    /// Target mode on the reached transition.
    pub mode: i32,
    /// Actual animation leash released by the receiving Quickstep owner.
    pub leash: Option<SurfaceControl>,
    /// Optional starting leash.
    pub start_leash: Option<SurfaceControl>,
    /// Original RunningTaskInfo snapshot.
    pub task: Option<TaskInfo>,
    /// Original position relative to parent.
    pub position: Option<[i32; 2]>,
    /// Original content insets.
    pub insets: Option<[i32; 4]>,
    /// Original bounds relative to parent.
    pub local_bounds: Option<[i32; 4]>,
    /// Original screen-space bounds.
    pub screen_bounds: Option<[i32; 4]>,
    /// Original starting geometry.
    pub start_bounds: Option<[i32; 4]>,
    /// Activity type in the target's original WindowConfiguration.
    pub activity_type: i32,
    /// Original prefix order index.
    pub order: i32,
    /// Original translucency.
    pub translucent: bool,
    /// Original PiP eligibility.
    pub allow_enter_pip: bool,
    /// Original rotation delta.
    pub rotation: i32,
}

impl RemoteAnimationTarget {
    /// Runs the Framework CREATOR after the caller consumes the typed-object marker.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self> {
        extern "C" {
            fn native_remote_animation_target_sdk_read(parcel: *const c_void,
                output: *mut value_abi::RemoteTargetFields) -> *mut c_void;
        }
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_remote_animation_target_sdk_read(parcel.as_native().cast(), output.as_mut_ptr()) })?;
        let value = unsafe { output.assume_init() };
        Ok(Self {
            task_id: value.task_id,
            mode: value.mode,
            leash: value.leash.into_option().map(|value| unsafe { SurfaceControl::from_owned_reference(value) }),
            start_leash: value.start_leash.into_option().map(|value| unsafe { SurfaceControl::from_owned_reference(value) }),
            task: value.task.into_option().map(|value| unsafe { TaskInfo::from_owned_loan(value) }),
            position: value.position.into_option(),
            insets: value.insets.into_option(),
            local_bounds: value.local_bounds.into_option(),
            screen_bounds: value.screen_bounds.into_option(),
            start_bounds: value.start_bounds.into_option(),
            activity_type: value.activity_type,
            order: value.order,
            translucent: value.translucent,
            allow_enter_pip: value.allow_enter_pip,
            rotation: value.rotation,
        })
    }
}

/// Same original TransitionInfo allocation.
#[derive(Clone)]
pub struct TransitionInfo(SharedReference);

/// Values read from a Change, including retained leases of its original members.
pub struct Change {
    /// The original container token.
    pub container: Option<WindowContainerToken>,
    /// Same original end parent.
    pub parent: Option<WindowContainerToken>,
    /// Same original start parent.
    pub last_parent: Option<WindowContainerToken>,
    /// Same original SurfaceControl.
    pub leash: SurfaceControl,
    /// Same task snapshot from WMCore.
    pub task: Option<TaskInfo>,
    /// Original temporary snapshot, if provided.
    pub snapshot: Option<SurfaceControl>,
    /// Actual transition mode.
    pub mode: i32,
    /// Actual change flags.
    pub flags: i32,
    /// Start absolute bounds at the time of the read.
    pub start: [i32; 4],
    /// End absolute bounds at the time of the read.
    pub end: [i32; 4],
    /// Original position in the end parent.
    pub end_offset: [i32; 2],
    /// Start display ID.
    pub start_display: i32,
    /// End display ID.
    pub end_display: i32,
    /// Surface rotation at collection and after the configuration change.
    pub start_rotation: i32,
    /// Surface rotation after configuration.
    pub end_rotation: i32,
    /// WindowManager's selected rotation animation hint.
    pub rotation_animation: i32,
    /// Original border luminance of the supplied snapshot.
    pub snapshot_luma: f32,
    /// Fixed end rotation, or undefined.
    pub end_fixed_rotation: i32,
    /// Whether the ending task may enter PiP.
    pub allow_enter_pip: bool,
}

/// Same original animation root Surface and display-relative position.
pub struct Root {
    /// Display served by this root.
    pub display_id: i32,
    /// Original root SurfaceControl.
    pub leash: SurfaceControl,
    /// Original display-relative offset.
    pub offset: [i32; 2],
}

impl TransitionInfo {
    /// Original empty info constructor.
    pub fn new(transition_type: i32, flags: i32) -> Self {
        let mut output = MaybeUninit::uninit();
        unsafe {
            native_transition_info_sdk_new(transition_type, flags, output.as_mut_ptr());
            Self::from_owned_reference(output.assume_init())
        }
    }

    /// Original independence, evaluated against the same transition hierarchy.
    pub fn is_independent(&self, index: usize) -> Result<bool> {
        let mut output = false;
        complete(unsafe { native_transition_info_sdk_independent(self.0.as_reference(), index, &mut output) })?;
        Ok(output)
    }

    /// Marks all reached participant leashes with the original warning site.
    pub fn set_unreleased_warning_site(&self, site: &str) -> Result<()> {
        complete(unsafe { native_transition_info_sdk_warning_site(self.0.as_reference(), site.as_ptr(), site.len()) })
    }

    /// Adopts the original allocation issued by a Framework callback.
    /// # Safety
    /// reference is a live TransitionInfo lease returned by its Framework issuer.
    pub unsafe fn from_owned_reference(reference: Reference) -> Self {
        // The original transition owns the shared surfaces and task snapshots.
        Self(SharedReference::from_owned(reference))
    }

    /// Reads an original TransitionInfo with its Framework CREATOR.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_transition_info_sdk_read(parcel.as_native().cast(), output.as_mut_ptr()) })?;
        Ok(unsafe { Self::from_owned_reference(output.assume_init()) })
    }

    /// Writes the original object; flags are forwarded to its original owners.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32) -> Result<()> {
        complete(unsafe { native_transition_info_sdk_write(self.0.as_reference(), parcel.as_native_mut().cast(), flags) })
    }

    /// Original legacy target selected by the Shell recents adapter.
    pub fn write_recents_target(&self, index: usize, leash: &SurfaceControl, order: i32,
        divider: bool, parcel: &mut BorrowedParcel<'_>) -> Result<()> {
        extern "C" {
            fn native_remote_animation_target_sdk_write_recents(info: *const Reference,
                index: usize, leash: *const Reference, order: i32, divider: bool,
                parcel: *mut c_void) -> *mut c_void;
        }
        complete(unsafe { native_remote_animation_target_sdk_write_recents(
            self.0.as_reference(), index, leash.as_reference(), order, divider, parcel.as_native_mut().cast()) })
    }

    /// Reads the scalar metadata and original list sizes at this call.
    pub fn fields(&self) -> Result<value_abi::TransitionFields> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_transition_info_sdk_fields(self.0.as_reference(), output.as_mut_ptr()) })?;
        Ok(unsafe { output.assume_init() })
    }

    /// Reads one reached member of the Z-ordered Change list.
    pub fn change(&self, index: usize) -> Result<Option<Change>> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_transition_info_sdk_change(self.0.as_reference(), index, &mut present, output.as_mut_ptr()) })?;
        if !present { return Ok(None); }
        let value = unsafe { output.assume_init() };
        Ok(Some(Change {
            container: value.container.into_option().map(|token| unsafe { WindowContainerToken::from_owned_reference(token) }),
            parent: value.parent.into_option().map(|token| unsafe { WindowContainerToken::from_owned_reference(token) }),
            last_parent: value.last_parent.into_option().map(|token| unsafe { WindowContainerToken::from_owned_reference(token) }),
            leash: unsafe { SurfaceControl::from_owned_reference(value.leash) },
            task: value.task.into_option().map(|task| unsafe { TaskInfo::from_owned_loan(task) }),
            snapshot: value.snapshot.into_option().map(|surface| unsafe { SurfaceControl::from_owned_reference(surface) }),
            mode: value.mode, flags: value.flags,
            start: value.start, end: value.end, end_offset: value.end_offset,
            start_display: value.start_display, end_display: value.end_display,
            start_rotation: value.start_rotation, end_rotation: value.end_rotation,
            rotation_animation: value.rotation_animation, snapshot_luma: value.snapshot_luma,
            end_fixed_rotation: value.end_fixed_rotation, allow_enter_pip: value.allow_enter_pip,
        }))
    }

    /// Reads one original root from the shared TransitionInfo.
    pub fn root(&self, index: usize) -> Result<Option<Root>> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_transition_info_sdk_root(self.0.as_reference(), index, &mut present, output.as_mut_ptr()) })?;
        if !present { return Ok(None); }
        let value = unsafe { output.assume_init() };
        Ok(Some(Root { display_id: value.display_id,
            leash: unsafe { SurfaceControl::from_owned_reference(value.leash) }, offset: value.offset }))
    }

    /// Original TransitionFilter.matches using both same allocating owners.
    pub fn matches_filter(&self, filter: &native_remote_transition_client::TransitionFilter) -> Result<bool> {
        let mut result = false;
        complete(unsafe { native_transition_info_sdk_matches_filter(
            self.0.as_reference(), filter.as_reference(), &mut result,
        ) })?;
        Ok(result)
    }

    /// Releases the snapshots and root leashes owned by this animation.
    pub fn release_animation_surfaces(&self) -> Result<()> {
        complete(unsafe { native_transition_info_sdk_release_animation(self.0.as_reference()) })
    }

    /// Releases all original surface wrappers of the transition.
    pub fn release_all_surfaces(&self) -> Result<()> {
        complete(unsafe { native_transition_info_sdk_release_all(self.0.as_reference()) })
    }
}

extern "C" {
    fn native_transition_info_sdk_new(transition_type: i32, flags: i32, output: *mut Reference);
    fn native_transition_info_sdk_independent(
        info: *const Reference, index: usize, output: *mut bool,
    ) -> *mut c_void;
    fn native_transition_info_sdk_warning_site(
        info: *const Reference, site: *const u8, length: usize,
    ) -> *mut c_void;
    fn native_transition_info_sdk_read(parcel: *const c_void, output: *mut Reference) -> *mut c_void;
    fn native_transition_info_sdk_write(
        info: *const Reference, parcel: *mut c_void, flags: i32,
    ) -> *mut c_void;
    fn native_transition_info_sdk_fields(
        info: *const Reference, output: *mut value_abi::TransitionFields,
    ) -> *mut c_void;
    fn native_transition_info_sdk_change(
        info: *const Reference, index: usize, present: *mut bool, output: *mut value_abi::ChangeFields,
    ) -> *mut c_void;
    fn native_transition_info_sdk_root(
        info: *const Reference, index: usize, present: *mut bool, output: *mut value_abi::RootFields,
    ) -> *mut c_void;
    fn native_transition_info_sdk_matches_filter(
        info: *const Reference, filter: *const Reference, output: *mut bool,
    ) -> *mut c_void;
    fn native_transition_info_sdk_release_animation(info: *const Reference) -> *mut c_void;
    fn native_transition_info_sdk_release_all(info: *const Reference) -> *mut c_void;
}
