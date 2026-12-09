// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original TaskThumbnailView with pooled lifetime and HardwareBuffer-backed drawing.
mod preview;
use super::{
    fullscreen_draw_params::FullscreenDrawParams,
    recents_activity::{self, RecentsActivity},
    task_view::cast_failure,
};
use native_graphics_paint_client::{Paint, PorterDuffMode, PorterDuffXfermode};
use native_handler_runtime::CallbackFailure;
use native_view_client::{ConstructorContext, View, ViewCallback, ViewCallbacks, ViewClass, ViewOverrides, ViewResult};
use std::{cell::{Cell, RefCell}, sync::Arc};

pub(super) static CLASS: ViewClass<TaskThumbnailView> = ViewClass::new();

pub struct TaskThumbnailClassFields {
    temp_params: Arc<
        crate::util::main_thread_initialized_object::MainThreadInitializedObject<
            FullscreenDrawParams,
        >,
    >,
}
impl TaskThumbnailClassFields {
    pub fn new() -> Self {
        Self {
            temp_params: Arc::new(
                crate::util::main_thread_initialized_object::MainThreadInitializedObject::new(
                    FullscreenDrawParams::from_application,
                ),
            ),
        }
    }
    fn params(
        &self,
        context: &native_application_client::InwardApplicationContext,
    ) -> Result<Arc<FullscreenDrawParams>, CallbackFailure> {
        self.temp_params.get(context)
    }
}

pub struct TaskThumbnailView {
    preview: RefCell<preview::Preview>,
    activity:RefCell<Option<Arc<dyn RecentsActivity>>>,
    paint:RefCell<Option<Paint>>,
    background_paint:RefCell<Option<Paint>>,
    splash_background_paint:RefCell<Option<Paint>>,
    splash_icon: RefCell<Option<(native_drawable_client::Drawable, f32)>>,
    clear_paint:RefCell<Option<Paint>>,
    dimming_paint_after_clearing:RefCell<Option<Paint>>,
    preview_position_helper:RefCell<Option<Arc<native_systemui_shared::preview_position_helper::PreviewPositionHelper>>>,
    fullscreen_params:RefCell<Option<Arc<FullscreenDrawParams>>>,
    dim_color:RefCell<u32>,
    preview_rect:RefCell<Option<native_rect_client::Rect>>,
    dim_alpha: Cell<f32>,
    splash_alpha: Cell<i32>,
    overlay_enabled: Cell<bool>,
    show_splash_for_split_selection: Cell<bool>,
    split_select_translation: Cell<[f32; 2]>,
}
impl TaskThumbnailView {
    const NAME_UTF16: [u16; Self::NAME.len()] =
        native_activity_client::image::ascii_class(Self::NAME);

