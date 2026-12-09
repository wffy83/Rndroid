// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Android 14 android.window.TaskSnapshot shared by WMS, ATMS and the Framework parcel client.
#[cfg(native_framework_libcore)]
use crate::native_system_clock_client;
use crate::native_activity_task_manager_framework::ActivityTaskManager;
use binder::{binder_impl::{BorrowedParcel, FIRST_CALL_TRANSACTION, TransactionCode}, StatusCode};
use native_binder_death::proxy;
use native_binder_failure_sdk::{self as wire, BinderTransactionFailure};
use native_handler_runtime::CallbackFailure;
use crate::native_hardware_buffer::HardwareBuffer;
use crate::native_intent::{component_reference::ComponentReference, Utf16ComponentName};
use crate::native_rect::Rect;
use native_utf16::EncodeUtf16 as _;

/// Original IActivityTaskManager.getTaskSnapshot transaction.
pub const TRANSACTION_GET_TASK_SNAPSHOT: TransactionCode = FIRST_CALL_TRANSACTION + 69;
/// Original IActivityTaskManager.takeTaskSnapshot transaction.
pub const TRANSACTION_TAKE_TASK_SNAPSHOT: TransactionCode = FIRST_CALL_TRANSACTION + 70;
type Result<T> = std::result::Result<T, CallbackFailure>;

/// Original TaskSnapshot fields with one owned HardwareBuffer reference.
pub struct TaskSnapshot {
    /// Original snapshot identity in wall clock milliseconds.
    pub id: i64,
    /// Capture or acquisition time in local elapsed realtime nanoseconds.
    pub capture_time: i64,
    /// The actual component selected for this capture.
    pub top_activity: Option<ComponentReference>,
    /// The original GraphicBuffer, or null for a snapshot received without pixels.
    pub buffer: Option<HardwareBuffer>,
    /// Ordinal of the corresponding shared ColorSpace.Named.
    pub color_space_id: i32,
    /// Configuration orientation at the time of capture.
    pub orientation: i32,
    /// The display rotation of the captured task.
    pub rotation: i32,
    /// Unscaled task width and height.
    pub task_size: Option<[i32; 2]>,
    /// System bar and letterbox insets in unscaled task coordinates.
    pub content_insets: Option<Rect>,
    /// Letterbox insets alone, in unscaled task coordinates.
    pub letterbox_insets: Option<Rect>,
    /// This snapshot came from the lower-resolution disk image.
    pub low_resolution: bool,
    /// The image contains task layers as opposed to the original app-theme artwork.
    pub real_snapshot: bool,
    /// The original task windowing mode.
    pub windowing_mode: i32,
    /// Appearance flags of the top fullscreen nontransparent window.
    pub appearance: i32,
    /// Whether task output may be translucent.
    pub translucent: bool,
    /// Whether the task image already includes the visible IME surface.
    pub has_ime_surface: bool,
}

fn status(error: StatusCode) -> CallbackFailure { wire::status_to_callback_failure(error.into()) }

fn write_geometry(parcel: &mut BorrowedParcel<'_>, values: Option<&[i32]>) -> Result<()> {
    parcel.write(&i32::from(values.is_some())).map_err(status)?;
    if let Some(values) = values {
        for value in values { parcel.write(value).map_err(status)?; }
    }
    Ok(())
}

fn read_rect(parcel: &BorrowedParcel<'_>) -> Option<Rect> {
    (proxy::read_int(parcel) != 0).then(|| Rect {
        left: proxy::read_int(parcel),
        top: proxy::read_int(parcel),
        right: proxy::read_int(parcel),
        bottom: proxy::read_int(parcel),
    })
}

fn rect_values(rect: Rect) -> [i32; 4] { [rect.left, rect.top, rect.right, rect.bottom] }

impl TaskSnapshot {
    /// AIDL writeTypedObject followed by the exact API 34 TaskSnapshot field order.
    pub fn write_nullable(value: Option<&Self>, parcel: &mut BorrowedParcel<'_>) -> Result<()> {
        parcel.write(&i32::from(value.is_some())).map_err(status)?;
        let Some(snapshot) = value else { return Ok(()); };
        parcel.write(&snapshot.id).map_err(status)?;
        if let Some(component) = &snapshot.top_activity {
            component.write_to_parcel(parcel)?;
        } else {
            proxy::write_string16(parcel, None).map_err(wire::status_to_callback_failure)?;
        }
        let buffer = snapshot.buffer.as_ref().filter(|buffer| !buffer.is_closed());
        parcel.write(&i32::from(buffer.is_some())).map_err(status)?;
        if let Some(buffer) = buffer {
            // This same immutable TaskSnapshot owns the HardwareBuffer. This transfer does
            // not close a buffer that can still be read from WMS's running cache.
            unsafe { buffer.write_to_borrowed_parcel(Some(parcel.reborrow()), 0)?; }
        }
        for value in [snapshot.color_space_id, snapshot.orientation, snapshot.rotation] {
            parcel.write(&value).map_err(status)?;
        }
        write_geometry(parcel, snapshot.task_size.as_ref().map(<[i32; 2]>::as_slice))?;
        let content = snapshot.content_insets.map(rect_values);
        let letterbox = snapshot.letterbox_insets.map(rect_values);
        write_geometry(parcel, content.as_ref().map(<[i32; 4]>::as_slice))?;
        write_geometry(parcel, letterbox.as_ref().map(<[i32; 4]>::as_slice))?;
        for value in [i32::from(snapshot.low_resolution), i32::from(snapshot.real_snapshot),
            snapshot.windowing_mode, snapshot.appearance, i32::from(snapshot.translucent),
            i32::from(snapshot.has_ime_surface)] {
            parcel.write(&value).map_err(status)?;
        }
        Ok(())
    }

