// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/PointerIcon.java
// Copyright (C) 2011 The Android Open Source Project

//! Process-shared system PointerIcon lookup and its original drawable resources.
use crate::{
    native_bitmap::Bitmap,
    native_context_impl::NativeApplicationContext,
    native_display_manager_client::DisplayListener,
    native_graphics_drawable::{self as drawable, DrawableInstanceHandle},
};
use native_handler_runtime::CallbackFailure;
use native_system_resources_client::{styleables as r, ClassifiedXmlResourceError};
use std::{
    collections::BTreeMap, ffi::c_void,
    sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError},
};

type Result<T> = std::result::Result<T, CallbackFailure>;
const TYPE_NULL: i32 = 0;
const TYPE_ARROW: i32 = 1000;

#[derive(Clone)]
enum SystemIcon {
    Deferred(u32),
    Loaded(Arc<LoadedPointerIcon>),
}

#[derive(Default)]
struct ClassState {
    use_large_icons: bool,
    listener: Option<Arc<dyn DisplayListener>>,
    system_icons_by_display: BTreeMap<i32, BTreeMap<i32, SystemIcon>>,
}

static CLASS: LazyLock<Mutex<ClassState>> = LazyLock::new(|| Mutex::new(ClassState::default()));

fn state() -> MutexGuard<'static, ClassState> {
    CLASS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// PointerIcon.setUseLargeIcons invalidates the original process-wide icon cache.
pub fn set_use_large_pointer_icons(use_large_icons: bool) {
    let old = {
        let mut class = state();
        class.use_large_icons = use_large_icons;
        std::mem::take(&mut class.system_icons_by_display)
    };
    drop(old);
}

/// Original pointer bitmap, hotspot and optional animation, consumed by NativeInputManager.
pub struct LoadedPointerIcon {
    /// Android style selected by the original theme lookup.
    pub style: i32,
    /// Hotspot in density-adjusted pixels.
    pub hotspot: [f32; 2],
    /// Uniform animation frame duration in milliseconds.
    pub frame_duration: u32,
    bitmaps: Vec<Arc<Bitmap>>,
}

impl LoadedPointerIcon {
    /// Lends each original HWUI bitmap to the synchronous SpriteIcon constructor.
    ///
    /// # Safety
    /// The consumer may take an HWUI reference. It must neither reinterpret
    /// this pointer as a different object nor re-enter the bitmap.
    pub unsafe fn with_native_bitmaps(&self, mut consume: impl FnMut(usize, *mut c_void)) -> Result<()> {
        extern "C" {
            fn native_bitmap_peer_borrow_for_pointer_icon(peer: *mut c_void) -> *mut c_void;
        }
        for (index, bitmap) in self.bitmaps.iter().enumerate() {
            unsafe {
                bitmap.with_live_peer("PointerIcon bitmap is recycled", |peer| {
                    consume(index, native_bitmap_peer_borrow_for_pointer_icon(peer));
                })?
            };
        }
        Ok(())
    }
}

/// Loads the actual framework or theme PointerIcon using the supplied display context.
pub fn load_pointer_icon(context: &NativeApplicationContext, display_id: i32, style: i32)
    -> Result<Option<Arc<LoadedPointerIcon>>> {
    if style == TYPE_NULL {
        return Ok(None);
    }
    register_display_listener(context)?;
    let (cached, large) = {
        let mut class = state();
        let icon = class.system_icons_by_display.entry(display_id).or_default().get(&style).cloned();
        (icon, class.use_large_icons)
    };
    let icon = match cached {
        Some(icon) => icon,
        None => {
            let theme = context.get_theme_classified()?;
            let def_style = if large { r::LARGE_POINTER_STYLE } else { r::POINTER_STYLE };
            let mut attrs = theme.obtain_styled_attributes_null_classified(&r::POINTER, 0, def_style)?;
            let resource = attrs.get_resource_id_classified(style_index(style), -1)?;
            attrs.recycle_classified()?;
            if resource == -1 {
                crate::native_log_output::warning(crate::native_log_output::MAIN, "PointerIcon",
                    &format!("Missing theme resources for pointer icon type {style}"));
                return if style == TYPE_ARROW { Ok(None) } else { load_pointer_icon(context, display_id, TYPE_ARROW) };
            }
            let resource = resource as u32;
            let icon = if resource & 0xff00_0000 == 0x0100_0000 {
                SystemIcon::Deferred(resource)
            } else {
                SystemIcon::Loaded(load_resource(context, style, resource)?)
            };
            let mut class = state();
            if class.use_large_icons == large {
                class.system_icons_by_display.entry(display_id).or_default().insert(style, icon.clone());
            }
            icon
        }
    };
    match icon {
        SystemIcon::Deferred(resource) => load_resource(context, style, resource).map(Some),
        SystemIcon::Loaded(icon) => Ok(Some(icon)),
    }
}

