// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original iconloaderlib BitmapInfo carrier, folded into this Launcher APP.
//! Bitmap identity/pixels stay in Framework; copying BitmapInfo retains the same pixels.
use native_bitmap_client::Bitmap;
use native_handler_runtime::CallbackFailure;
use std::{sync::{Arc, Mutex, atomic::{AtomicI32, Ordering}}};

pub const FLAG_WORK: i32 = 1;
pub const FLAG_INSTANT: i32 = 1 << 1;
pub const FLAG_CLONE: i32 = 1 << 2;
pub const FLAG_THEMED: i32 = 1;
pub const FLAG_NO_BADGE: i32 = 1 << 1;

pub struct BitmapInfo {
    pub icon: Option<Bitmap>,
    pub color: i32,
    mono: Mutex<Option<Bitmap>>,
    white_shadow_layer: Mutex<Option<Bitmap>>,
    flags: AtomicI32,
    badge_info: Mutex<Option<Arc<Self>>>,
}

impl Clone for BitmapInfo {
    fn clone(&self) -> Self {
        // Original clone's constructor, followed by copyInternalsTo in field
        // order. Each mutable field is read independently, not another shared
        // BitmapInfo or a replacement of an alias already published to a user.
        let result = Self::value(self.icon.clone(), self.color);
        *result.mono.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = self.mono();
        *result.white_shadow_layer.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = self.white_shadow_layer();
        result.flags.store(self.flags(), Ordering::Relaxed);
        *result.badge_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = self.badge_info();
        result
    }
}
impl BitmapInfo {
    /// Original newIcon(Context,int), on the same real XML/UI Context rather
    /// than an Application Context substituted for its resources or Theme.
    pub fn new_icon(self: &Arc<Self>, context: &native_view_client::ConstructorContext,
        creation_flags: i32)
        -> Result<Arc<super::fast_bitmap_drawable::FastBitmapDrawable>, CallbackFailure> {
        let drawable = if self.is_low_res()? {
            super::place_holder_icon_drawable::new(self, context)?
        } else if creation_flags & FLAG_THEMED != 0 && self.mono().is_some() {
            return Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
                "ThemedIconDrawable selected BlendModeColorFilter producer is unpaired")));
        } else { super::fast_bitmap_drawable::FastBitmapDrawable::new(self)? };
        let theme = context.theme()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        drawable.set_disabled_alpha(crate::graphics::graphics_utils::float_attr(
            &theme, crate::r::DISABLEDICONALPHA, 1.)?);
        if creation_flags & FLAG_NO_BADGE == 0 {
            if let Some(badge) = self.badge_info() {
                let badge = badge.new_icon(context, creation_flags)?;
                drawable.set_badge(Some(badge.drawable()))?;
            } else {
                let resource = if self.flags() & FLAG_INSTANT != 0 {
                    Some(if drawable.is_themed() { crate::r::IC_INSTANT_APP_BADGE_THEMED }
                        else { crate::r::IC_INSTANT_APP_BADGE })
                } else if self.flags() & FLAG_WORK != 0 {
                    Some(if drawable.is_themed() { crate::r::IC_WORK_APP_BADGE_THEMED }
                        else { crate::r::IC_WORK_APP_BADGE })
                } else if self.flags() & FLAG_CLONE != 0 {
                    Some(if drawable.is_themed() { crate::r::IC_CLONE_APP_BADGE_THEMED }
                        else { crate::r::IC_CLONE_APP_BADGE })
                } else { None };
                if let Some(resource) = resource {
                    let badge = context.drawable(resource)?;
                    drawable.set_badge(badge.as_ref())?;
                }
            }
        }
        Ok(drawable)
    }
    pub fn new(icon: Option<Bitmap>, color: i32) -> Result<Self, CallbackFailure> {
        // A real first use of this original class initializes its same Bitmap
        // before running any constructor body. The static initializer below
        // uses its private value constructor to avoid recursive class entry.
        Self::low_res_info()?;
        Ok(Self::value(icon, color))
    }
    fn value(icon: Option<Bitmap>, color: i32) -> Self {
        Self { icon, color, mono: Mutex::new(None), white_shadow_layer: Mutex::new(None),
            flags: AtomicI32::new(0), badge_info: Mutex::new(None) }
    }
    pub fn from_bitmap(icon: Bitmap) -> Result<Self, CallbackFailure> { Self::new(Some(icon), 0) }
    pub fn low_res_info() -> Result<Arc<Self>, CallbackFailure> {
        crate::image::class_fields()?.bitmap_info_low_res()
    }
    pub(crate) fn initialize_low_res() -> Result<Arc<Self>, CallbackFailure> {
        let bitmap = Bitmap::create(1, 1, Some(native_bitmap_client::Config::Alpha8))?;
        Ok(Arc::new(Self::value(Some(bitmap), 0)))
    }
    pub fn with_badge_info(&self, badge: Option<Arc<Self>>) -> Arc<Self> {
        let result = self.clone();
        let retired = std::mem::replace(&mut *result.badge_info.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner), badge);
        drop(retired);
        Arc::new(result)
    }
    pub fn with_flags(self: &Arc<Self>, operation: &crate::util::flag_op::FlagOp) -> Arc<Self> {
        if operation.is_no_op() { return self.clone(); }
        let result = self.as_ref().clone();
        result.set_flags(operation.apply(result.flags()));
        Arc::new(result)
    }
    pub fn flags(&self) -> i32 { self.flags.load(Ordering::Relaxed) }
    pub fn set_flags(&self, flags: i32) { self.flags.store(flags, Ordering::Relaxed); }
    pub fn mono(&self) -> Option<Bitmap> {
        self.mono.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    pub fn white_shadow_layer(&self) -> Option<Bitmap> {
        self.white_shadow_layer.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    pub fn badge_info(&self) -> Option<Arc<Self>> {
        self.badge_info.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
    }
    pub fn set_mono_icon(&self, mono: Bitmap, factory: &super::base_icon_factory::BaseIconFactory)
        -> Result<(), CallbackFailure> {
        let retired = self.mono.lock().unwrap_or_else(std::sync::PoisonError::into_inner).replace(mono);
        drop(retired);
        // Original assignment of mMono survives getWhiteShadowLayer failure.
        let shadow = factory.white_shadow_layer()?;
        let retired = std::mem::replace(&mut *self.white_shadow_layer.lock().unwrap_or_else(
            std::sync::PoisonError::into_inner), shadow);
        drop(retired);
        Ok(())
    }
    pub fn is_low_res(&self) -> Result<bool, CallbackFailure> {
        let low_res = Self::low_res_info()?;
        Ok(match (&self.icon, &low_res.icon) {
            (Some(icon), Some(low_res)) => icon.as_reference().as_ptr() == low_res.as_reference().as_ptr(),
            _ => false,
        })
    }
    pub fn is_null_or_low_res(&self) -> Result<bool, CallbackFailure> {
        if self.icon.is_none() { Ok(true) } else { self.is_low_res() }
    }
    pub fn can_persist(&self) -> Result<bool, CallbackFailure> {
        self.is_null_or_low_res().map(|value| !value)
    }
}
