// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TaskSnapshotProto and the task snapshot JPEGs in the user's CE directory.

use super::PersistInfoProvider;
#[cfg(native_services_image)]
use native_framework::native_core_oj::native_file_output_stream::FileOutputStream;
use native_framework::{
    native_activity_task_manager_framework::task_snapshot::TaskSnapshot,
    native_atomic_file::{fail_atomic_write, finish_atomic_write, is_io_error, start_atomic_write},
    native_bitmap::{Bitmap, DecodeOptions}, native_handler_runtime::CallbackFailure,
    native_intent::{component_reference::ComponentReference, Utf16ComponentName},
    native_log_output, native_rect::Rect, native_system_clock_client,
};
use native_utf16::EncodeUtf16 as _;
use native_window_manager_proto::windowmanager::TaskSnapshotProto;
use protobuf::Message;
use std::{fs, io::{self, Write}, path::{Path, PathBuf}, sync::Arc};

type Result<T> = std::result::Result<T, CallbackFailure>;
const CONFIG_RGB_565: i32 = 3;
const CONFIG_ARGB_8888: i32 = 5;
const CONFIG_HARDWARE: i32 = 7;

pub(in crate::window_manager) struct TaskSnapshotFiles {
    pub directory: PathBuf,
    pub metadata: PathBuf,
    pub high: PathBuf,
    pub low: PathBuf,
}

impl TaskSnapshotFiles {
    pub fn new(provider: &PersistInfoProvider, task: i32, user: i32) -> Result<Self> {
        let directory = native_framework::native_environment_root::data_platform_path()
            .map_err(CallbackFailure::new)?.join("system_ce").join(user.to_string()).join(provider.directory_name);
        Ok(Self { metadata: directory.join(format!("{task}.proto")),
            high: directory.join(format!("{task}.jpg")),
            low: directory.join(format!("{task}_reduced.jpg")), directory })
    }

    /// Original AppSnapshotLoader.loadTask, called after releasing the global lock.
    pub fn load(&self, provider: &PersistInfoProvider, low_resolution: bool)
        -> Result<Option<Arc<TaskSnapshot>>> {
        let bytes = match fs::read(&self.metadata) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                log(&self.metadata, &error);
                return Ok(None);
            }
        };
        let proto = match TaskSnapshotProto::parse_from_bytes(&bytes) {
            Ok(proto) => proto,
            Err(error) => {
                log(&self.metadata, &error);
                return Ok(None);
            }
        };
        let legacy = if proto.task_width == 0 {
            let low_ram = native_framework::native_activity_manager_framework::is_low_ram_device_static()?;
            Some(legacy_config(proto.legacy_scale, self.high.exists(), low_ram, low_resolution))
        } else { None };
        let force_low = legacy.is_some_and(|(_, force)| force);
        let file = if low_resolution || force_low { &self.low } else { &self.high };
        if !file.exists() { return Ok(None); }
        let mut options = DecodeOptions {
            in_preferred_config: Some(if provider.use_16_bit_format && !proto.is_translucent {
                CONFIG_RGB_565
            } else { CONFIG_ARGB_8888 }),
            ..DecodeOptions::default()
        };
        let file_name = file.to_string_lossy().to_utf16_vec();
        let Some(bitmap) = Bitmap::decode_file(&file_name, Some(&mut options))? else {
            log(file, "Failed to load bitmap");
            return Ok(None);
        };
        let hardware = bitmap.copy(Some(CONFIG_HARDWARE), false)?;
        bitmap.recycle();
        let Some(hardware) = hardware else {
            log(file, "Failed to create hardware bitmap");
            return Ok(None);
        };
        let width_height = match legacy {
            Some((scale, _)) => [(hardware.width() as f32 / scale) as i32,
                (hardware.height() as f32 / scale) as i32],
            None => [proto.task_width, proto.task_height],
        };
        let flattened = proto.top_activity_component.to_utf16_vec();
        let top_activity = Utf16ComponentName::unflatten_utf16(&flattened)
            .map(|name| ComponentReference::from_utf16_name(&name));
        Ok(Some(Arc::new(TaskSnapshot {
            id: proto.id,
            capture_time: native_system_clock_client::elapsed_realtime_nanos(),
            top_activity,
            buffer: Some(hardware.hardware_buffer()?),
            color_space_id: hardware.color_space()?.map_or(0, |space| space.id().max(0)),
            orientation: proto.orientation,
            rotation: proto.rotation,
            task_size: Some(width_height),
            content_insets: Some(Rect { left: proto.inset_left, top: proto.inset_top,
                right: proto.inset_right, bottom: proto.inset_bottom }),
            letterbox_insets: Some(Rect { left: proto.letterbox_inset_left, top: proto.letterbox_inset_top,
                right: proto.letterbox_inset_right, bottom: proto.letterbox_inset_bottom }),
            low_resolution,
            real_snapshot: proto.is_real_snapshot,
            windowing_mode: proto.windowing_mode,
            appearance: proto.appearance,
            translucent: proto.is_translucent,
            has_ime_surface: false,
        })))
    }

    pub fn store(&self, provider: &PersistInfoProvider, snapshot: &TaskSnapshot) -> Result<()> {
        if let Err(error) = fs::create_dir(&self.directory) {
            if error.kind() != io::ErrorKind::AlreadyExists { log(&self.directory, &error); }
        }
        let metadata = self.write_proto(snapshot)?;
        let pictures = self.write_jpegs(provider, snapshot)?;
        if !(metadata && pictures) {
            for file in [&self.metadata, &self.low, &self.high] {
                let _ = fs::remove_file(file);
            }
        }
        Ok(())
    }

    fn write_proto(&self, snapshot: &TaskSnapshot) -> Result<bool> {
        let mut proto = TaskSnapshotProto::new();
        let [width, height] = snapshot.task_size.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let content = snapshot.content_insets.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let letterbox = snapshot.letterbox_insets.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let component = snapshot.top_activity.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        proto.id = snapshot.id;
        proto.top_activity_component = String::from_utf16_lossy(&component.flatten_utf16()?);
        proto.orientation = snapshot.orientation;
        proto.rotation = snapshot.rotation;
        proto.task_width = width;
        proto.task_height = height;
        proto.inset_left = content.left;
        proto.inset_top = content.top;
        proto.inset_right = content.right;
        proto.inset_bottom = content.bottom;
        proto.letterbox_inset_left = letterbox.left;
        proto.letterbox_inset_top = letterbox.top;
        proto.letterbox_inset_right = letterbox.right;
        proto.letterbox_inset_bottom = letterbox.bottom;
        proto.is_real_snapshot = snapshot.real_snapshot;
        proto.is_translucent = snapshot.translucent;
        proto.windowing_mode = snapshot.windowing_mode;
        proto.appearance = snapshot.appearance;
        let bytes = proto.write_to_bytes().map_err(CallbackFailure::new)?;
        let mut stream = None;
        let written = (|| {
            let (file, _) = start_atomic_write(&self.metadata)?;
            let file = stream.insert(file);
            file.write_all(&bytes)?;
            finish_atomic_write(&self.metadata, file)
        })();
        match written {
            Ok(()) => Ok(true),
            Err(error) if is_io_error(&error) => {
                if let Some(file) = stream.as_ref() {
                    if let Err(error) = fail_atomic_write(&self.metadata, file) {
                        if !is_io_error(&error) { return Err(atomic_failure(error)); }
                    }
                }
                log(&self.metadata, &error);
                Ok(false)
            }
            Err(error) => Err(atomic_failure(error)),
        }
    }

    fn write_jpegs(&self, provider: &PersistInfoProvider, snapshot: &TaskSnapshot) -> Result<bool> {
        let Some(buffer) = &snapshot.buffer else { return Ok(false); };
        if buffer.is_closed() || buffer.width()? <= 1 || buffer.height()? <= 1 { return Ok(false); }
        let Some(hardware) = Bitmap::wrap_hardware_buffer(buffer, snapshot.color_space_id)?
            else { return Ok(false); };
        let software = if snapshot.real_snapshot && !snapshot.translucent {
            hardware.copy_task_snapshot_pixels()?
        } else {
            hardware.copy(Some(CONFIG_ARGB_8888), false)?
        };
        let Some(software) = software else { return Ok(false); };
        if !write_jpeg(&self.high, &software)? { return Ok(false); }
        if !provider.enable_low_res {
            software.recycle();
            return Ok(true);
        }
        let scale = provider.low_res_scale_factor;
        let low = software.scaled_with_filter((hardware.width() as f32 * scale) as i32,
            (hardware.height() as f32 * scale) as i32, true)?;
        // createScaledBitmap may return the input itself.
        if !Arc::ptr_eq(&software, &low) { software.recycle(); }
        let written = write_jpeg(&self.low, &low);
        low.recycle();
        written
    }
}

