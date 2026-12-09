// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! API 34 android.window.TransitionInfo, retaining the original task and Surface owners.

use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy::{read_float, read_int, read_string16, write_float, write_string16};
use native_binder_failure_sdk::{status_to_callback_failure, write_int};
use native_handler_runtime::CallbackFailure;
use crate::native_hardware_buffer::HardwareBuffer;
use crate::native_parcel_owner::typed::{write_typed_list, write_typed_object};
use crate::native_rect::Rect;
use crate::native_surface_control_client::SurfaceControl;
use crate::native_window_container_token_client::WindowContainerToken;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::native_activity_task_manager_framework::task_organizer::RunningTaskInfo;

const TRANSIT_CHANGE: i32 = 6;

type Result<T> = std::result::Result<T, CallbackFailure>;

/// Original change modes, flags, geometry and task/snapshot data. Each referenced
/// object remains the allocation chosen by the producer when the member is set.
#[derive(Clone)]
pub struct ChangeFields {
    /// Container used as the animation parent.
    pub parent: Option<Arc<WindowContainerToken>>,
    /// Container that parented this participant before reparenting.
    pub last_parent: Option<Arc<WindowContainerToken>>,
    /// Original participant transition mode.
    pub mode: i32,
    /// Original participant change flags.
    pub flags: i32,
    /// Absolute screen bounds before the transition.
    pub start_bounds: Rect,
    /// Absolute screen bounds after the transition.
    pub end_bounds: Rect,
    /// End position within the assigned parent.
    pub end_offset: [i32; 2],
    /// Actual task snapshot selected by WindowManager.
    pub task: Option<Arc<RunningTaskInfo>>,
    /// The associated task may enter PiP when this transition ends.
    pub allow_enter_pip: bool,
    /// Original start display ID or INVALID_DISPLAY.
    pub start_display: i32,
    /// Original end display ID or INVALID_DISPLAY.
    pub end_display: i32,
    /// Original start Surface rotation or ROTATION_UNDEFINED.
    pub start_rotation: i32,
    /// Original end Surface rotation or ROTATION_UNDEFINED.
    pub end_rotation: i32,
    /// Fixed end rotation of the top activity, when present.
    pub end_fixed_rotation: i32,
    /// The original rotation animation override.
    pub rotation_animation: i32,
    /// Animation background color in ARGB.
    pub background_color: i32,
    /// Temporary snapshot Surface, released by releaseAnimSurfaces.
    pub snapshot: Option<Arc<SurfaceControl>>,
    /// Snapshot luma, carried even when the snapshot is absent.
    pub snapshot_luma: f32,
}

impl Default for ChangeFields {
    fn default() -> Self {
        Self {
            parent: None, last_parent: None, mode: 0, flags: 0,
            start_bounds: Rect::default(), end_bounds: Rect::default(), end_offset: [0; 2],
            task: None, allow_enter_pip: false, start_display: -1, end_display: -1,
            start_rotation: -1, end_rotation: -1, end_fixed_rotation: -1,
            rotation_animation: -1, background_color: 0, snapshot: None, snapshot_luma: 0.0,
        }
    }
}

/// Original TransitionInfo.Change. Its fixed container and mutable fields are
/// owned by this object and shared while it belongs to the same transition.
pub struct Change {
    container: Option<Arc<WindowContainerToken>>,
    leash: Arc<SurfaceControl>,
    fields: Mutex<ChangeFields>,
}

impl Change {
    /// Constructs one Change with the original reference and default fields.
    pub fn new(container: Option<Arc<WindowContainerToken>>, leash: Arc<SurfaceControl>) -> Arc<Self> {
        Arc::new(Self { container, leash, fields: Mutex::new(ChangeFields::default()) })
    }

    /// Same original nullable token.
    pub fn container(&self) -> Option<&Arc<WindowContainerToken>> {
        self.container.as_ref()
    }

    /// Same SurfaceControl returned from getLeash.
    pub fn leash(&self) -> &Arc<SurfaceControl> {
        &self.leash
    }

