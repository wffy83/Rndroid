// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/window/StartingWindowRemovalInfo.java
// Copyright (C) 2021 The Android Open Source Project

//! Original StartingWindowRemovalInfo: zero/null field initializers, the empty
//! constructor, its Parcelable body and the field reads used by Shell's starting
//! surface removal. The original Frame class remains here, never an APP DTO.
//! The reveal-animation leash and main frame are produced only by WMS's
//! StartingWindowAnimationAdaptor, which is not paired; both stay null here.
#![deny(missing_docs)]
use binder::binder_impl::BorrowedParcel;
use binder::{Status, StatusCode};
use native_application_abi::Reference;
use std::{ffi::c_void, sync::{Arc, Mutex}};

/// Original DEFER_MODE_NONE.
pub const DEFER_MODE_NONE: i32 = 0;
/// Original DEFER_MODE_NORMAL.
pub const DEFER_MODE_NORMAL: i32 = 1;
/// Original DEFER_MODE_ROTATION.
pub const DEFER_MODE_ROTATION: i32 = 2;

/// Original public mutable fields of the Frame class.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StartingWindowRemovalInfo {
    /// Original taskId.
    pub task_id: i32,
    /// Original nullable windowAnimationLeash presence; a nonnull leash is unpaired.
    pub has_window_animation_leash: bool,
    /// Original nullable mainFrame presence; a nonnull frame is unpaired.
    pub has_main_frame: bool,
    /// Original playRevealAnimation.
    pub play_reveal_animation: bool,
    /// Original deferRemoveForImeMode.
    pub defer_remove_for_ime_mode: i32,
    /// Original roundedCornerRadius.
    pub rounded_corner_radius: f32,
    /// Original windowlessSurface.
    pub windowless_surface: bool,
    /// Original removeImmediately.
    pub remove_immediately: bool,
}

fn unpaired(message: &'static str) -> Status {
    Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION, Some(message))
}

impl StartingWindowRemovalInfo {
    /// Original writeToParcel. Typed null leash/frame are written as absent.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>) -> Result<(), Status> {
        if self.has_window_animation_leash || self.has_main_frame {
            return Err(unpaired("StartingWindowRemovalInfo reveal leash/mainFrame writer is not paired"));
        }
        parcel.write(&self.task_id)?;
        parcel.write(&0i32)?;
        parcel.write(&0i32)?;
        parcel.write(&self.play_reveal_animation)?;
        parcel.write(&self.defer_remove_for_ime_mode)?;
        parcel.write(&self.rounded_corner_radius)?;
        parcel.write(&self.windowless_surface)?;
        parcel.write(&self.remove_immediately)?;
        Ok(())
    }

    /// Original readFromParcel through CREATOR.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self, Status> {
        let task_id = parcel.read::<i32>()?;
        let has_window_animation_leash = parcel.read::<i32>()? != 0;
        if has_window_animation_leash {
            return Err(unpaired("StartingWindowRemovalInfo nonnull windowAnimationLeash reader is not paired"));
        }
        let has_main_frame = parcel.read::<i32>()? != 0;
        if has_main_frame {
            return Err(unpaired("StartingWindowRemovalInfo nonnull mainFrame reader is not paired"));
        }
        Ok(Self {
            task_id, has_window_animation_leash, has_main_frame,
            play_reveal_animation: parcel.read::<bool>()?,
            defer_remove_for_ime_mode: parcel.read::<i32>()?,
            rounded_corner_radius: parcel.read::<f32>()?,
            windowless_surface: parcel.read::<bool>()?,
            remove_immediately: parcel.read::<bool>()?,
        })
    }

    /// Issues the same Frame object to the APP as one owned Reference.
    pub fn into_reference(self) -> Reference {
        let object = Arc::new(Mutex::new(self));
        unsafe { Reference::from_class_parts(Arc::into_raw(object).cast(), retain, release, REFERENCE_CLASS.identity()) }
    }

    /// Reads a field of a Frame-issued object.
    /// # Safety
    /// value is a live Reference issued by `into_reference` or the empty constructor.
    pub unsafe fn with_reference<R>(value: &Reference, read: impl FnOnce(&mut Self) -> R)
        -> Result<R, StatusCode> {
        if !value.has_class(REFERENCE_CLASS.identity()) {
            return Err(StatusCode::BAD_VALUE);
        }
        let object = &*value.as_ptr().cast::<Mutex<Self>>();
        let mut fields = object.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(read(&mut fields))
    }
}