#[cfg(native_services_image)]
fn write_jpeg(path: &Path, pixels: &Bitmap) -> Result<bool> {
    let name = path.to_string_lossy().to_utf16_vec();
    let stream = match FileOutputStream::open(&name, false) {
        Ok(stream) => stream,
        Err(error) if error.is_io() => {
            log(path, &error);
            return Ok(false);
        }
        Err(error) => return Err(atomic_failure(error.into_io())),
    };
    let written = pixels.compress_to_file(0, 95, &stream);
    let closed = stream.close();
    match written {
        Ok(_) => {}
        Err(error) if native_throwable_sdk::has_catch_membership(
            &error, native_throwable_sdk::CatchMembership::IOException) => {
            log(path, &error);
            return Ok(false);
        }
        Err(error) => return Err(error),
    }
    match closed {
        Ok(()) => Ok(true),
        Err(error) if error.is_io() => {
            log(path, &error);
            Ok(false)
        }
        Err(error) => Err(atomic_failure(error.into_io())),
    }
}

#[cfg(not(native_services_image))]
fn write_jpeg(path: &Path, pixels: &Bitmap) -> Result<bool> {
    let mut file = match fs::File::create(path) {
        Ok(file) => file,
        Err(error) => { log(path, &error); return Ok(false); }
    };
    let stream = native_byte_array_output_stream_client::ByteArrayOutputStream::new()?;
    pixels.compress(Some(0), 95, Some(stream.as_reference()))?;
    let jpeg = stream.to_byte_array()?;
    match file.write_all(&jpeg) {
        Ok(()) => Ok(true),
        Err(error) => { log(path, &error); Ok(false) }
    }
}

fn legacy_config(scale: f32, high_exists: bool, low_ram: bool, low_resolution: bool) -> (f32, bool) {
    if scale.to_bits() == 0 {
        if low_ram && !high_exists { (0.6, true) }
        else if low_resolution { (0.5, false) }
        else { (1.0, false) }
    } else if low_ram { (scale, true) }
    else if low_resolution { (scale * 0.5, false) }
    else { (scale, false) }
}

fn atomic_failure(error: io::Error) -> CallbackFailure {
    match native_framework::native_atomic_file::into_uncaught(error) {
        Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
        Err(error) => CallbackFailure::new(error),
    }
}

fn log(path: &Path, message: impl std::fmt::Display) {
    native_log_output::warning(native_log_output::SYSTEM, "WindowManager",
        &format!("Task snapshot {}: {message}", path.display()));
}
