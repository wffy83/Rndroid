// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original ShapeDrawable ShapeState and RoundRectShape used by DesktopTaskView.
//! Geometry remains the same HWUI SkPath; no APP renderer or shape cache exists.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use crate::native_graphics_paint::Paint;

#[derive(Debug)]
pub(crate) struct RoundRectShape {
    outer: Option<Vec<f32>>,
    inset: Option<[f32; 4]>,
    inner: Option<Vec<f32>>,
    width: f32,
    height: f32,
    rect: [f32; 4],
    inner_rect: Option<[f32; 4]>,
    path: Arc<Mutex<crate::native_graphics_path::Path>>,
}
impl RoundRectShape {
    pub(crate) fn new(
        outer: Option<Vec<f32>>,
        inset: Option<[f32; 4]>,
        inner: Option<Vec<f32>>,
    ) -> Result<Self, native_handler_runtime::CallbackFailure> {
        if outer.as_ref().map_or(false, |radii| radii.len() < 8) {
            return Err(native_throwable_sdk::array_index_out_of_bounds_message(
                Some(
                    &"outer radii must have >= 8 values"
                        .to_utf16_vec(),
                ),
            ));
        }
        if inner.as_ref().map_or(false, |radii| radii.len() < 8) {
            return Err(native_throwable_sdk::array_index_out_of_bounds_message(
                Some(
                    &"inner radii must have >= 8 values"
                        .to_utf16_vec(),
                ),
            ));
        }
        let path = crate::native_graphics_path::Path::new().map_err(|message| {
            native_handler_runtime::CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Other,
                message,
            ))
        })?;
        Ok(Self {
            outer,
            inset,
            inner,
            width: 0.0,
            height: 0.0,
            rect: [0.0; 4],
            inner_rect: inset.map(|_| [0.0; 4]),
            path: Arc::new(Mutex::new(path)),
        })
    }
    pub(crate) fn resize(&mut self, mut width: f32, mut height: f32) {
        if width < 0.0 {
            width = 0.0;
        }
        if height < 0.0 {
            height = 0.0;
        }
        if self.width == width && self.height == height {
            return;
        }
        self.width = width;
        self.height = height;
        self.rect = [0.0, 0.0, width, height];
        let mut path = self.path.lock().unwrap();
        path.reset();
        add(
            &mut path,
            self.rect,
            self.outer.as_deref(),
            crate::native_graphics_path::Direction::Clockwise,
        );
        if let Some(inset) = self.inset {
            let inner = [
                self.rect[0] + inset[0],
                self.rect[1] + inset[1],
                self.rect[2] - inset[2],
                self.rect[3] - inset[3],
            ];
            self.inner_rect = Some(inner);
            if inner[2] - inner[0] < width && inner[3] - inner[1] < height {
                add(
                    &mut path,
                    inner,
                    self.inner.as_deref(),
                    crate::native_graphics_path::Direction::CounterClockwise,
                );
            }
        }
    }
    pub(crate) fn path(&self) -> Arc<Mutex<crate::native_graphics_path::Path>> {
        self.path.clone()
    }
    #[cfg(any(feature = "owner_abi", native_framework_libcore))]
    pub(crate) fn get_outline(&self, outline: &crate::native_graphics_outline::Outline)
        -> Result<(), DrawableError> {
        // An inset creates the original inner Rect even before resize. A hole
        // leaves the caller's Outline unchanged; it is not an empty setter.
        if self.inner_rect.is_some() { return Ok(()); }
        let radius = self.outer.as_ref().map_or(0.0, |radii| radii[0]);
        if self.outer.as_ref().map_or(false, |radii| radii[1..8].iter().any(|&value| value != radius)) {
            return outline.set_path(&self.path.lock().unwrap()).map_err(DrawableError::Invalid);
        }
        outline.set_round_rect(crate::native_rect::Rect {
            left: self.rect[0].ceil() as i32, top: self.rect[1].ceil() as i32,
            right: self.rect[2].floor() as i32, bottom: self.rect[3].floor() as i32,
        }, radius);
        Ok(())
    }
}
fn add(
    path: &mut crate::native_graphics_path::Path,
    bounds: [f32; 4],
    radii: Option<&[f32]>,
    direction: crate::native_graphics_path::Direction,
) {
    if let Some(radii) = radii {
        let mut selected = [0.0; 8];
        selected.copy_from_slice(&radii[..8]);
        path.add_round_rect_radii(bounds, &selected, direction);
    } else {
        path.add_rect(bounds, direction);
    }
}

