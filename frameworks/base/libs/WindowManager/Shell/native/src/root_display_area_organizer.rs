// Copyright (C) 2020 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
//! Original FEATURE_ROOT DisplayAreaOrganizer: constructor registration, reverse
//! synchronous appeared-list consumption and the same executor callback state.
use crate::sorted_map::SortedMap;
use crate::handler_executor::{HandlerExecutor, Runnable};
use native_application_abi::{Reference, SharedReference, SourceBinding};
use native_display_area_organizer_sdk::{Callbacks, DisplayAreaOrganizer, Info, InfoLoan};
use native_handler_runtime::CallbackFailure;
use native_surface_control_sdk::SurfaceControl;
use std::{
    ffi::c_void,
    sync::{Arc, Mutex, MutexGuard, Weak},
};

struct Fields {
    infos: SortedMap<i32, Info>,
    leashes: SortedMap<i32, SurfaceControl>,
}
/// Original Shell root-display organizer. Unlike RootTaskDisplayAreaOrganizer,
/// it creates no per-display ContextWrapper/Binder token or resource update.
pub struct RootDisplayAreaOrganizer {
    base: Mutex<Option<DisplayAreaOrganizer>>,
    fields: Mutex<Fields>,
    executor: Arc<HandlerExecutor>,
    source: SourceBinding,
}
struct Overrides {
    enclosing: Weak<RootDisplayAreaOrganizer>,
}
impl RootDisplayAreaOrganizer {
    /// Original superclass, empty info/leash arrays, registerOrganizer(0), then
    /// reverse direct callbacks for the returned list (not executor submissions).
    pub fn new(
        executor: Arc<HandlerExecutor>,
        source: SourceBinding,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let _root = source.rooted().ok_or_else(retired)?;
        let value = Arc::new(Self {
            base: Mutex::new(None),
            fields: Mutex::new(Fields {
                infos: SortedMap::default(),
                leashes: SortedMap::default(),
            }),
            executor,
            source,
        });
        let overrides = Arc::new(Overrides {
            enclosing: Arc::downgrade(&value),
        });
        {
            let base = DisplayAreaOrganizer::new(
                Callbacks {
                    object: unsafe { SharedReference::from_owned(Reference::from_raw_parts(
                        Arc::into_raw(overrides).cast(),
                        retain,
                        release,
                    )) },
                    root: root_overrides,
                    appeared,
                    vanished,
                    changed,
                },
                &value.source,
            )?;
            let retired = lock(&value.base).replace(base.clone());
            drop(retired);
            let list = base.register(0)?;
            for index in (0..list.len()).rev() {
                let entry = list.get(index)?;
                value.on_appeared(entry.info(), entry.leash())?;
            }
        }
        Ok(value)
    }
    /// Same original nullable info, not reconstructed or read through another owner.
    pub fn info(&self, display_id: i32) -> Option<Info> {
        lock(&self.fields).infos.get(&display_id).cloned()
    }
    /// Same original diagnostic state: RootDisplayAreaOrganizer#currentSize.
    pub fn object_to_string(&self) -> Vec<u16> {
        format!(
            "RootDisplayAreaOrganizer#{}",
            lock(&self.fields).infos.len()
        )
        .encode_utf16()
        .collect()
    }
    fn on_appeared(
        &self,
        info: Option<Info>,
        leash: Option<SurfaceControl>,
    ) -> Result<(), CallbackFailure> {
        let info = info.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if info.feature_id() != 0 {
            let mut message = format!("Unknown feature: {}displayAreaInfo:", info.feature_id())
                .encode_utf16()
                .collect::<Vec<_>>();
            message.extend(info.object_to_string()?);
            return Err(argument(&message));
        }
        let id = info.display_id();
        if let Some(previous) = self.info(id) {
            let mut message = format!("Duplicate DA for displayId: {id} displayAreaInfo:")
                .encode_utf16()
                .collect::<Vec<_>>();
            message.extend(info.object_to_string()?);
            message.extend(" mDisplayAreasInfo.get():".encode_utf16());
            message.extend(previous.object_to_string()?);
            return Err(argument(&message));
        }
        let leash = leash.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        leash.set_unreleased_warning_call_site("RootDisplayAreaOrganizer.onDisplayAreaAppeared")?;
        let old = lock(&self.fields).infos.insert(id, info);
        drop(old);
        let old = lock(&self.fields).leashes.insert(id, leash);
        drop(old);
        Ok(())
    }
    fn require_info(&self, info: Option<Info>, operation: &str) -> Result<Info, CallbackFailure> {
        let info = info.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let id = info.display_id();
        if self.info(id).is_none() {
            let mut message = format!("{operation} Unknown DA displayId: {id} displayAreaInfo:")
                .encode_utf16()
                .collect::<Vec<_>>();
            message.extend(info.object_to_string()?);
            message.extend(" mDisplayAreasInfo.get():null".encode_utf16());
            return Err(argument(&message));
        }
        Ok(info)
    }
    fn on_vanished(&self, info: Option<Info>) -> Result<(), CallbackFailure> {
        let info = self.require_info(info, "onDisplayAreaVanished()")?;
        let id = info.display_id();
        let old = lock(&self.fields).infos.remove(&id);
        drop(old);
        let leash = lock(&self.fields)
            .leashes
            .get(&id)
            .cloned()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        // Remove info -> same actual SurfaceControl.release -> remove leash.
        // A release failure leaves the original partial maps, without rollback.
        leash.release()?;
        let old = lock(&self.fields).leashes.remove(&id);
        drop(old);
        Ok(())
    }
    fn on_changed(&self, info: Option<Info>) -> Result<(), CallbackFailure> {
        let info = self.require_info(info, "onDisplayAreaInfoChanged()")?;
        let old = lock(&self.fields).infos.insert(info.display_id(), info);
        drop(old);
        Ok(())
    }
}
#[derive(Clone)]
enum Event {
    Appeared(Option<Info>, Option<SurfaceControl>),
    Vanished(Option<Info>),
    Changed(Option<Info>),
}
unsafe fn enqueue(data: *const c_void, event: Event) -> Result<(), CallbackFailure> {
    let owner = (*data.cast::<Overrides>())
        .enclosing
        .upgrade()
        .ok_or_else(retired)?;
    let executor = owner.executor.clone();
    executor.execute(Runnable::new(move || match &event {
        Event::Appeared(info, leash) => owner.on_appeared(info.clone(), leash.clone()),
        Event::Vanished(info) => owner.on_vanished(info.clone()),
        Event::Changed(info) => owner.on_changed(info.clone()),
    }))
}
// API: C:android.window.DisplayAreaOrganizer#<init>(java.util.concurrent.Executor)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<Overrides>());
}
// API: C:android.window.DisplayAreaOrganizer#<init>(java.util.concurrent.Executor)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<Overrides>()));
}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn retain_root(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<RootDisplayAreaOrganizer>());
}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn release_root(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<RootDisplayAreaOrganizer>()));
}
// API: M:android.os.IInterface#asBinder()
unsafe extern "C" fn root_overrides(data: *const c_void, output: *mut Reference) -> *mut c_void {
    finished((|| {
        let owner = (*data.cast::<Overrides>())
            .enclosing
            .upgrade()
            .ok_or_else(retired)?;
        output.write(unsafe { Reference::from_raw_parts(
            Arc::into_raw(owner).cast(),
            retain_root,
            release_root,
        ) });
        Ok(())
    })())
}
// API: M:android.window.DisplayAreaOrganizer#onDisplayAreaAppeared(android.window.DisplayAreaInfo,android.view.SurfaceControl)
unsafe extern "C" fn appeared(
    data: *const c_void,
    info: *const InfoLoan,
    leash: *const Reference,
) -> *mut c_void {
    finished(enqueue(
        data,
        Event::Appeared(
            info.as_ref().map(|value| Info::from_borrowed(value)),
            leash.as_ref().map(|value|SurfaceControl::from_reference(value)),
        ),
    ))
}
// API: M:android.window.DisplayAreaOrganizer#onDisplayAreaVanished(android.window.DisplayAreaInfo)
unsafe extern "C" fn vanished(data: *const c_void, info: *const InfoLoan) -> *mut c_void {
    finished(enqueue(
        data,
        Event::Vanished(info.as_ref().map(|value| Info::from_borrowed(value))),
    ))
}
// API: M:android.window.DisplayAreaOrganizer#onDisplayAreaInfoChanged(android.window.DisplayAreaInfo)
unsafe extern "C" fn changed(data: *const c_void, info: *const InfoLoan) -> *mut c_void {
    finished(enqueue(
        data,
        Event::Changed(info.as_ref().map(|value| Info::from_borrowed(value))),
    ))
}
fn argument(message: &[u16]) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(message))
}
fn retired() -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(
        std::io::ErrorKind::BrokenPipe,
        "NativeBoundary: RootDisplayAreaOrganizer original enclosing source was retired",
    ))
}
fn finished(result: Result<(), CallbackFailure>) -> *mut c_void {
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

