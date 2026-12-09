// Copyright (C) 2023 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

use crate::{
    display_controller::{DisplayController, OnDisplaysChangedListener},
    display_layout::context_resources,
    handler_executor::{HandlerExecutor, Runnable},
};
use native_application_abi::{Reference, SharedReference};
use native_application_client::InwardApplicationContext;
use native_configuration_client::Configuration;
use native_context_sdk::Context;
use native_display_area_organizer_sdk::{Callbacks, DisplayAreaOrganizer, Info, InfoLoan};
use native_display_change_sdk::WindowContainerTransaction;
use native_handler_runtime::CallbackFailure;
use native_print_writer_output_sdk::PrintWriter;
use native_rotation_utils_sdk::rotate_insets;
use native_surface_control_sdk::{SurfaceControl, Transaction};
use native_task_organizer_sdk::WindowContainerToken;
use once_cell::sync::OnceCell;
use std::{ffi::c_void, sync::{Arc, Mutex, MutexGuard, PoisonError, Weak}};

const TAG: &str = "HideDisplayCutoutOrganizer";
const DEFAULT_DISPLAY: i32 = 0;
const FEATURE_HIDE_DISPLAY_CUTOUT: i32 = 6;

#[derive(Clone, Copy, Default)]
struct Geometry {
    default_bounds: [i32; 4],
    default_insets: [i32; 4],
    bounds: [i32; 4],
    insets: [i32; 4],
    offset: [i32; 2],
    rotation: i32,
    status_bar_height: i32,
}

impl Geometry {
    fn natural_bounds(&self, width: i32, height: i32) -> [i32; 4] {
        if self.flips_dimensions() { [0, 0, height, width] } else { [0, 0, width, height] }
    }

    fn changed_bounds(&self, natural: [i32; 4]) -> bool {
        let [left, top, right, bottom] = self.default_bounds;
        left >= right || top >= bottom || self.default_bounds != natural
    }

    fn flips_dimensions(&self) -> bool {
        matches!(self.rotation, 1 | 3)
    }

    fn start_bounds_update(&mut self) -> Result<(), CallbackFailure> {
        self.bounds = self.default_bounds;
        self.offset = [0; 2];
        self.insets = rotate_insets(self.default_insets, self.rotation)?;
        if self.flips_dimensions() {
            self.bounds.swap(0, 1);
            self.bounds.swap(2, 3);
        }
        self.bounds[0] = self.bounds[0].wrapping_add(self.insets[0]);
        self.bounds[1] = self.bounds[1].wrapping_add(self.insets[1]);
        self.bounds[2] = self.bounds[2].wrapping_sub(self.insets[2]);
        self.bounds[3] = self.bounds[3].wrapping_sub(self.insets[3]);
        Ok(())
    }

    fn finish_bounds_update(&mut self, status_bar_height: i32) {
        self.status_bar_height = status_bar_height;
        if self.insets[1] != 0 {
            self.bounds[1] = self.status_bar_height.max(self.insets[1]);
        }
        self.offset = [self.bounds[0], self.bounds[1]];
    }
}

#[derive(Clone)]
struct Area {
    hash: i32,
    token: WindowContainerToken,
    leash: SurfaceControl,
}

/// The component owns the organizer. Binder only roots it for a dispatch, and
/// executor work retains the received Info and leash until the callback returns.
pub(crate) struct HideDisplayCutoutOrganizer {
    context: InwardApplicationContext,
    displays: Weak<DisplayController>,
    executor: Arc<HandlerExecutor>,
    base: OnceCell<DisplayAreaOrganizer>,
    listener: Arc<dyn OnDisplaysChangedListener>,
    geometry: Mutex<Geometry>,
    areas: Mutex<Vec<Area>>,
}

struct DisplayListener(Weak<HideDisplayCutoutOrganizer>);