    /// Short field access for same-platform producers and consumers. Binder calls
    /// and foreign callbacks take place outside this field lock.
    pub fn fields(&self) -> MutexGuard<'_, ChangeFields> {
        lock(&self.fields)
    }

    fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Arc<Self>> {
        let container = read_token(parcel);
        let parent = read_token(parcel);
        let last_parent = read_token(parcel);
        let leash = read_surface(parcel)?;
        let fields = ChangeFields {
            parent,
            last_parent,
            mode: read_int(parcel),
            flags: read_int(parcel),
            start_bounds: Rect::read_from_parcel(parcel),
            end_bounds: Rect::read_from_parcel(parcel),
            end_offset: [read_int(parcel), read_int(parcel)],
            task: crate::native_activity_task_manager_framework::task_info_parcel::read_typed(parcel)?,
            allow_enter_pip: read_int(parcel) != 0,
            start_display: read_int(parcel),
            end_display: read_int(parcel),
            start_rotation: read_int(parcel),
            end_rotation: read_int(parcel),
            end_fixed_rotation: read_int(parcel),
            rotation_animation: read_int(parcel),
            background_color: read_int(parcel),
            snapshot: read_typed(parcel, read_surface)?,
            snapshot_luma: read_float(parcel),
        };
        Ok(Arc::new(Self { container, leash, fields: Mutex::new(fields) }))
    }

    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32) -> Result<()> {
        let fields = self.fields().clone();
        write_token(parcel, self.container.as_deref(), flags)?;
        write_token(parcel, fields.parent.as_deref(), flags)?;
        write_token(parcel, fields.last_parent.as_deref(), flags)?;
        self.leash.write_to_parcel(parcel, flags)?;
        write_int(parcel, fields.mode)?;
        write_int(parcel, fields.flags)?;
        write_rect(parcel, &fields.start_bounds)?;
        write_rect(parcel, &fields.end_bounds)?;
        write_point(parcel, fields.end_offset)?;
        write_typed_object(parcel, fields.task.as_deref(), flags, &crate::native_activity_task_manager_framework::task_info_parcel::write)?;
        for value in [
            i32::from(fields.allow_enter_pip), fields.start_display, fields.end_display,
            fields.start_rotation, fields.end_rotation, fields.end_fixed_rotation,
            fields.rotation_animation, fields.background_color,
        ] {
            write_int(parcel, value)?;
        }
        write_typed_object(parcel, fields.snapshot.as_deref(), flags, &SurfaceControl::write_to_parcel)?;
        write_float(parcel, fields.snapshot_luma).map_err(status_to_callback_failure)
    }

    fn local_remote_copy(&self) -> Result<Arc<Self>> {
        let leash = SurfaceControl::copy_of(&self.leash, "localRemote")?;
        let mut fields = self.fields().clone();
        fields.snapshot = fields.snapshot.as_ref().map(|snapshot|
            SurfaceControl::copy_of(snapshot, "localRemote")).transpose()?;
        Ok(Arc::new(Self { container: self.container.clone(), leash, fields: Mutex::new(fields) }))
    }

    fn release_snapshot(&self) -> Result<()> {
        let snapshot = self.fields().snapshot.clone();
        if let Some(snapshot) = snapshot {
            snapshot.release()?;
            let retired = self.fields().snapshot.take();
            drop(retired);
        }
        Ok(())
    }
}

/// Original TransitionInfo.Root, with one temporary animation root leash.
pub struct Root {
    /// This root serves the corresponding display.
    pub display_id: i32,
    /// Same original animation leash for that display.
    pub leash: Arc<SurfaceControl>,
    /// Offset from display coordinates, as in the original final Point.
    pub offset: [i32; 2],
}

impl Root {
    fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Arc<Self>> {
        let display_id = read_int(parcel);
        let leash = read_surface(parcel)?;
        leash.set_unreleased_warning_call_site("TransitionInfo.Root")?;
        let offset = [read_int(parcel), read_int(parcel)];
        Ok(Arc::new(Self { display_id, leash, offset }))
    }

    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32) -> Result<()> {
        write_int(parcel, self.display_id)?;
        self.leash.write_to_parcel(parcel, flags)?;
        write_point(parcel, self.offset)
    }

    fn local_remote_copy(&self) -> Result<Arc<Self>> {
        let leash = SurfaceControl::copy_of(&self.leash, "localRemote")?;
        Ok(Arc::new(Self { display_id: self.display_id, leash, offset: self.offset }))
    }
}

/// Original opening or closing activity animation override.
#[derive(Clone, Copy)]
pub struct CustomActivityTransition {
    /// Resource ID for the enter animation.
    pub enter: i32,
    /// Resource ID for the exit animation.
    pub exit: i32,
    /// Background color used behind this particular animation.
    pub background_color: i32,
}