#[derive(Debug)]
pub(crate) struct State {
    pub shape: Option<Arc<Mutex<RoundRectShape>>>,
    pub paint: Arc<Mutex<Paint>>,
    pub alpha: i32,
    pub intrinsic_width: i32,
    pub intrinsic_height: i32,
    pub tint: Option<ColorStateList>,
    pub blend_mode: Option<i32>,
}
impl State {
    fn new(shape: Option<Arc<Mutex<RoundRectShape>>>) -> Result<Self, DrawableError> {
        Ok(Self {
            shape,
            paint: Arc::new(Mutex::new(Paint::new(1).map_err(DrawableError::Original)?)),
            alpha: 255,
            intrinsic_width: 0,
            intrinsic_height: 0,
            tint: None,
            blend_mode: Some(5),
        })
    }
    pub(crate) fn resize(&self, bounds: Rect) {
        if let Some(shape) = self.shape.as_ref() {
            shape.lock().unwrap().resize(
                bounds.right.wrapping_sub(bounds.left) as f32,
                bounds.bottom.wrapping_sub(bounds.top) as f32,
            );
        }
    }
}
impl DrawableInstance {
    pub(crate) fn new_shape_without_resources(
        shape: Option<Arc<Mutex<RoundRectShape>>>,
    ) -> Result<Self, DrawableError> {
        let state = State::new(shape)?;
        let constant = Arc::new(super::super::inflate::simple_constant(
            DrawableKind::NativeShape(Arc::new(Mutex::new(state))),
            0,
            0,
        ));
        Self::construct_with_optional_authority(constant, None, 0, None)
    }
    pub(crate) unsafe fn begin_shape_recording(&mut self) -> Result<Recording, DrawableError> {
        let DrawableKind::NativeShape(shared)=&self.constant.kind else{unreachable!()};
        let (paint, shape, alpha) = {
            let state = shared.lock().unwrap();
            (state.paint.clone(), state.shape.clone(), state.alpha)
        };
        let mut paint_field = paint.lock().unwrap();
        let previous_alpha = paint_field.alpha();
        let effective = ((previous_alpha as u32)
            .wrapping_mul((alpha as u32).wrapping_add((alpha as u32) >> 7))
            >> 8) as i32;
        paint_field
            .set_alpha(effective)
            .map_err(DrawableError::Original)?;
        let handle = paint_field.as_native_handle();
        let enabled = paint_field.alpha() != 0
            || crate::native_graphics_paint::xfermode(handle).is_some()
            || crate::native_graphics_paint::has_shadow_layer(handle);
        let previous_filter = paint_field.color_filter();
        let temporary_filter = enabled && self._blend_filter.is_some() && previous_filter.is_none();
        if temporary_filter {
            paint_field.set_color_filter(
                self._blend_filter
                    .clone()
                    .map(crate::native_graphics_color_filter::ColorFilter::Blend),
            );
        }
        let paint = paint_field.clone();
        drop(paint_field);
        let path = shape.map(|shape| shape.lock().unwrap().path());
        Ok(Recording {
            paint,
            previous_alpha,
            temporary_filter,
            path,
            bounds: self.bounds,
            enabled,
        })
    }
}

pub(crate) struct Recording {
    paint: Paint,
    previous_alpha: i32,
    temporary_filter: bool,
    path: Option<Arc<Mutex<crate::native_graphics_path::Path>>>,
    bounds: Rect,
    enabled: bool,
}
impl Recording {
    pub(crate) unsafe fn draw(
        mut self,
        canvas: &crate::native_render_node::canvas::DrawingCanvas<'_>,
    ) -> Result<(), native_handler_runtime::CallbackFailure> {
        if self.enabled {
            let paint = self.paint.as_borrowed_native_handle();
            if let Some(path) = self.path.as_ref() {
                let save = canvas.save();
                canvas.translate(self.bounds.left as f32, self.bounds.top as f32);
                {
                    let mut path = path.lock().unwrap();
                    canvas.draw_path_with_native_path(path.as_native_handle(), paint)?;
                }
                canvas.restore_to_count(save)?;
            } else {
                canvas.draw_rect_with_owner_paint(
                    self.bounds.left as f32,
                    self.bounds.top as f32,
                    self.bounds.right as f32,
                    self.bounds.bottom as f32,
                    paint,
                )?;
            }
            if self.temporary_filter {
                self.paint.set_color_filter(None);
            }
        }
        // Original normal-only restoration. Failed Canvas calls preserve prefix.
        self.paint.set_alpha(self.previous_alpha)
    }
}