impl HideDisplayCutoutOrganizer {
    pub(crate) fn new(
        context: InwardApplicationContext,
        displays: &Arc<DisplayController>,
        executor: Arc<HandlerExecutor>,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let _root = context.rooted()?;
        let source = context.source_binding().clone();
        let owner = Arc::new_cyclic(|this| Self {
            context,
            displays: Arc::downgrade(displays),
            executor,
            base: OnceCell::new(),
            listener: Arc::new(DisplayListener(this.clone())),
            geometry: Mutex::new(Geometry::default()),
            areas: Mutex::new(Vec::new()),
        });
        let callbacks = Callbacks {
            object: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
                Arc::into_raw(Arc::new(Arc::downgrade(&owner))).cast(),
                retain,
                release,
            )) },
            root: root_owner,
            appeared,
            vanished,
            changed,
        };
        let base = DisplayAreaOrganizer::new(callbacks, &source)?;
        owner.base.set(base).map_err(|_| native_throwable_sdk::illegal_state_message(None))?;
        Ok(owner)
    }

    fn base(&self) -> Result<&DisplayAreaOrganizer, CallbackFailure> {
        self.base.get().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    fn displays(&self) -> Result<Arc<DisplayController>, CallbackFailure> {
        self.displays.upgrade().ok_or_else(native_throwable_sdk::null_pointer_failure)
    }

    pub(crate) fn enable(&self) -> Result<(), CallbackFailure> {
        let displays = self.displays()?;
        displays.add_display_window_listener(self.listener.clone())?;
        if let Some(layout) = displays.get_display_layout(DEFAULT_DISPLAY) {
            lock(&self.geometry).rotation = layout.rotation();
        }
        let list = self.base()?.register(FEATURE_HIDE_DISPLAY_CUTOUT)?;
        for index in 0..list.len() {
            let entry = list.get(index)?;
            let info = entry.info().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            let leash = entry.leash().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.add_area(&info, leash)?;
        }
        self.update_bounds_and_offsets()?;
        self.apply_all()
    }

    pub(crate) fn disable(&self) -> Result<(), CallbackFailure> {
        {
            let mut geometry = lock(&self.geometry);
            geometry.bounds = [0; 4];
            geometry.offset = [0; 2];
        }
        self.displays()?.remove_display_window_listener(&self.listener);
        self.base()?.unregister()
    }

    fn display_changed(&self, display_id: i32) -> Result<(), CallbackFailure> {
        if display_id != DEFAULT_DISPLAY {
            return Ok(());
        }
        let Some(layout) = self.displays()?.get_display_layout(DEFAULT_DISPLAY) else {
            return Ok(());
        };
        let changed = {
            let mut geometry = lock(&self.geometry);
            let rotation = layout.rotation();
            let rotation_changed = geometry.rotation != rotation;
            geometry.rotation = rotation;
            rotation_changed || geometry.changed_bounds(geometry.natural_bounds(layout.width(), layout.height()))
        };
        if changed {
            self.update_bounds_and_offsets()?;
            self.apply_all()?;
        }
        Ok(())
    }

    fn update_bounds_and_offsets(&self) -> Result<(), CallbackFailure> {
        let displays = self.displays()?;
        let layout = displays.get_display_layout(DEFAULT_DISPLAY);
        let geometry = *lock(&self.geometry);
        if let Some(layout) = layout {
            let natural = geometry.natural_bounds(layout.width(), layout.height());
            if geometry.changed_bounds(natural) {
                lock(&self.geometry).default_bounds = natural;
                let insets = match displays.get_display(DEFAULT_DISPLAY)? {
                    Some(display) => display.cutout()?.map_or([0; 4], |cutout|
                        std::array::from_fn(|side| cutout.safe_inset(side))),
                    None => [0; 4],
                };
                let insets = if geometry.rotation == 0 {
                    insets
                } else {
                    rotate_insets(insets, 4 - geometry.rotation)?
                };
                let mut updated = lock(&self.geometry);
                updated.default_insets = insets;
            }
        }
        lock(&self.geometry).start_bounds_update()?;

        let application = self.context.rooted()?;
        let context = Context::from_borrowed(application.as_abi());
        let resources = context_resources(&context)?;
        let display = context.display()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let cutout = display.cutout()?;
        let status_bar_height = native_system_bar_utils_sdk::status_bar_height(&resources, cutout.as_ref())?;
        lock(&self.geometry).finish_bounds_update(status_bar_height);
        Ok(())
    }

    fn index_of(areas: &[Area], hash: i32, token: &WindowContainerToken) -> Result<Result<usize, usize>, CallbackFailure> {
        let mut index = areas.partition_point(|area| area.hash < hash);
        while let Some(area) = areas.get(index).filter(|area| area.hash == hash) {
            if area.token.equals(Some(token))? {
                return Ok(Ok(index));
            }
            index += 1;
        }
        Ok(Err(index))
    }

    fn add_area(&self, info: &Info, leash: SurfaceControl) -> Result<bool, CallbackFailure> {
        if info.display_id() != DEFAULT_DISPLAY {
            return Ok(false);
        }
        let token = info.token();
        let hash = token.hash_code()?;
        let mut areas = lock(&self.areas);
        match Self::index_of(&areas, hash, &token)? {
            Ok(_) => {
                warn_token("Already appeared token: ", &token)?;
                Ok(false)
            }
            Err(index) => {
                areas.insert(index, Area { hash, token, leash });
                Ok(true)
            }
        }
    }

    fn on_appeared(&self, info: &Info, leash: SurfaceControl) -> Result<(), CallbackFailure> {
        leash.set_unreleased_warning_call_site("HideDisplayCutoutOrganizer.onDisplayAreaAppeared")?;
        if self.add_area(info, leash.clone())? {
            self.apply_areas([(info.token(), leash)])?;
        }
        Ok(())
    }

    fn on_vanished(&self, info: &Info) -> Result<(), CallbackFailure> {
        let token = info.token();
        let hash = token.hash_code()?;
        let mut areas = lock(&self.areas);
        let Ok(index) = Self::index_of(&areas, hash, &token)? else {
            return warn_token("Unrecognized token: ", &token);
        };
        let leash = areas[index].leash.clone();
        self.apply_areas([(token, leash.clone())])?;
        leash.release()?;
        areas.remove(index);
        Ok(())
    }

    fn apply_all(&self) -> Result<(), CallbackFailure> {
        let areas = lock(&self.areas).clone();
        self.apply_areas(areas.into_iter().map(|area| (area.token, area.leash)))
    }

    fn apply_areas(
        &self, areas: impl IntoIterator<Item = (WindowContainerToken, SurfaceControl)>,
    ) -> Result<(), CallbackFailure> {
        let wct = WindowContainerTransaction::new()?;
        let surface = Transaction::new()?;
        let geometry = *lock(&self.geometry);
        let [left, top, right, bottom] = geometry.bounds;
        let [x, y] = geometry.offset;
        for (token, leash) in areas {
            wct.set_bounds(&token, left, top, right, bottom)?;
            surface.set_position(Some(&leash), x as f32, y as f32)?;
            surface.set_window_crop_size(Some(&leash),
                right.wrapping_sub(left), bottom.wrapping_sub(top))?;
        }
        wct.apply()?;
        surface.apply()
    }

    pub(crate) fn dump(&self, writer: &PrintWriter) -> Result<(), CallbackFailure> {
        let mut areas = "  mDisplayAreaMap={".encode_utf16().collect::<Vec<_>>();
        for (index, area) in lock(&self.areas).iter().enumerate() {
            if index != 0 {
                areas.extend(", ".encode_utf16());
            }
            areas.extend(area.token.to_string_units()?);
            areas.push(u16::from(b'='));
            areas.extend(area.leash.object_to_string()?);
        }
        areas.push(u16::from(b'}'));
        writer.println(Some(&format!("{TAG} states: ").encode_utf16().collect::<Vec<_>>()))?;
        writer.println(Some(&areas))?;

        let display = self.displays()?.get_display_layout(DEFAULT_DISPLAY);
        let geometry = *lock(&self.geometry);
        let natural = display.map_or([0; 4], |layout| geometry.natural_bounds(layout.width(), layout.height()));
        for (name, rect) in [
            ("getDisplayBoundsOfNaturalOrientation()", natural),
            ("mDefaultDisplayBounds", geometry.default_bounds),
            ("mCurrentDisplayBounds", geometry.bounds),
        ] {
            let [left, top, right, bottom] = rect;
            write_line(writer, format!("  {name}=Rect({left}, {top} - {right}, {bottom})"))?;
        }
        for (name, insets) in [
            ("mDefaultCutoutInsets", geometry.default_insets),
            ("mCurrentCutoutInsets", geometry.insets),
        ] {
            let [left, top, right, bottom] = insets;
            write_line(writer, format!("  {name}=Insets{{left={left}, top={top}, right={right}, bottom={bottom}}}"))?;
        }
        for (name, value) in [
            ("mRotation", geometry.rotation),
            ("mStatusBarHeight", geometry.status_bar_height),
            ("mOffsetX", geometry.offset[0]),
            ("mOffsetY", geometry.offset[1]),
        ] {
            write_line(writer, format!("  {name}={value}"))?;
        }
        Ok(())
    }
}

