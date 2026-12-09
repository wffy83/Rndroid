// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Static wallpaper input and destination migration on the original service.
#[cfg(target_os = "android")]
use native_framework::native_core_oj;
use crate::wallpaper::{
    data::{self, WallpaperData, WallpaperRecord, LOCK, SYSTEM},
    service::{callback_warning, incoming_user, is_file_not_found, WallpaperManagerService},
};
use native_framework::{
    native_binder_failure_sdk::status_to_callback_failure,
    native_binder_process::{calling_pid, BinderCallingIdentity},
    native_bundle_object::BundleReference,
    native_file_utils,
    native_log_output as log,
    native_parcel_file_descriptor::{ParcelFileDescriptor, MODE_CREATE, MODE_READ_WRITE, MODE_TRUNCATE},
    native_selinux,
    native_wallpaper_manager::WallpaperWriteRequest,
};
use native_handler_runtime::CallbackFailure;
use native_throwable_sdk as throwable;
use native_utf16::EncodeUtf16 as _;
use std::{io, sync::{Arc, Mutex}};

const TAG: &str = "WallpaperManagerService";
const SET_WALLPAPER: &str = "android.permission.SET_WALLPAPER";
const SET_WALLPAPER_DIM_AMOUNT: &str = "android.permission.SET_WALLPAPER_DIM_AMOUNT";
const EXTRA_NEW_WALLPAPER_ID: &str = "android.service.wallpaper.extra.ID";
const IMPORTANCE_FOREGROUND: i32 = 100;

impl WallpaperManagerService {
    pub(super) fn check_wallpaper_permission(&self, permission: &str) -> Result<(), CallbackFailure> {
        if self.context.check_calling_or_self_permission(permission)
            .map_err(status_to_callback_failure)? != 0 {
            return Err(throwable::security_message(Some(&format!(
                "Access denied to process: {}, must have permission {}",
                calling_pid(), permission
            ).to_utf16_vec())));
        }
        Ok(())
    }

    pub(super) fn set_static_wallpaper(
        &self,
        request: WallpaperWriteRequest<'_>,
        extras: &BundleReference,
    ) -> Result<Option<Arc<ParcelFileDescriptor>>, CallbackFailure> {
        let user = incoming_user(request.user, false, "changing wallpaper")?;
        self.check_wallpaper_permission(SET_WALLPAPER)?;
        let mut which = request.which;
        if which & (SYSTEM | LOCK) == 0 {
            let message = "Must specify a valid wallpaper category to set";
            log::error_nullable(log::SYSTEM, Some(&TAG.to_utf16_vec()), Some(&message.to_utf16_vec()))?;
            return Err(throwable::illegal_argument_message(Some(&message.to_utf16_vec())));
        }
        if !self.is_wallpaper_supported(request.calling_package)?
            || !self.is_set_wallpaper_allowed(request.calling_package)? {
            return Ok(None);
        }
        let crop_hint = request.crop_hint.unwrap_or_default();
        if crop_hint.width() < 0 || crop_hint.height() < 0 || crop_hint.left < 0 || crop_hint.top < 0 {
            return Err(throwable::illegal_argument_message(Some(&format!(
                "Invalid crop rect supplied: {}", crop_hint.to_string_native()
            ).to_utf16_vec())));
        }
        if self.is_lockscreen_live_wallpaper_enabled() {
            return Err(CallbackFailure::new(io::Error::new(io::ErrorKind::Unsupported,
                "Static wallpaper with a separate live lockscreen engine is not paired")));
        }

        let _monitor = self.monitor.enter();
        let (original, system_is_both) = {
            let fields = self.fields.lock().unwrap();
            (fields.system.get(&user).cloned().flatten(),
                fields.lock.get(&user).cloned().flatten().is_none())
        };
        if let Some(original) = original {
            let image = self.image.get().and_then(Option::as_ref)
                .ok_or_else(throwable::null_pointer_failure)?;
            let system_is_static = original.lock().unwrap().component.as_ref() == Some(image);
            if which == SYSTEM && system_is_static && system_is_both {
                log::info_nullable(log::SYSTEM, Some(&TAG.to_utf16_vec()), Some(
                    &"Migrating current wallpaper to be lock-only before updating system wallpaper".to_utf16_vec()))?;
                if !self.migrate_static_system_to_lock(&original)? {
                    which |= LOCK;
                }
            }
        }
        let wallpaper = self.source()?.wallpaper_safe(user, which)?;
        let _identity = BinderCallingIdentity::clear();
        let Some(descriptor) = open_wallpaper_image(&wallpaper, request.name, extras)? else {
            return Ok(None);
        };
        let retired_callback = {
            let mut wallpaper = wallpaper.lock().unwrap();
            wallpaper.image_pending = true;
            wallpaper.system_was_both = system_is_both;
            wallpaper.which = which;
            std::mem::replace(&mut wallpaper.set_complete, request.completion.cloned())
        };
        drop(retired_callback);

        let activity_manager = self.activity_manager.get()
            .ok_or_else(throwable::null_pointer_failure)?;
        let package = request.calling_package.ok_or_else(throwable::null_pointer_failure)?;
        let from_foreground = activity_manager.get_package_importance(package)
            .map_err(status_to_callback_failure)? == IMPORTANCE_FOREGROUND;
        {
            let mut wallpaper = wallpaper.lock().unwrap();
            wallpaper.from_foreground = from_foreground;
            wallpaper.crop_hint = crop_hint;
            wallpaper.allow_backup = request.allow_backup;
        }
        let dim_amount = self.wallpaper_dim_amount_for_static_image()?;
        wallpaper.lock().unwrap().dim_amount = dim_amount;
        Ok(Some(descriptor))
    }

