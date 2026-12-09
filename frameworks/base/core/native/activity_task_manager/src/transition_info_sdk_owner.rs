// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Framework's allocating issuer for the APP's read-only TransitionInfo operations.

use binder::binder_impl::BorrowedParcel;
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use crate::native_transition_player_sdk::value_abi;
use std::{ffi::c_void, sync::Arc};

use crate::native_activity_task_manager_framework::{task_organizer_owner, transition_info::TransitionInfo};

type Result<T> = std::result::Result<T, CallbackFailure>;

impl TransitionInfo {
    pub(in crate::native_activity_task_manager_framework) fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain, release, REFERENCE_CLASS.identity()) }
    }

    pub(in crate::native_activity_task_manager_framework) unsafe fn borrowed(reference: *const Reference) -> Result<Arc<Self>> {
        let reference = reference.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if !reference.has_class(REFERENCE_CLASS.identity()) {
            return Err(native_throwable_sdk::class_cast_message(None));
        }
        retain(reference.as_ptr());
        Ok(Arc::from_raw(reference.as_ptr().cast()))
    }
}

/// Writes the reached RemoteAnimationTarget created by TransitionUtil from
/// the original Change's task, bounds, flags and a retained animation leash.
/// # Safety
/// Info, leash and writable Parcel references remain live through the call.
// API: M:android.view.RemoteAnimationTarget#writeToParcel(android.os.Parcel,int)
#[no_mangle]
pub unsafe extern "C" fn native_remote_animation_target_sdk_write_recents(
    info: *const Reference, index: usize, leash: *const Reference, order: i32,
    divider: bool, parcel: *mut c_void,
) -> *mut c_void {
    finished((|| {
        let mut output = BorrowedParcel::from_raw(parcel.cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let info = TransitionInfo::borrowed(info)?;
        let change = info.change_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let change = change.fields().clone();
        let leash = crate::native_surface_control_client::SurfaceControl::from_borrowed_reference(
            leash.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        write_recents_target(&change, &leash, order, divider, &mut output)
    })())
}

fn write_recents_target(change: &crate::native_activity_task_manager_framework::transition_info::ChangeFields,
    leash: &crate::native_surface_control_client::SurfaceControl, order: i32, divider: bool,
    parcel: &mut BorrowedParcel<'_>) -> Result<()> {
    use native_binder_death::failure::write_int;
    use crate::native_rect::Rect;

    fn rect(parcel: &mut BorrowedParcel<'_>, value: Rect) -> Result<()> {
        for coordinate in [1, value.left, value.top, value.right, value.bottom] {
            write_int(parcel, coordinate)?;
        }
        Ok(())
    }

    let task = change.task.as_ref().filter(|_| !divider);
    let task_id = task.map_or(-1, |task| task.task_id);
    let mode = match change.mode { 1 | 3 => 0, 2 | 4 => 1, _ => 2 };
    let translucent = !divider && change.flags & (1 << 2) != 0;
    let screen = if divider { change.start_bounds } else { change.end_bounds };
    let local = if divider { screen } else {
        let [left, top] = change.end_offset;
        Rect { left, top, right: left.wrapping_add(screen.width()),
            bottom: top.wrapping_add(screen.height()) }
    };
    for field in [task_id, mode, 1] {
        write_int(parcel, field)?;
    }
    leash.write_to_parcel(parcel, 0)?;
    write_int(parcel, i32::from(translucent))?;
    rect(parcel, Rect::default())?; // constructor copies nullable clipRect
    rect(parcel, Rect::default())?; // contentInsets
    write_int(parcel, if divider { i32::MAX } else { order })?;
    // The constructor always retains a Point, even for the null argument.
    for field in [1, 0, 0] { write_int(parcel, field)?; }
    rect(parcel, local)?;
    rect(parcel, screen)?; // sourceContainerBounds
    rect(parcel, screen)?;
    write_int(parcel, 1)?;
    let window = task.map(|task| task.configuration.with_fields_mut(|config| config.window.clone()))
        .unwrap_or_default();
    window.write_to_parcel_original(parcel, 0)?;
    write_int(parcel, i32::from(task.is_none_or(|task| !task.is_running)))?;
    write_int(parcel, 0)?; // no startLeash
    rect(parcel, change.start_bounds)?;
    write_int(parcel, i32::from(task.is_some()))?;
    if let Some(task) = task {
        crate::native_activity_task_manager_framework::task_info_parcel::write(task, parcel, 0)?;
    }
    let allow_pip = !divider && change.allow_enter_pip;
    let window_type = if divider { 2034 } else { -1 }; // TYPE_DOCK_DIVIDER / INVALID_WINDOW_TYPE
    let ime = !divider && change.flags & (1 << 11) != 0;
    let rotation = if divider { 0 } else { change.end_rotation.wrapping_sub(change.start_rotation) };
    for field in [i32::from(allow_pip), window_type, 0 /* hasAnimatingParent */,
        if divider { 0 } else { change.background_color }, 0 /* showBackdrop */, i32::from(ime), rotation] {
        write_int(parcel, field)?;
    }
    Ok(())
}

/// Reads the target delivered to an Android IRecentsAnimationRunner via CREATOR.
/// # Safety
/// `parcel` is a live read-only Parcel loan and `output` is writable.
// API: F:android.view.RemoteAnimationTarget#CREATOR
#[no_mangle]
pub unsafe extern "C" fn native_remote_animation_target_sdk_read(parcel: *const c_void,
    output: *mut value_abi::RemoteTargetFields) -> *mut c_void {
    finished((|| {
        let parcel = BorrowedParcel::from_raw(parcel.cast_mut().cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(read_remote_target(&parcel)?);
        Ok(())
    })())
}

fn read_remote_target(parcel: &BorrowedParcel<'_>) -> Result<value_abi::RemoteTargetFields> {
    fn int(parcel: &BorrowedParcel<'_>) -> Result<i32> { parcel.read().map_err(CallbackFailure::new) }

    fn coordinates<const SIZE: usize>(parcel: &BorrowedParcel<'_>) -> Result<Option<[i32; SIZE]>> {
        if int(parcel)? == 0 { return Ok(None); }
        let mut output = [0; SIZE];
        for value in &mut output { *value = int(parcel)?; }
        Ok(Some(output))
    }

    fn surface(parcel: &BorrowedParcel<'_>, site: &str) -> Result<Option<Reference>> {
        if int(parcel)? == 0 { return Ok(None); }
        let leash = crate::native_surface_control_client::SurfaceControl::new_uninitialized();
        leash.read_from_parcel(Some(parcel))?;
        leash.set_unreleased_warning_call_site(site)?;
        Ok(Some(leash.as_reference()))
    }

    let task_id = int(parcel)?;
    let mode = int(parcel)?;
    let leash = surface(parcel, "RemoteAnimationTarget[leash]")?;
    let translucent = int(parcel)? != 0;
    let _clip = coordinates::<4>(parcel)?;
    let insets = coordinates(parcel)?;
    let order = int(parcel)?;
    let position = coordinates(parcel)?;
    let local_bounds = coordinates(parcel)?;
    let _source_container_bounds = coordinates::<4>(parcel)?;
    let screen_bounds = coordinates(parcel)?;
    let mut configuration = crate::native_configuration::Configuration::default();
    if int(parcel)? != 0 {
        configuration.window.read_from_parcel_original(parcel)?;
    }
    let _not_in_recents = int(parcel)?;
    let start_leash = surface(parcel, "RemoteAnimationTarget[startLeash]")?;
    let start_bounds = coordinates(parcel)?;
    let task = crate::native_activity_task_manager_framework::task_info_parcel::read_typed(parcel)?.as_ref()
        .map(task_organizer_owner::task_info_loan);
    let allow_enter_pip = int(parcel)? != 0;
    let _window_type = int(parcel)?;
    let _has_animating_parent = int(parcel)?;
    let _background_color = int(parcel)?;
    let _show_backdrop = int(parcel)?;
    let _will_show_ime = int(parcel)?;
    let rotation = int(parcel)?;
    Ok(value_abi::RemoteTargetFields {
        task_id, mode, leash: leash.into(), start_leash: start_leash.into(), task: task.into(),
        position: position.into(), insets: insets.into(), local_bounds: local_bounds.into(),
        screen_bounds: screen_bounds.into(), start_bounds: start_bounds.into(),
        activity_type: configuration.window.activity_type, order, translucent, allow_enter_pip, rotation,
    })
}

// API: F:android.window.TransitionInfo#CREATOR
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<TransitionInfo>());
}
// API: F:android.window.TransitionInfo#CREATOR
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<TransitionInfo>()));
}