impl CustomActivityTransition {
    fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Self> {
        Ok(Self {
            enter: read_int(parcel),
            exit: read_int(parcel),
            background_color: read_int(parcel),
        })
    }

    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, _flags: i32) -> Result<()> {
        write_int(parcel, self.enter)?;
        write_int(parcel, self.exit)?;
        write_int(parcel, self.background_color)
    }
}

/// Original animation options shared by a TransitionInfo and its local remote copy.
pub struct AnimationOptions {
    /// Selected animation type.
    pub animation_type: i32,
    /// Resource ID for the enter animation.
    pub enter: i32,
    /// Resource ID for the exit animation.
    pub exit: i32,
    /// Animation background color in ARGB.
    pub background_color: i32,
    /// Whether to apply this override to the task rather than the activity.
    pub override_task_transition: bool,
    /// Package of the chosen animation resources.
    pub package: Option<Vec<u16>>,
    /// Origin bounds for a customized animation.
    pub bounds: Rect,
    /// HardwareBuffer held by the actual animation options owner.
    pub thumbnail: Option<HardwareBuffer>,
    /// Window animation style resource ID.
    pub animations: i32,
    /// Customized open animation, if specified.
    pub open: Option<CustomActivityTransition>,
    /// Customized close animation, if specified.
    pub close: Option<CustomActivityTransition>,
}

impl AnimationOptions {
    fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Arc<Self>> {
        Ok(Arc::new(Self {
            animation_type: read_int(parcel),
            enter: read_int(parcel),
            exit: read_int(parcel),
            background_color: read_int(parcel),
            override_task_transition: read_int(parcel) != 0,
            package: read_string16(parcel),
            bounds: Rect::read_from_parcel(parcel),
            thumbnail: if read_int(parcel) != 0 {
                unsafe { HardwareBuffer::from_borrowed_parcel(Some(parcel))? }
            } else {
                None
            },
            animations: read_int(parcel),
            open: read_typed(parcel, CustomActivityTransition::read_from_parcel)?,
            close: read_typed(parcel, CustomActivityTransition::read_from_parcel)?,
        }))
    }

    fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32) -> Result<()> {
        for value in [self.animation_type, self.enter, self.exit, self.background_color,
            i32::from(self.override_task_transition)] {
            write_int(parcel, value)?;
        }
        write_string16(parcel, self.package.as_deref()).map_err(status_to_callback_failure)?;
        write_rect(parcel, &self.bounds)?;
        write_typed_object(parcel, self.thumbnail.as_ref(), flags, &|buffer, destination, flags| {
            unsafe { buffer.write_to_borrowed_parcel(Some(destination.reborrow()), flags) }
        })?;
        write_int(parcel, self.animations)?;
        write_typed_object(parcel, self.open.as_ref(), flags, &CustomActivityTransition::write_to_parcel)?;
        write_typed_object(parcel, self.close.as_ref(), flags, &CustomActivityTransition::write_to_parcel)
    }
}

struct Fields {
    flags: i32,
    track: i32,
    debug_id: i32,
    changes: Vec<Option<Arc<Change>>>,
    roots: Vec<Option<Arc<Root>>>,
    options: Option<Arc<AnimationOptions>>,
}

/// Original TransitionInfo payload. Typed list order and nullable elements are
/// preserved; actual SurfaceControl and TaskInfo members stay with their owners.
pub struct TransitionInfo {
    transition_type: i32,
    fields: Mutex<Fields>,
}

impl TransitionInfo {
    /// Creates the original empty list of roots and changes for a real transition.
    pub fn new(transition_type: i32, flags: i32) -> Arc<Self> {
        Arc::new(Self { transition_type, fields: Mutex::new(Fields {
            flags, track: 0, debug_id: -1, changes: Vec::new(), roots: Vec::new(), options: None,
        }) })
    }

    /// Original getType.
    pub fn transition_type(&self) -> i32 {
        self.transition_type
    }

    /// Original getFlags.
    pub fn flags(&self) -> i32 {
        lock(&self.fields).flags
    }

    /// Sets the original transition flags.
    pub fn set_flags(&self, flags: i32) {
        lock(&self.fields).flags = flags;
    }

    /// Animation track ID selected by TransitionController.
    pub fn track(&self) -> i32 {
        lock(&self.fields).track
    }

    /// Sets the original track before dispatch to the player.
    pub fn set_track(&self, track: i32) {
        lock(&self.fields).track = track;
    }

    /// Debug-only ID for log correlation.
    pub fn debug_id(&self) -> i32 {
        lock(&self.fields).debug_id
    }

    /// Sets the original best-effort log correlation ID.
    pub fn set_debug_id(&self, id: i32) {
        lock(&self.fields).debug_id = id;
    }