    fn wallpaper_dim_amount_for_static_image(&self) -> Result<f32, CallbackFailure> {
        self.check_wallpaper_permission(SET_WALLPAPER_DIM_AMOUNT)?;
        let data = {
            let fields = self.fields.lock().unwrap();
            fields.system.get(&fields.current_user).cloned().flatten()
                .or_else(|| fields.system.get(&0).cloned().flatten())
        };
        if let Some(data) = data {
            return Ok(data.lock().unwrap().dim_amount);
        }
        log::error_nullable(log::SYSTEM, Some(&TAG.to_utf16_vec()),
            Some(&"getWallpaperDimAmount: wallpaperData is null".to_utf16_vec()))?;
        Ok(0.0)
    }

    fn migrate_static_system_to_lock(&self, system: &WallpaperRecord) -> Result<bool, CallbackFailure> {
        let (user, id, crop_hint, allow_backup, colors, dim_amount, source, crop) = {
            let system = system.lock().unwrap();
            (system.user_id, system.id, system.crop_hint, system.allow_backup, system.colors.clone(),
                system.dim_amount, system.source.clone(), system.crop.clone())
        };
        let mut lock = WallpaperData::new(user, LOCK)?;
        lock.id = id;
        lock.crop_hint = crop_hint;
        lock.allow_backup = allow_backup;
        lock.colors = colors;
        lock.dim_amount = dim_amount;
        if source.rename_to(&lock.source).map_err(data::query_failure)?
            && crop.rename_to(&lock.crop).map_err(data::query_failure)? {
            let old = self.fields.lock().unwrap().lock.insert(lock.user_id, Some(Arc::new(Mutex::new(lock))));
            drop(old);
            return Ok(true);
        }
        log::warning_nullable(log::SYSTEM, Some(&TAG.to_utf16_vec()), Some(
            &"Couldn't migrate system wallpaper".to_utf16_vec()))?;
        let _ = lock.source.delete().map_err(data::query_failure)?;
        let _ = lock.crop.delete().map_err(data::query_failure)?;
        Ok(false)
    }
}

fn open_wallpaper_image(
    wallpaper: &WallpaperRecord,
    name: Option<&[u16]>,
    extras: &BundleReference,
) -> Result<Option<Arc<ParcelFileDescriptor>>, CallbackFailure> {
    let (user, source) = {
        let fields = wallpaper.lock().unwrap();
        (fields.user_id, fields.source.clone())
    };
    let directory = data::directory(user)?;
    if !directory.exists().map_err(data::query_failure)? {
        let _ = directory.mkdir().map_err(data::query_failure)?;
        let _ = native_file_utils::set_permissions(directory.as_utf16(), 0o771, -1, -1)
            .map_err(|error| match error.into_uncaught() {
                Ok(original) => unsafe { CallbackFailure::from_uncaught(original) },
                Err(error) => CallbackFailure::new(error),
            })?;
    }
    let file = unsafe { native_core_oj::native_file_sdk_owner::original_file(source.as_reference()) }?;
    let descriptor = match ParcelFileDescriptor::open(Some(&file), MODE_CREATE | MODE_READ_WRITE | MODE_TRUNCATE) {
        Ok(descriptor) => descriptor,
        Err(original) if is_file_not_found(&original) => {
            callback_warning("Error setting wallpaper", &original)?;
            return Ok(None);
        }
        Err(original) => return Err(original),
    };
    if !native_selinux::restorecon_file(Some(&source))? {
        let mut message = "restorecon failed for wallpaper file: ".to_utf16_vec();
        message.extend_from_slice(source.as_utf16());
        log::warning_nullable(log::SYSTEM, Some(&TAG.to_utf16_vec()), Some(&message))?;
        descriptor.close()?;
        return Ok(None);
    }
    let id = {
        let mut fields = wallpaper.lock().unwrap();
        fields.name = Some(name.unwrap_or_default().to_vec());
        fields.id = data::make_id();
        fields.id
    };
    extras.put_int(Some(EXTRA_NEW_WALLPAPER_ID), id)?;
    let retired_colors = wallpaper.lock().unwrap().colors.take();
    drop(retired_colors);
    log::verbose_nullable(log::SYSTEM, Some(&TAG.to_utf16_vec()), Some(&format!(
        "updateWallpaperBitmapLocked() : id={id} name={} file={}",
        String::from_utf16_lossy(name.unwrap_or_default()), String::from_utf16_lossy(source.name())
    ).to_utf16_vec()))?;
    Ok(Some(descriptor))
}