    pub const NAME: &'static str = "com.android.quickstep.views.TaskThumbnailView";
    pub fn construct(
        context: &ConstructorContext,
        attrs: Option<&native_system_resources_client::XmlParserSdkView>,
        expected: Arc<dyn RecentsActivity>,
        
    ) -> Result<ViewResult, CallbackFailure> {
        let fields = Self {
            preview: RefCell::new(preview::Preview::default()),
            activity: RefCell::new(None),
            paint: RefCell::new(None),
            background_paint: RefCell::new(None),
            splash_background_paint: RefCell::new(None),
            splash_icon: RefCell::new(None),
            clear_paint: RefCell::new(None),
            dimming_paint_after_clearing: RefCell::new(None),
            preview_position_helper: RefCell::new(None),
            fullscreen_params: RefCell::new(None),
            dim_color: RefCell::new(0),
            preview_rect: RefCell::new(None),
            dim_alpha: Cell::new(0.0),
            splash_alpha: Cell::new(0),
            overlay_enabled: Cell::new(false),
            show_splash_for_split_selection: Cell::new(false),
            split_select_translation: Cell::new([0.0; 2]),
        };
        let declaration = CLASS.declare_movable::<ThumbnailCallbacks>(fields, Self::NAME);
        let result = View::new_subclass(context, attrs, &Self::NAME_UTF16, declaration)?;
        let thumbnail = CLASS.borrow(&result)?.ok_or_else(cast_failure)?;
        let this = thumbnail.fields();
        // Exact original instance-initializer order after the View constructor.
        *this.paint.borrow_mut() = Some(Paint::new(1)?);
        *this.background_paint.borrow_mut() = Some(Paint::new(1)?);
        *this.splash_background_paint.borrow_mut() = Some(Paint::new(1)?);
        *this.clear_paint.borrow_mut() = Some(Paint::new(0)?);
        *this.dimming_paint_after_clearing.borrow_mut() = Some(Paint::new(0)?);
        *this.preview_rect.borrow_mut() = Some(native_rect_client::Rect::new()?);
        *this.preview_position_helper.borrow_mut()=Some(Arc::new(
            native_systemui_shared::preview_position_helper::PreviewPositionHelper::new()?));
        this.paint.borrow_mut().as_mut()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_filter_bitmap(true);
        this.background_paint.borrow_mut().as_mut()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_color(0xffff_ffff);
        this.splash_background_paint.borrow_mut().as_mut()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_color(0xffff_ffff);
        let clear = PorterDuffXfermode::new(Some(PorterDuffMode::Clear))?;
        this.clear_paint.borrow_mut().as_mut()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_xfermode(Some(clear.as_xfermode()))?;
        let activity = recents_activity::from_context(context, &expected)?;
        let old = this.activity.replace(Some(activity.clone()));
        drop(old);
        // Only TEMP_PARAMS follows the original blocking MAIN initialized-object
        // path. All constructors and other body work remain on this caller.
        let params = crate::image::class_fields()?
            .task_thumbnail_fields
            .params(&activity.application_context())?;
        *this.fullscreen_params.borrow_mut() = Some(params);
        let color = foreground_scrim_dim_color(context)?;
        *this.dim_color.borrow_mut() = color;
        this.dimming_paint_after_clearing.borrow_mut().as_mut()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .set_color(color);
        drop(thumbnail);
        Ok(result)
    }
    pub fn with_result<R>(
        view: &ViewResult,
        body: impl FnOnce(&Self) -> Result<R, CallbackFailure>,
    ) -> Result<R, CallbackFailure> {
        let thumbnail = CLASS.borrow(view)?.ok_or_else(cast_failure)?;
        body(thumbnail.fields())
    }
    /// Updates the original fallback background from the bound task's
    /// TaskDescription. A snapshot continues to use its own rendering path.
    pub fn bind_background(&self, view: &View, color: Option<i32>)
        -> Result<(), CallbackFailure> {
        let color = color.map_or(0xff00_0000, |value| value as u32 | 0xff00_0000);
        for field in [&self.paint, &self.background_paint, &self.splash_background_paint] {
            field.borrow_mut().as_mut().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                .set_color(color);
        }
        view.invalidate()
    }

    pub(super) fn set_fullscreen_params(&self, view: &View, params: Arc<FullscreenDrawParams>)
        -> Result<(), CallbackFailure> {
        let previous = self.fullscreen_params.replace(Some(params));
        drop(previous);
        view.invalidate()
    }

    pub(super) unsafe fn set_splash_alpha(&self, view: &View, value: f32)
        -> Result<(), CallbackFailure> {
        let alpha = (255.0 * value.clamp(0.0, 1.0)) as i32;
        self.splash_alpha.set(alpha);
        self.splash_background_paint.borrow_mut().as_mut()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_alpha(alpha)?;
        let splash_icon = self.splash_icon.borrow().clone();
        if let Some((icon, _)) = splash_icon {
            unsafe { icon.set_alpha(alpha) }?;
        }
        view.invalidate()
    }

    pub(super) unsafe fn refresh_splash_icon(&self, view: &View,
        icon: Option<&native_drawable_client::Drawable>, inverse_task_scale: f32)
        -> Result<(), CallbackFailure> {
        let replacement = if let Some(icon) = icon {
            if let Some(state) = icon.constant_state()? {
                let drawable = state.new_drawable(None)?.mutate()?;
                let width = drawable.intrinsic_width()?.max(0);
                let height = drawable.intrinsic_height()?.max(0);
                drawable.set_bounds([0, 0, width, height])?;
                unsafe { drawable.set_alpha(self.splash_alpha.get()) }?;
                Some((drawable, inverse_task_scale))
            } else { None }
        } else { None };
        let retired = self.splash_icon.replace(replacement);
        drop(retired);
        view.invalidate()
    }

    pub(super) fn set_split_select_translation(&self, translation: [f32; 2]) {
        self.split_select_translation.set(translation);
    }

    pub(super) fn set_overlay_enabled(&self, enabled: bool) {
        self.overlay_enabled.set(enabled);
    }

