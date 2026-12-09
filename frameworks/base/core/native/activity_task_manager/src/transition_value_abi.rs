// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Short readouts of the original TransitionInfo/Change/Root getters.

use native_application_abi::Reference;
use crate::native_task_organizer_sdk::TaskInfoLoan;

/// Nullable getter result with a defined discriminant across the SDK boundary.
#[repr(C)]
pub enum Nullable<T> {
    /// The original getter returned null.
    Absent,
    /// The original getter returned this value.
    Present(T),
}

impl<T> From<Option<T>> for Nullable<T> {
    fn from(value: Option<T>) -> Self {
        match value {
            Some(value) => Self::Present(value),
            None => Self::Absent,
        }
    }
}

impl<T> Nullable<T> {
    /// Reads this original nullable result on the SDK caller.
    pub fn into_option(self) -> Option<T> {
        match self {
            Self::Absent => None,
            Self::Present(value) => Some(value),
        }
    }
}

/// Scalar TransitionInfo values read at the original consumer point.
#[repr(C)]
pub struct TransitionFields {
    /// Original getType.
    pub transition_type: i32,
    /// Original getFlags.
    pub flags: i32,
    /// Original getTrack.
    pub track: i32,
    /// Original correlation ID.
    pub debug_id: i32,
    /// Count in the original Z-ordered list.
    pub change_count: usize,
    /// Count of original display roots.
    pub root_count: usize,
}

/// One reached Change and its original TaskInfo and SurfaceControl handles.
#[repr(C)]
pub struct ChangeFields {
    /// Original participant token.
    pub container: Nullable<Reference>,
    /// Original end parent, if any.
    pub parent: Nullable<Reference>,
    /// Original start parent, if any.
    pub last_parent: Nullable<Reference>,
    /// Original participant leash. Release on it affects the canonical wrapper.
    pub leash: Reference,
    /// Original task snapshot, without a second owner or copy.
    pub task: Nullable<TaskInfoLoan>,
    /// Original snapshot leash, if any.
    pub snapshot: Nullable<Reference>,
    /// Original mode.
    pub mode: i32,
    /// Original flags.
    pub flags: i32,
    /// Start absolute Rect coordinates.
    pub start: [i32; 4],
    /// End absolute Rect coordinates.
    pub end: [i32; 4],
    /// End offset in the original parent.
    pub end_offset: [i32; 2],
    /// Start display.
    pub start_display: i32,
    /// End display.
    pub end_display: i32,
    /// Surface rotation at collection.
    pub start_rotation: i32,
    /// Surface rotation after configuration.
    pub end_rotation: i32,
    /// WindowManager's selected rotation animation hint.
    pub rotation_animation: i32,
    /// Launching display snapshot's original border luminance.
    pub snapshot_luma: f32,
    /// Fixed end rotation, if specified.
    pub end_fixed_rotation: i32,
    /// Whether the task may enter PiP at finish.
    pub allow_enter_pip: bool,
}

/// One reached TransitionInfo.Root.
#[repr(C)]
pub struct RootFields {
    /// Original display.
    pub display_id: i32,
    /// Original root SurfaceControl used in the animation.
    pub leash: Reference,
    /// Offset within this display.
    pub offset: [i32; 2],
}

/// Members consumed from a RemoteAnimationTarget delivered by the original runner.
#[repr(C)]
pub struct RemoteTargetFields {
    /// Task ID, or -1 for an auxiliary surface.
    pub task_id: i32,
    /// Original opening, closing or changing mode.
    pub mode: i32,
    /// Surface that the receiver may animate.
    pub leash: Nullable<Reference>,
    /// Starting surface, if the producer supplied one.
    pub start_leash: Nullable<Reference>,
    /// RunningTaskInfo retained from the original parcelled target.
    pub task: Nullable<TaskInfoLoan>,
    /// Target position relative to its parent.
    pub position: Nullable<[i32; 2]>,
    /// Target insets, in local coordinates.
    pub insets: Nullable<[i32; 4]>,
    /// Target bounds relative to its parent.
    pub local_bounds: Nullable<[i32; 4]>,
    /// Target bounds relative to the display.
    pub screen_bounds: Nullable<[i32; 4]>,
    /// Geometry before the transition.
    pub start_bounds: Nullable<[i32; 4]>,
    /// Actual task activity type from WindowConfiguration.
    pub activity_type: i32,
    /// Original target order.
    pub order: i32,
    /// True when the task is translucent.
    pub translucent: bool,
    /// PiP eligibility communicated by ATMS.
    pub allow_enter_pip: bool,
    /// Difference in display rotation during the animation.
    pub rotation: i32,
}

/// Partial display information read by Transitions.requestStartTransition.
#[repr(C)]
pub struct DisplayChange {
    /// Original display ID.
    pub display_id: i32,
    /// Optional original start bounds readout.
    pub start: Nullable<[i32; 4]>,
    /// Optional original end bounds readout.
    pub end: Nullable<[i32; 4]>,
    /// Initial Surface rotation.
    pub start_rotation: i32,
    /// Final Surface rotation.
    pub end_rotation: i32,
    /// Physical display changed.
    pub physical_display_changed: bool,
}

/// Original TransitionRequestInfo members and shared object identities.
#[repr(C)]
pub struct RequestFields {
    /// Requested type.
    pub transition_type: i32,
    /// Actual task used to derive the request, if known.
    pub task: Nullable<TaskInfoLoan>,
    /// ActivityOptions' same original RemoteTransition.
    pub remote: Nullable<Reference>,
    /// Canonical RemoteTransition identity if present.
    pub remote_identity: u64,
    /// Canonical RemoteTransition identity hash if present.
    pub remote_hash: i32,
    /// Optional display values.
    pub display_change: Nullable<DisplayChange>,
}