/// Original CREATOR allocation.
/// # Safety
/// Initialized Parcel loan and writable output.
// API: F:android.window.TransitionInfo#CREATOR
#[no_mangle]
pub unsafe extern "C" fn native_transition_info_sdk_read(
    parcel: *const c_void, output: *mut Reference,
) -> *mut c_void {
    finished((|| {
        let parcel = BorrowedParcel::from_raw(parcel.cast_mut().cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let info = TransitionInfo::read_from_parcel(&parcel)?;
        output.write(info.as_reference());
        Ok(())
    })())
}

/// Writes the real allocating-owner object at the original Parcel cursor.
/// # Safety
/// Both loans must stay live across the original Parcel operation.
// API: M:android.window.TransitionInfo#writeToParcel(android.os.Parcel,int)
#[no_mangle]
pub unsafe extern "C" fn native_transition_info_sdk_write(
    info: *const Reference, parcel: *mut c_void, flags: i32,
) -> *mut c_void {
    finished((|| {
        let mut parcel = BorrowedParcel::from_raw(parcel.cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        TransitionInfo::borrowed(info)?.write_to_parcel(&mut parcel, flags)
    })())
}

/// Reads original flags, track, ID and list sizes.
/// # Safety
/// Live TransitionInfo loan and writable result.
// API: M:android.window.TransitionInfo#getType(), M:android.window.TransitionInfo#getFlags(), M:android.window.TransitionInfo#getTrack(), M:android.window.TransitionInfo#getDebugId(), M:android.window.TransitionInfo#getChanges(), M:android.window.TransitionInfo#getRootCount()
#[no_mangle]
pub unsafe extern "C" fn native_transition_info_sdk_fields(
    info: *const Reference, output: *mut value_abi::TransitionFields,
) -> *mut c_void {
    finished((|| {
        let owner = TransitionInfo::borrowed(info)?;
        let (change_count, root_count) = owner.counts();
        output.write(value_abi::TransitionFields {
            transition_type: owner.transition_type(),
            flags: owner.flags(),
            track: owner.track(),
            debug_id: owner.debug_id(),
            change_count,
            root_count,
        });
        Ok(())
    })())
}

/// Reads one original nullable list member, retaining the actual owner references.
/// # Safety
/// Original TransitionInfo loan and writable output/presence slots.
// API: M:android.window.TransitionInfo#getChanges()
#[no_mangle]
pub unsafe extern "C" fn native_transition_info_sdk_change(
    info: *const Reference, index: usize, present: *mut bool,
    output: *mut value_abi::ChangeFields,
) -> *mut c_void {
    finished((|| {
        let Some(change) = TransitionInfo::borrowed(info)?.change_at(index)? else {
            present.write(false);
            return Ok(());
        };
        let fields = change.fields().clone();
        output.write(value_abi::ChangeFields {
            container: change.container().map(|token| token.as_reference()).into(),
            parent: fields.parent.as_ref().map(|token| token.as_reference()).into(),
            last_parent: fields.last_parent.as_ref().map(|token| token.as_reference()).into(),
            leash: change.leash().as_reference(),
            task: fields.task.as_ref().map(task_organizer_owner::task_info_loan).into(),
            snapshot: fields.snapshot.as_ref().map(|surface| surface.as_reference()).into(),
            mode: fields.mode,
            flags: fields.flags,
            start: rect(fields.start_bounds),
            end: rect(fields.end_bounds),
            end_offset: fields.end_offset,
            start_display: fields.start_display,
            end_display: fields.end_display,
            start_rotation: fields.start_rotation,
            end_rotation: fields.end_rotation,
            rotation_animation: fields.rotation_animation,
            snapshot_luma: fields.snapshot_luma,
            end_fixed_rotation: fields.end_fixed_rotation,
            allow_enter_pip: fields.allow_enter_pip,
        });
        present.write(true);
        Ok(())
    })())
}

/// Reads one original nullable root.
/// # Safety
/// Original TransitionInfo loan and writable output/presence slots.
// API: M:android.window.TransitionInfo#getRoot(int)
#[no_mangle]
pub unsafe extern "C" fn native_transition_info_sdk_root(
    info: *const Reference, index: usize, present: *mut bool,
    output: *mut value_abi::RootFields,
) -> *mut c_void {
    finished((|| {
        let Some(root) = TransitionInfo::borrowed(info)?.root_at(index)? else {
            present.write(false);
            return Ok(());
        };
        output.write(value_abi::RootFields {
            display_id: root.display_id,
            leash: root.leash.as_reference(),
            offset: root.offset,
        });
        present.write(true);
        Ok(())
    })())
}

/// Releases original temporary animation surfaces.
/// # Safety
/// Same serialized animation owner through return.
// API: M:android.window.TransitionInfo#releaseAnimSurfaces()
#[no_mangle]
pub unsafe extern "C" fn native_transition_info_sdk_release_animation(
    info: *const Reference,
) -> *mut c_void {
    finished(TransitionInfo::borrowed(info).and_then(|owner| owner.release_anim_surfaces()))
}

/// Releases all original member surfaces.
/// # Safety
/// Same serialized animation owner through return.
// API: M:android.window.TransitionInfo#releaseAllSurfaces()
#[no_mangle]
pub unsafe extern "C" fn native_transition_info_sdk_release_all(
    info: *const Reference,
) -> *mut c_void {
    finished(TransitionInfo::borrowed(info).and_then(|owner| owner.release_all_surfaces()))
}

fn rect(rect: crate::native_rect::Rect) -> [i32; 4] {
    [rect.left, rect.top, rect.right, rect.bottom]
}

fn finished(result: Result<()>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// Constructs the original TransitionInfo used as a sleep merge signal.
/// # Safety
/// output is writable for the newly allocated reference.
// API: C:android.window.TransitionInfo#<init>(int,int)
#[no_mangle]
pub unsafe extern "C" fn native_transition_info_sdk_new(
    transition_type: i32, flags: i32, output: *mut Reference,
) {
    output.write(TransitionInfo::new(transition_type, flags).as_reference());
}

/// Original independence test on one item of the original changes list.
/// # Safety
/// The original TransitionInfo loan and result remain valid for this call.
// API: M:android.window.TransitionInfo#isIndependent(android.window.TransitionInfo.Change,android.window.TransitionInfo)
#[no_mangle]
pub unsafe extern "C" fn native_transition_info_sdk_independent(
    info: *const Reference, index: usize, output: *mut bool,
) -> *mut c_void {
    finished((|| {
        let info = TransitionInfo::borrowed(info)?;
        let change = info.change_at(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        output.write(info.is_independent(&change)?);
        Ok(())
    })())
}

/// Original CloseGuard site update.
/// # Safety
/// The info and UTF-8 callsite are live throughout this call.
// API: M:android.window.TransitionInfo#setUnreleasedWarningCallSiteForAllSurfaces(String)
#[no_mangle]
pub unsafe extern "C" fn native_transition_info_sdk_warning_site(
    info: *const Reference, callsite: *const u8, length: usize,
) -> *mut c_void {
    finished((|| {
        let callsite = std::str::from_utf8(std::slice::from_raw_parts(callsite, length))
            .map_err(CallbackFailure::new)?;
        TransitionInfo::borrowed(info)?.set_unreleased_warning_call_site(callsite)
    })())
}

static REFERENCE_CLASS: native_application_abi::DeclaredReferenceClass =
    native_application_abi::DeclaredReferenceClass::new();