fn register_display_listener(context: &NativeApplicationContext) -> Result<()> {
    let listener: Arc<dyn DisplayListener> = {
        let mut class = state();
        if class.listener.is_some() {
            return Ok(());
        }
        let listener = Arc::new(PointerDisplayListener);
        class.listener = Some(listener.clone());
        listener
    };
    let manager = context.display_manager().map_err(CallbackFailure::new)?;
    manager.register_display_listener_with_optional_handler(listener, None).map_err(CallbackFailure::new)
}

struct PointerDisplayListener;
impl DisplayListener for PointerDisplayListener {
    fn on_display_added(&self, _id: i32) -> Result<()> { Ok(()) }
    fn on_display_changed(&self, id: i32) -> Result<()> {
        let old = state().system_icons_by_display.remove(&id);
        drop(old);
        Ok(())
    }
    fn on_display_removed(&self, id: i32) -> Result<()> { self.on_display_changed(id) }
}

fn style_index(style: i32) -> usize {
    match style {
        1001 => r::POINTER_POINTERICONCONTEXTMENU,
        1002 => r::POINTER_POINTERICONHAND,
        1003 => r::POINTER_POINTERICONHELP,
        1004 => r::POINTER_POINTERICONWAIT,
        1006 => r::POINTER_POINTERICONCELL,
        1007 => r::POINTER_POINTERICONCROSSHAIR,
        1008 => r::POINTER_POINTERICONTEXT,
        1009 => r::POINTER_POINTERICONVERTICALTEXT,
        1010 => r::POINTER_POINTERICONALIAS,
        1011 => r::POINTER_POINTERICONCOPY,
        1012 => r::POINTER_POINTERICONNODROP,
        1013 => r::POINTER_POINTERICONALLSCROLL,
        1014 => r::POINTER_POINTERICONHORIZONTALDOUBLEARROW,
        1015 => r::POINTER_POINTERICONVERTICALDOUBLEARROW,
        1016 => r::POINTER_POINTERICONTOPRIGHTDIAGONALDOUBLEARROW,
        1017 => r::POINTER_POINTERICONTOPLEFTDIAGONALDOUBLEARROW,
        1018 => r::POINTER_POINTERICONZOOMIN,
        1019 => r::POINTER_POINTERICONZOOMOUT,
        1020 => r::POINTER_POINTERICONGRAB,
        1021 => r::POINTER_POINTERICONGRABBING,
        1022 => r::POINTER_POINTERICONHANDWRITING,
        2000 => r::POINTER_POINTERICONSPOTHOVER,
        2001 => r::POINTER_POINTERICONSPOTTOUCH,
        2002 => r::POINTER_POINTERICONSPOTANCHOR,
        _ => r::POINTER_POINTERICONARROW,
    }
}