    /// Appends a real change at its Z-ordered index.
    pub fn add_change(&self, change: Arc<Change>) {
        lock(&self.fields).changes.push(Some(change));
    }

    /// Appends the real animation root for a display.
    pub fn add_root(&self, root: Arc<Root>) {
        lock(&self.fields).roots.push(Some(root));
    }

    /// Short list loan. Use a retained member when calling another owner.
    pub fn changes(&self) -> Vec<Option<Arc<Change>>> {
        lock(&self.fields).changes.clone()
    }

    /// Short list loan over the original roots.
    pub fn roots(&self) -> Vec<Option<Arc<Root>>> {
        lock(&self.fields).roots.clone()
    }

    /// Same current ready list lengths.
    pub fn counts(&self) -> (usize, usize) {
        let fields = lock(&self.fields);
        (fields.changes.len(), fields.roots.len())
    }

    /// Reads the original indexed nullable Change.
    pub fn change_at(&self, index: usize) -> Result<Option<Arc<Change>>> {
        lock(&self.fields).changes.get(index).cloned()
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)
    }

    /// Reads the original indexed nullable Root.
    pub fn root_at(&self, index: usize) -> Result<Option<Arc<Root>>> {
        lock(&self.fields).roots.get(index).cloned()
            .ok_or_else(native_throwable_sdk::index_out_of_bounds_failure)
    }

    /// Original animation options, if supplied by the window owner.
    pub fn options(&self) -> Option<Arc<AnimationOptions>> {
        lock(&self.fields).options.clone()
    }

    /// Retains the actual options object without copying its HardwareBuffer.
    pub fn set_options(&self, options: Option<Arc<AnimationOptions>>) {
        let retired = std::mem::replace(&mut lock(&self.fields).options, options);
        drop(retired);
    }

    /// Finds the highest-index change representing the original token.
    pub fn find_change(&self, token: &WindowContainerToken) -> Result<Option<Arc<Change>>> {
        for change in self.changes().into_iter().rev() {
            let change = change.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if let Some(container) = change.container() {
                if token.as_binder_original()? == container.as_binder_original()? {
                    return Ok(Some(change));
                }
            }
        }
        Ok(None)
    }

    /// Index of the animation root for this display, or -1.
    pub fn find_root_index(&self, display_id: i32) -> Result<i32> {
        for (index, root) in self.roots().into_iter().enumerate() {
            let root = root.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            if root.display_id == display_id {
                return Ok(index as i32);
            }
        }
        Ok(-1)
    }

    /// Original isIndependent parent-walk used by animation handlers.
    pub fn is_independent(&self, change: &Change) -> Result<bool> {
        let (mode, parent) = {
            let fields = change.fields();
            (fields.mode, fields.parent.clone())
        };
        let Some(mut parent) = parent else { return Ok(true); };
        if mode == TRANSIT_CHANGE {
            return Ok(false);
        }
        while let Some(change) = self.find_change(&parent)? {
            let fields = change.fields();
            if fields.mode != TRANSIT_CHANGE {
                return Ok(false);
            }
            let Some(next) = fields.parent.clone() else { return Ok(true); };
            parent = next;
        }
        Ok(false)
    }

    /// Original temporary snapshot and display-root release order.
    pub fn release_anim_surfaces(&self) -> Result<()> {
        for change in self.changes().into_iter().rev() {
            change.ok_or_else(native_throwable_sdk::null_pointer_failure)?.release_snapshot()?;
        }
        for root in self.roots() {
            root.ok_or_else(native_throwable_sdk::null_pointer_failure)?.leash.release()?;
        }
        Ok(())
    }

    /// Original releaseAllSurfaces also releases participant leashes.
    pub fn release_all_surfaces(&self) -> Result<()> {
        self.release_anim_surfaces()?;
        for change in self.changes().into_iter().rev() {
            change.ok_or_else(native_throwable_sdk::null_pointer_failure)?.leash.release()?;
        }
        Ok(())
    }

    /// Original reverse CloseGuard call-site publication for participant leashes.
    pub fn set_unreleased_warning_call_site(&self, callsite: &str) -> Result<()> {
        for change in self.changes().into_iter().rev() {
            change.ok_or_else(native_throwable_sdk::null_pointer_failure)?.leash
                .set_unreleased_warning_call_site(callsite)?;
        }
        Ok(())
    }

    /// Copies only the Surface wrappers that a local recipient is expected to release.
    pub fn local_remote_copy(&self) -> Result<Arc<Self>> {
        let (flags, track, debug_id) = {
            let fields = lock(&self.fields);
            (fields.flags, fields.track, fields.debug_id)
        };
        let result = Self::new(self.transition_type, flags);
        result.set_track(track);
        result.set_debug_id(debug_id);
        for change in self.changes() {
            result.add_change(change.ok_or_else(native_throwable_sdk::null_pointer_failure)?.local_remote_copy()?);
        }
        for root in self.roots() {
            result.add_root(root.ok_or_else(native_throwable_sdk::null_pointer_failure)?.local_remote_copy()?);
        }
        result.set_options(self.options());
        Ok(result)
    }

    /// Original CREATOR body, following API 34 order and using existing CREATORs.
    pub fn read_from_parcel(parcel: &BorrowedParcel<'_>) -> Result<Arc<Self>> {
        let transition_type = read_int(parcel);
        let flags = read_int(parcel);
        let changes = read_list(parcel, Change::read_from_parcel)?;
        let roots = read_list(parcel, Root::read_from_parcel)?;
        let options = read_typed(parcel, AnimationOptions::read_from_parcel)?;
        let debug_id = read_int(parcel);
        let track = read_int(parcel);
        Ok(Arc::new(Self { transition_type, fields: Mutex::new(Fields {
            flags, track, debug_id, changes, roots, options,
        }) }))
    }

    /// Original writeTypedList of changes uses flags zero; roots/options keep caller flags.
    pub fn write_to_parcel(&self, parcel: &mut BorrowedParcel<'_>, flags: i32) -> Result<()> {
        write_int(parcel, self.transition_type)?;
        write_int(parcel, self.flags())?;
        write_typed_list(parcel, Some(self), 0,
            &|info| Ok(lock(&info.fields).changes.len() as i32),
            &|info, index| Ok(lock(&info.fields).changes[index as usize].clone()),
            &|change, parcel, flags| Change::write_to_parcel(change, parcel, flags))?;
        write_typed_list(parcel, Some(self), flags,
            &|info| Ok(lock(&info.fields).roots.len() as i32),
            &|info, index| Ok(lock(&info.fields).roots[index as usize].clone()),
            &|root, parcel, flags| Root::write_to_parcel(root, parcel, flags))?;
        write_typed_object(parcel, self.options().as_deref(), flags, &AnimationOptions::write_to_parcel)?;
        write_int(parcel, self.debug_id())?;
        write_int(parcel, self.track())
    }
}