// API: C:android.window.StartingWindowRemovalInfo#<init>()
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Mutex<StartingWindowRemovalInfo>>());
}
// API: C:android.window.StartingWindowRemovalInfo#<init>()
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Mutex<StartingWindowRemovalInfo>>()));
}

/// Allocates the same original Frame class instance at its empty constructor.
/// Each call is distinct; the two original record managers do not share a temp.
/// # Safety
/// output is writable and adopts this one owned Reference; nested callbacks are
/// invoked only with its unchanged live or exactly-once owned object.
// API: C:android.window.StartingWindowRemovalInfo#<init>()
#[no_mangle]
pub unsafe extern "C" fn native_starting_window_removal_info_sdk_new(output: *mut Reference) {
    output.write(StartingWindowRemovalInfo::default().into_reference());
}

/// Original public field reads used by StartingSurfaceDrawer's records, in one
/// synchronous snapshot of the same Frame object.
#[repr(C)]
pub struct RemovalFields {
    /// Original taskId.
    pub task_id: i32,
    /// Original playRevealAnimation.
    pub play_reveal_animation: bool,
    /// Original deferRemoveForImeMode.
    pub defer_remove_for_ime_mode: i32,
    /// Original roundedCornerRadius.
    pub rounded_corner_radius: f32,
    /// Original windowlessSurface.
    pub windowless_surface: bool,
    /// Original removeImmediately.
    pub remove_immediately: bool,
}

/// Reads the original public fields of a Frame-issued removal info.
/// # Safety
/// value is a live Reference issued by this Frame owner and output is writable.
// API: F:android.window.StartingWindowRemovalInfo#taskId, F:android.window.StartingWindowRemovalInfo#playRevealAnimation, F:android.window.StartingWindowRemovalInfo#deferRemoveForImeMode, F:android.window.StartingWindowRemovalInfo#roundedCornerRadius, F:android.window.StartingWindowRemovalInfo#windowlessSurface, F:android.window.StartingWindowRemovalInfo#removeImmediately
#[no_mangle]
pub unsafe extern "C" fn native_starting_window_removal_info_sdk_fields(value: *const Reference,
    output: *mut RemovalFields) -> bool {
    let Some(value) = value.as_ref() else { return false; };
    StartingWindowRemovalInfo::with_reference(value, |fields| {
        output.write(RemovalFields {
            task_id: fields.task_id,
            play_reveal_animation: fields.play_reveal_animation,
            defer_remove_for_ime_mode: fields.defer_remove_for_ime_mode,
            rounded_corner_radius: fields.rounded_corner_radius,
            windowless_surface: fields.windowless_surface,
            remove_immediately: fields.remove_immediately,
        });
    }).is_ok()
}

/// Writes the original taskId field of a Frame-issued removal info (the record
/// manager's reused temporary in removeWindow(taskId, immediately)).
/// # Safety
/// value is a live Reference issued by this Frame owner.
// API: F:android.window.StartingWindowRemovalInfo#taskId
#[no_mangle]
pub unsafe extern "C" fn native_starting_window_removal_info_sdk_set_task_id(value: *const Reference,
    task_id: i32) -> bool {
    let Some(value) = value.as_ref() else { return false; };
    StartingWindowRemovalInfo::with_reference(value, |fields| fields.task_id = task_id).is_ok()
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