    /// Read the original typed object, including a nullable or closed HardwareBuffer.
    /// Capture time is based on the receiving process's elapsed clock, as in CREATOR.
    pub fn read_nullable(parcel: &BorrowedParcel<'_>) -> Result<Option<Self>> {
        if proxy::read_int(parcel) == 0 { return Ok(None); }
        let id = proxy::read_long(parcel);
        let capture_time = native_system_clock_client::elapsed_realtime_nanos();
        let top_activity = match proxy::read_string16(parcel) {
            None => None,
            Some(package) => {
                let class = proxy::read_string16(parcel).ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let name = Utf16ComponentName::from_utf16(package, class);
                Some(ComponentReference::from_utf16_name(&name))
            }
        };
        let buffer = if proxy::read_int(parcel) != 0 {
            unsafe { HardwareBuffer::from_borrowed_parcel(Some(parcel))? }
        } else { None };
        let color_space = proxy::read_int(parcel);
        // The API 34 palette contains original Named ordinals through BT2020_PQ.
        let color_space_id = if (0..=17).contains(&color_space) { color_space } else { 0 };
        let orientation = proxy::read_int(parcel);
        let rotation = proxy::read_int(parcel);
        let task_size = (proxy::read_int(parcel) != 0)
            .then(|| [proxy::read_int(parcel), proxy::read_int(parcel)]);
        Ok(Some(Self { id, capture_time, top_activity, buffer, color_space_id, orientation, rotation,
            task_size, content_insets: read_rect(parcel), letterbox_insets: read_rect(parcel),
            low_resolution: proxy::read_int(parcel) != 0, real_snapshot: proxy::read_int(parcel) != 0,
            windowing_mode: proxy::read_int(parcel), appearance: proxy::read_int(parcel),
            translucent: proxy::read_int(parcel) != 0, has_ime_surface: proxy::read_int(parcel) != 0 }))
    }
}

impl ActivityTaskManager {
    /// Reads the original cached snapshot, with the optional capture requested by Launcher.
    pub fn get_task_snapshot(&self, id: i32, low_resolution: bool, take_if_needed: bool)
        -> std::result::Result<Option<TaskSnapshot>, BinderTransactionFailure> {
        self.transact_snapshot(TRANSACTION_GET_TASK_SNAPSHOT, |mut parcel| {
            wire::write_int(&mut parcel, id)?;
            wire::write_int(&mut parcel, i32::from(low_resolution))?;
            wire::write_int(&mut parcel, i32::from(take_if_needed))
        })
    }

    /// Requests a fresh capture of a visible task.
    pub fn take_task_snapshot(&self, id: i32, update_cache: bool)
        -> std::result::Result<Option<TaskSnapshot>, BinderTransactionFailure> {
        self.transact_snapshot(TRANSACTION_TAKE_TASK_SNAPSHOT, |mut parcel| {
            wire::write_int(&mut parcel, id)?;
            wire::write_int(&mut parcel, i32::from(update_cache))
        })
    }

    fn transact_snapshot(&self, code: TransactionCode,
        write: impl FnOnce(BorrowedParcel<'_>) -> Result<()>)
        -> std::result::Result<Option<TaskSnapshot>, BinderTransactionFailure> {
        let descriptor = "android.app.IActivityTaskManager".to_utf16_vec();
        let reply = wire::transact_with_descriptor(&self._binder, &descriptor, code, 0, true, write)?;
        let parcel = reply.parcel.as_ref().ok_or_else(|| BinderTransactionFailure {
            remote_exception: false,
            failure: CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
                "IActivityTaskManager task snapshot has no synchronous reply")),
        })?;
        let body = parcel.borrowed_ref();
        wire::read_exception(body)?;
        TaskSnapshot::read_nullable(body).map_err(|failure| BinderTransactionFailure {
            remote_exception: false, failure,
        })
    }
}