fn lock<T>(fields: &Mutex<T>) -> MutexGuard<'_, T> {
    fields.lock().unwrap_or_else(PoisonError::into_inner)
}

fn read_token(parcel: &BorrowedParcel<'_>) -> Option<Arc<WindowContainerToken>> {
    (read_int(parcel) != 0).then(|| WindowContainerToken::read_from_parcel(parcel))
}

fn write_token(parcel: &mut BorrowedParcel<'_>, token: Option<&WindowContainerToken>, flags: i32) -> Result<()> {
    write_typed_object(parcel, token, flags, &|token, parcel, _| token.write_to_parcel(parcel))
}

fn read_surface(parcel: &BorrowedParcel<'_>) -> Result<Arc<SurfaceControl>> {
    let leash = SurfaceControl::new_uninitialized();
    leash.read_from_parcel(Some(parcel))?;
    Ok(leash)
}

pub(super) fn read_typed<T>(parcel: &BorrowedParcel<'_>,
    read: impl FnOnce(&BorrowedParcel<'_>) -> Result<T>,
) -> Result<Option<T>> {
    if read_int(parcel) == 0 { Ok(None) } else { read(parcel).map(Some) }
}

fn read_list<T>(parcel: &BorrowedParcel<'_>, read: impl Fn(&BorrowedParcel<'_>) -> Result<T>)
    -> Result<Vec<Option<T>>> {
    let count = read_int(parcel);
    // Parcelable readTypedList starts with the original empty ArrayList.
    let mut output = Vec::new();
    for _ in 0..count {
        let item = read_typed(parcel, &read)?;
        output.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        output.push(item);
    }
    Ok(output)
}

pub(super) fn write_rect(parcel: &mut BorrowedParcel<'_>, value: &Rect) -> Result<()> {
    value.write_to_parcel(parcel)
}

fn write_point(parcel: &mut BorrowedParcel<'_>, value: [i32; 2]) -> Result<()> {
    write_int(parcel, value[0])?;
    write_int(parcel, value[1])
}