impl OnDisplaysChangedListener for DisplayListener {
    fn on_display_added(&self, display_id: i32) -> Result<(), CallbackFailure> {
        if let Some(owner) = self.0.upgrade() {
            owner.display_changed(display_id)?;
        }
        Ok(())
    }

    fn on_display_configuration_changed(
        &self, display_id: i32, _configuration: Option<&Configuration>,
    ) -> Result<(), CallbackFailure> {
        self.on_display_added(display_id)
    }
}

fn warn_token(prefix: &str, token: &WindowContainerToken) -> Result<(), CallbackFailure> {
    let tag = TAG.encode_utf16().collect::<Vec<_>>();
    let mut message = prefix.encode_utf16().collect::<Vec<_>>();
    message.extend(token.to_string_units()?);
    native_log_output::warning_nullable(native_log_output::MAIN, Some(&tag), Some(&message))?;
    Ok(())
}

fn write_line(writer: &PrintWriter, value: String) -> Result<(), CallbackFailure> {
    writer.println(Some(&value.encode_utf16().collect::<Vec<_>>()))
}

fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

fn complete(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

unsafe fn enclosing(data: *const c_void) -> Result<Arc<HideDisplayCutoutOrganizer>, CallbackFailure> {
    (*data.cast::<Weak<HideDisplayCutoutOrganizer>>()).upgrade()
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}

// API: C:android.window.DisplayAreaOrganizer#<init>(java.util.concurrent.Executor)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Weak<HideDisplayCutoutOrganizer>>());
}
// API: C:android.window.DisplayAreaOrganizer#<init>(java.util.concurrent.Executor)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Weak<HideDisplayCutoutOrganizer>>()));
}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_owner(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<HideDisplayCutoutOrganizer>());
}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_owner(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<HideDisplayCutoutOrganizer>()));
}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn root_owner(data: *const c_void, output: *mut Reference) -> *mut c_void {
    complete((|| {
        output.write(unsafe { Reference::from_raw_parts(
            Arc::into_raw(enclosing(data)?).cast(),
            retain_owner,
            release_owner,
        ) });
        Ok(())
    })())
}
// API: M:android.window.DisplayAreaOrganizer#onDisplayAreaAppeared(android.window.DisplayAreaInfo,android.view.SurfaceControl)
unsafe extern "C" fn appeared(data: *const c_void, info: *const InfoLoan, leash: *const Reference) -> *mut c_void {
    complete((|| {
        let owner = enclosing(data)?;
        let info = info.as_ref().map(|info| Info::from_borrowed(info));
        let leash = leash.as_ref().map(|leash| SurfaceControl::from_reference(leash));
        let executor = owner.executor.clone();
        executor.execute(Runnable::new(move || owner.on_appeared(
            info.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?,
            leash.clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?,
        )))
    })())
}
// API: M:android.window.DisplayAreaOrganizer#onDisplayAreaVanished(android.window.DisplayAreaInfo)
unsafe extern "C" fn vanished(data: *const c_void, info: *const InfoLoan) -> *mut c_void {
    complete((|| {
        let owner = enclosing(data)?;
        let info = info.as_ref().map(|info| Info::from_borrowed(info));
        let executor = owner.executor.clone();
        executor.execute(Runnable::new(move || owner.on_vanished(
            info.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?,
        )))
    })())
}
// API: M:android.window.DisplayAreaOrganizer#onDisplayAreaInfoChanged(android.window.DisplayAreaInfo)
unsafe extern "C" fn changed(data: *const c_void, info: *const InfoLoan) -> *mut c_void {
    complete((|| {
        let owner = enclosing(data)?;
        let info = info.as_ref().map(|info| Info::from_borrowed(info));
        owner.executor.execute(Runnable::new(move || {
            let _same_info = &info;
            Ok(()) // The inherited Java callback has no override.
        }))
    })())
}