fn load_resource(context: &NativeApplicationContext, style: i32, resource: u32) -> Result<Arc<LoadedPointerIcon>> {
    let resources = context.context_resources().map_err(CallbackFailure::new)?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let mut parser = resources.xml(resource).map_err(|error| error.into_callback_failure())?;
    let attributes = (|| -> Result<_> {
        loop {
            let event = parser.next_event_typed().map_err(|error| match error {
                ClassifiedXmlResourceError::Parser(error) | ClassifiedXmlResourceError::Resource(error) =>
                    error.into_callback_failure(),
            })?;
            match event.event_type {
                2 if event.name.as_deref() == Some("pointer-icon") => break,
                2 | 1 => return Err(illegal("Expected pointer-icon start tag")),
                _ => {}
            }
        }
        let mut attrs = resources.obtain_attributes(&mut parser, &r::POINTERICON)?;
        let bitmap = attrs.get_resource_id_classified(r::POINTERICON_BITMAP, 0)? as u32;
        let metrics = crate::native_system_resources::display_metrics_for_resources(&resources)
            .map_err(|error| error.into_callback_failure())?;
        let dimension = |index| match attrs.get_type_classified(index)? {
            0 => Ok(0.0),
            5 => Ok(crate::native_typed_value_owner::complex_to_dimension(
                attrs.peek_value_data(index)?.ok_or_else(native_throwable_sdk::null_pointer_failure)? as u32,
                &metrics,
            )),
            _ => Err(illegal("PointerIcon hotspot must be a dimension.")),
        };
        let x = dimension(r::POINTERICON_HOTSPOTX)?;
        let y = dimension(r::POINTERICON_HOTSPOTY)?;
        attrs.recycle_classified()?;
        Ok((bitmap, [x, y]))
    })();
    parser.close();
    let (resource, hotspot) = attributes?;
    if resource == 0 {
        return Err(illegal("<pointer-icon> is missing bitmap attribute."));
    }
    let drawable = context.context_drawable(resource)?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let frames = drawable::borrow_owned_instance(&drawable).animation_drawable_frames()
        .map_err(CallbackFailure::new)?;
    let (bitmaps, frame_duration) = match frames {
        Some(frames) => {
            let ((first, duration), frames) = frames.split_first()
                .ok_or_else(|| native_throwable_sdk::index_out_of_bounds_message(None))?;
            let (bitmap, size) = as_bitmap(first)?;
            let mut bitmaps = Vec::with_capacity(1 + frames.len());
            bitmaps.push(bitmap);
            for (frame, _) in frames {
                let (bitmap, dimensions) = as_bitmap(frame)?;
                if dimensions != size {
                    return Err(illegal("Frames of a pointer icon must have the same dimensions."));
                }
                bitmaps.push(bitmap);
            }
            (bitmaps, *duration)
        }
        None => (vec![as_bitmap(&drawable)?.0], 0),
    };
    let first = &bitmaps[0];
    if hotspot[0] < 0.0 || hotspot[0] >= first.get_width()? as f32 {
        return Err(illegal("x hotspot lies outside of the bitmap area"));
    }
    if hotspot[1] < 0.0 || hotspot[1] >= first.get_height()? as f32 {
        return Err(illegal("y hotspot lies outside of the bitmap area"));
    }
    Ok(Arc::new(LoadedPointerIcon { style, hotspot, frame_duration, bitmaps }))
}

fn as_bitmap(drawable: &DrawableInstanceHandle) -> Result<(Arc<Bitmap>, [i32; 2])> {
    let drawable = drawable::borrow_owned_instance(drawable);
    if !drawable.is_bitmap_drawable()? {
        return Err(illegal("<pointer-icon> bitmap attribute must refer to a bitmap drawable."));
    }
    let bitmap = drawable.bitmap_drawable_bitmap().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
    let size = [drawable.intrinsic_width()?, drawable.intrinsic_height()?];
    let bitmap = if size == [bitmap.get_width()?, bitmap.get_height()?] {
        bitmap
    } else {
        bitmap.scaled_with_filter(size[0], size[1], true)?
    };
    Ok((bitmap, size))
}

fn illegal(message: &str) -> CallbackFailure {
    native_throwable_sdk::illegal_argument_message(Some(&message.encode_utf16().collect::<Vec<_>>()))
}