    pub fn fullscreen_params(&self) -> Result<Arc<FullscreenDrawParams>, CallbackFailure> {
        self.fullscreen_params.borrow()
            .clone()
            .ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    unsafe fn draw(
        &self,
        view: &View,
        canvas: &native_canvas_sdk::Canvas,
    ) -> Result<(), CallbackFailure> {
        canvas.save()?;
        let size = view.measured_size()?;
        let radius = self.fullscreen_params()?.current_drawn_corner_radius();
        let result = (|| {
            let [width, height] = size.map(|dimension| dimension as f32);
            {
                let paint = self.background_paint.borrow();
                let paint = paint.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                canvas.draw_round_rect(Some([0.0, 1.0, width, height - 1.0]), radius, radius, Some(paint))?;
            }
            let has_snapshot = {
                let preview = self.preview.borrow();
                !preview.locked && preview.shader.is_some()
            };
            if has_snapshot {
                {
                    let paint = self.paint.borrow();
                    let paint = paint.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    canvas.draw_round_rect(Some([0.0, 0.0, width, height]), radius, radius, Some(paint))?;
                }
                let orientation_differs = self.preview_position_helper.borrow().as_ref()
                    .is_some_and(|helper| helper.is_orientation_changed());
                if self.splash_alpha.get() != 0
                    && (orientation_differs || self.show_splash_for_split_selection.get()) {
                    let splash = self.splash_background_paint.borrow();
                    canvas.draw_round_rect(Some([0.0, 0.0, width + 1.0, height + 1.0]),
                        radius, radius, splash.as_ref())?;
                    drop(splash);
                    let splash_icon = self.splash_icon.borrow().clone();
                    if let Some((icon, scale)) = splash_icon {
                        let x = icon.intrinsic_width()? as f32;
                        let y = icon.intrinsic_height()? as f32;
                        let scale_x = if view.scale_x()? != 0.0 { scale / view.scale_x()? } else { 0.0 };
                        let scale_y = if view.scale_y()? != 0.0 { scale / view.scale_y()? } else { 0.0 };
                        canvas.translate(width / 2.0, height / 2.0)?;
                        canvas.scale(scale_x, scale_y)?;
                        canvas.translate(-x / 2.0, -y / 2.0)?;
                        icon.draw(canvas)?;
                    }
                }
            }
            Ok(())
        })();
        canvas.restore()?;
        result
    }
}
pub fn foreground_scrim_dim_color(
    context: &ConstructorContext,
) -> Result<u32, CallbackFailure> {
    let base = crate::util::themes::attr_color(context, crate::r::ATTR_OVERVIEWSCRIMCOLOR)?;
    // AndroidX ColorUtils.blendARGB(BLACK,base,0.25f), including int truncation.
    let alpha = (255.0 * 0.75 + ((base >> 24) & 255) as f32 * 0.25) as u32;
    let red = (((base >> 16) & 255) as f32 * 0.25) as u32;
    let green = (((base >> 8) & 255) as f32 * 0.25) as u32;
    let blue = ((base & 255) as f32 * 0.25) as u32;
    Ok((alpha << 24) | (red << 16) | (green << 8) | blue)
}
struct ThumbnailCallbacks;
impl ViewOverrides<TaskThumbnailView> for ThumbnailCallbacks {
    const CALLBACKS: ViewCallbacks<TaskThumbnailView> = ViewCallbacks {
        on_draw: Some(on_draw),
        on_layout: Some(on_layout),
        on_size_changed: Some(on_size_changed),
        ..ViewCallbacks::INHERITED
    };
}

fn on_draw(
    receiver: ViewCallback<'_, TaskThumbnailView>, canvas: &native_canvas_sdk::Canvas,
) -> Result<(), CallbackFailure> {
    unsafe { receiver.fields().draw(receiver.view(), canvas) }
}

fn on_layout(
    _receiver: ViewCallback<'_, TaskThumbnailView>,
    _changed: bool,
    _left: i32,
    _top: i32,
    _right: i32,
    _bottom: i32,
) -> Result<(), CallbackFailure> {
    // The splash drawable is centered from current measured bounds in draw.
    Ok(())
}

fn on_size_changed(
    receiver: ViewCallback<'_, TaskThumbnailView>,
    _width: i32,
    _height: i32,
    _old_width: i32,
    _old_height: i32,
) -> Result<(), CallbackFailure> {
    unsafe { receiver.fields().update_thumbnail_matrix(receiver.view()) }
}
