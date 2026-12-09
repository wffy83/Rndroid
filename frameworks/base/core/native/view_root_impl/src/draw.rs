// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original performDraw/draw on this Root and the same AttachInfo renderer.
//! Traversal/layout and software/pan producers remain separate explicit gaps;
//! a missing positive branch never becomes an empty successful frame.
#[cfg(native_framework_libcore)]
use crate::{native_process_uid, native_trace_client};
#[cfg(native_framework_libcore)]
use crate::native_count_down_latch::CountDownLatch;
#[cfg(not(native_framework_libcore))]
use native_count_down_latch_client::CountDownLatch;

#[cfg(native_framework_libcore)]
use crate::log_println as native_log_println;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_handler_runtime::CallbackFailure;

const TRACE_VIEW: u64 = 1 << 3;
struct FirstDraw {
    lock: native_monitor_client::Monitor,
    complete: AtomicBool,
    handlers: Mutex<Vec<crate::native_handler_runtime_owner::LooperLocalLease<Reference>>>,
}
// Original class-shared sFirstDrawComplete/sFirstDrawHandlers. There is no
// admitted addFirstDrawHandler producer in the actual Home component chain.
static FIRST_DRAW: once_cell::sync::Lazy<FirstDraw> = once_cell::sync::Lazy::new(|| FirstDraw {
    lock: native_monitor_client::Monitor::new(), complete: AtomicBool::new(false),
    handlers: Mutex::new(Vec::new()),
});
fn units(value: &str) -> Vec<u16> { value.to_utf16_vec() }
fn unpaired(value: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported, value))
}

impl ViewRootImpl {
    pub(super) unsafe fn perform_draw(&self, owned: &RootOwned) -> Result<bool, CallbackFailure> {
        self.window_diag("performDraw.enter", format_args!(""), None);
        let result = (|| {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).last_perform_draw_skipped_reason = None;
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        if attach.fields.lock().unwrap_or_else(|e| e.into_inner()).display_state == 1
            && !self.fields.lock().unwrap_or_else(|e| e.into_inner()).report_next_draw {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).last_perform_draw_skipped_reason = Some(units("screen_off"));
            return Ok(false);
        } else if self.fields.lock().unwrap_or_else(|e| e.into_inner()).view.is_none() {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).last_perform_draw_skipped_reason = Some(units("no_root_view"));
            return Ok(false);
        }
        let full_redraw = {
            let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            let full = fields.full_redraw_needed || fields.active_surface_sync_group.is_some();
            fields.full_redraw_needed = false;
            fields.is_drawing = true;
            full
        };
        native_trace_client::trace_begin(TRACE_VIEW, Some("draw"));
        // These calls precede the Java try. Their failures intentionally do
        // not execute its later drawing/Trace finally or undo earlier writes.
        self.add_frame_commit_callback_if_needed(owned)?;
        let mut using_async = self.is_hardware_enabled()
            && self.fields.lock().unwrap_or_else(|e| e.into_inner()).active_surface_sync_group.is_some();
        if using_async {
            let sync_buffer = self.fields.lock().unwrap_or_else(|e| e.into_inner()).sync_buffer;
            let group = self.fields.lock().unwrap_or_else(|e| e.into_inner()).active_surface_sync_group.clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
            self.register_callbacks_for_sync(sync_buffer, group)?;
        } else if self.fields.lock().unwrap_or_else(|e| e.into_inner()).has_pending_transactions {
            self.register_callback_for_pending_transactions()?;
        }
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).has_pending_transactions = false;
        let drawn = (|| {
            let force_draw = using_async && self.fields.lock().unwrap_or_else(|e| e.into_inner()).sync_buffer;
            let can_use_async = self.draw(owned, full_redraw, force_draw)?;
            if using_async && !can_use_async {
                self.current_renderer().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                    .set_frame_callback(None);
                using_async = false;
            }
            Ok::<_, CallbackFailure>(())
        })();
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).is_drawing = false;
        native_trace_client::trace_end(TRACE_VIEW);
        drawn?;

        let count = attach.fields.lock().unwrap_or_else(|e| e.into_inner()).pending_animating_render_nodes.as_ref().map(Vec::len);
        if let Some(count) = count {
            for index in 0..count {
                let node = {
                    let fields = attach.fields.lock().unwrap_or_else(|e| e.into_inner());
                    let nodes = fields.pending_animating_render_nodes.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                    nodes.get(index).cloned().ok_or(nodes.len())
                }.map_err(|size| native_throwable_sdk::index_out_of_bounds_message(Some(
                    &format!("Index {index} out of bounds for length {size}").to_utf16_vec())))?;
                node.force_end_animators();
            }
            let retired = attach.fields.lock().unwrap_or_else(|e| e.into_inner()).pending_animating_render_nodes.as_mut()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.drain(..).collect::<Vec<_>>();
            drop(retired);
        }
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).report_next_draw {
            let latch = self.fields.lock().unwrap_or_else(|e| e.into_inner()).window_draw_count_down.clone();
            if let Some(latch) = latch {
                if let Err(interrupted) = latch.await_interruptibly() {
                    let tag = self.fields.lock().unwrap_or_else(|e| e.into_inner()).tag.clone();
                    let _written = native_log_println::println(6, &tag, &units("Window redraw count down interrupted!"));
                    drop(interrupted);
                }
                let retired = self.fields.lock().unwrap_or_else(|e| e.into_inner()).window_draw_count_down.take();
                drop(retired);
            }
            if let Some(renderer) = self.current_renderer() {
                let stopped = self.fields.lock().unwrap_or_else(|e| e.into_inner()).stopped;
                renderer.set_stopped(stopped);
            }
            if self.fields.lock().unwrap_or_else(|e| e.into_inner()).surface_holder.is_some() && self.surface.is_valid() {
                return Err(unpaired("Root actual SurfaceCallbackHelper redraw/Handler/holder callbacks"));
            } else if !using_async {
                if let Some(renderer) = self.current_renderer() { renderer.fence(); }
            }
        }
        let group = self.fields.lock().unwrap_or_else(|e| e.into_inner()).active_surface_sync_group.clone();
        if let Some(group) = group.filter(|_| !using_async) { group.mark_sync_ready()?; }
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).perform_content_capture {
            self.perform_content_capture_initial_report()?;
        }
        Ok(true)
        })();
        self.window_diag("performDraw.return", format_args!("drawn={:?}", result.as_ref().ok()), result.as_ref().err());
        result
    }

    unsafe fn add_frame_commit_callback_if_needed(&self, owned: &RootOwned) -> Result<(), CallbackFailure> {
        if !self.is_hardware_enabled() { return Ok(()); }
        let callbacks = self.with_observer_read(owned, |observer| observer.capture_frame_commit_callbacks())?;
        if callbacks.as_ref().map_or(false, |callbacks| !callbacks.is_empty()) {
            // No current hierarchy caller registers these Runnables. Do not
            // turn a future positive capture into a successful dropped callback.
            return Err(unpaired("Root frame-commit Runnables native callback/front-of-queue producer"));
        }
        Ok(())
    }

    unsafe fn draw(&self, owned: &RootOwned, mut full_redraw: bool, force_draw: bool) -> Result<bool, CallbackFailure> {
        if !self.surface.is_valid() { return Ok(false); }
        if !FIRST_DRAW.complete.load(Ordering::Relaxed) {
            let _original_lock = FIRST_DRAW.lock.enter();
            FIRST_DRAW.complete.store(true, Ordering::Relaxed);
            if !FIRST_DRAW.handlers.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
                return Err(unpaired("Root actual first-draw Runnable posts"));
            }
        }
        self.scroll_to_rect_or_focus(None, false)?;
        let attach = self.attach_info.get().expect("original AttachInfo assigned");
        let scroll_changed = attach.fields.lock().unwrap_or_else(|e| e.into_inner()).view_scroll_changed;
        if scroll_changed {
            attach.fields.lock().unwrap_or_else(|e| e.into_inner()).view_scroll_changed = false;
            self.with_observer_read(owned, |observer| observer.dispatch_on_scroll_changed())?;
        }
        let (cur_scroll_y, animating_pan) = self.advance_pan_scroll();
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_scroll_y != cur_scroll_y {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).cur_scroll_y = cur_scroll_y;
            full_redraw = true;
            let view = self.fields.lock().unwrap_or_else(|e| e.into_inner()).view.clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?;
            if let Some(taker) = view.allocation()?.root_surface_taker() {
                taker.on_root_view_scroll_y_changed(cur_scroll_y)?;
            }
        }
        let app_scale = attach.fields.lock().unwrap_or_else(|e| e.into_inner()).application_scale;
        let scaling_required = attach.fields.lock().unwrap_or_else(|e| e.into_inner()).scaling_required;
        let dirty = self.fields.lock().unwrap_or_else(|e| e.into_inner()).dirty.clone();
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).surface_holder.is_some() {
            *dirty.lock().unwrap_or_else(|e| e.into_inner()) = crate::native_rect::Rect::default();
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).pan_scroll = None;
            return Ok(false);
        }
        if full_redraw {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            *dirty.lock().unwrap_or_else(|e| e.into_inner()) = crate::native_rect::Rect { left: 0, top: 0,
                right: (fields.width as f32 * app_scale + 0.5) as i32,
                bottom: (fields.height as f32 * app_scale + 0.5) as i32 };
        }
        self.with_observer_read(owned, |observer| observer.dispatch_on_draw())?;
        let mut x_offset = self.fields.lock().unwrap_or_else(|e| e.into_inner()).canvas_offset_x.wrapping_neg();
        let mut y_offset = self.fields.lock().unwrap_or_else(|e| e.into_inner()).canvas_offset_y.wrapping_neg().wrapping_add(cur_scroll_y);
        let insets = *self.window_attributes.attributes().surface_insets.lock().unwrap_or_else(|e| e.into_inner());
        x_offset = x_offset.wrapping_sub(insets.left);
        y_offset = y_offset.wrapping_sub(insets.top);
        dirty.lock().unwrap_or_else(|e| e.into_inner()).offset(insets.left, insets.top);
        let drawable = attach.fields.lock().unwrap_or_else(|e| e.into_inner()).accessibility_focus_drawable.clone();
        let mut accessibility_focus_dirty = false;
        if let Some(drawable) = drawable {
            let bounds = attach.fields.lock().unwrap_or_else(|e| e.into_inner()).tmp_inval_rect.clone();
            let mut value = *bounds.lock().unwrap_or_else(|e| e.into_inner());
            if !self.get_accessibility_focused_rect(&mut value)? { value = crate::native_rect::Rect::default(); }
            *bounds.lock().unwrap_or_else(|e| e.into_inner()) = value;
            let handle = drawable.lock().unwrap_or_else(|e| e.into_inner()).as_native_handle();
            accessibility_focus_dirty = value != crate::native_graphics_drawable::borrow_instance(handle).bounds()?;
        }
        let frame_time = self.choreographer.get().expect("original Choreographer assigned").frame_time_nanos()?;
        attach.fields.lock().unwrap_or_else(|e| e.into_inner()).drawing_time = frame_time / 1_000_000;
        let needs_draw = !dirty.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
            || self.fields.lock().unwrap_or_else(|e| e.into_inner()).is_animating || accessibility_focus_dirty;
        let mut use_async = false;
        if needs_draw {
            if self.is_hardware_enabled() {
                let mut invalidate_root = accessibility_focus_dirty
                    || self.fields.lock().unwrap_or_else(|e| e.into_inner()).invalidate_root_requested;
                self.fields.lock().unwrap_or_else(|e| e.into_inner()).invalidate_root_requested = false;
                self.fields.lock().unwrap_or_else(|e| e.into_inner()).is_animating = false;
                {
                    let mut fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
                    if fields.hardware_y_offset != y_offset || fields.hardware_x_offset != x_offset {
                        fields.hardware_y_offset = y_offset;
                        fields.hardware_x_offset = x_offset;
                        invalidate_root = true;
                    }
                }
                if invalidate_root { self.current_renderer().ok_or_else(native_throwable_sdk::null_pointer_failure)?.invalidate_root(); }
                *dirty.lock().unwrap_or_else(|e| e.into_inner()) = crate::native_rect::Rect::default();
                let updated = self.update_content_draw_bounds()?;
                if self.fields.lock().unwrap_or_else(|e| e.into_inner()).report_next_draw {
                    self.current_renderer().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_stopped(false);
                }
                if updated { self.request_draw_window()?; }
                use_async = true;
                if self.fields.lock().unwrap_or_else(|e| e.into_inner()).update_hdr_sdr_ratio_info {
                    self.fields.lock().unwrap_or_else(|e| e.into_inner()).update_hdr_sdr_ratio_info = false;
                    let render_ratio = self.fields.lock().unwrap_or_else(|e| e.into_inner()).render_hdr_sdr_ratio;
                    let desired_ratio = self.fields.lock().unwrap_or_else(|e| e.into_inner()).desired_hdr_sdr_ratio;
                    self.transaction.lock().unwrap_or_else(|e| e.into_inner()).set_extended_range_brightness(
                        &self.surface_control, render_ratio, desired_ratio)?;
                    let _applied = self.apply_transaction_on_draw(&self.transaction)?;
                    let render_ratio = self.fields.lock().unwrap_or_else(|e| e.into_inner()).render_hdr_sdr_ratio;
                    self.current_renderer().ok_or_else(native_throwable_sdk::null_pointer_failure)?.set_target_hdr_sdr_ratio(render_ratio);
                }
                if force_draw { self.current_renderer().ok_or_else(native_throwable_sdk::null_pointer_failure)?.force_draw_next_frame(); }
                let renderer = self.current_renderer().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                let view = self.fields.lock().unwrap_or_else(|e| e.into_inner()).view.clone().map(|view| view.rooted()).transpose()?;
                renderer.draw(view.as_ref(), attach, self)?;
            } else {
                if self.current_renderer().is_some()
                    && !self.current_renderer().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_enabled()
                    && self.current_renderer().ok_or_else(native_throwable_sdk::null_pointer_failure)?.is_requested() && self.surface.is_valid() {
                    let width = self.fields.lock().unwrap_or_else(|e| e.into_inner()).width;
                    let height = self.fields.lock().unwrap_or_else(|e| e.into_inner()).height;
                    let initialized = self.current_renderer().ok_or_else(native_throwable_sdk::null_pointer_failure)?
                        .initialize_if_needed(width, height, attach, Some(&self.surface), Some(&insets));
                    match initialized {
                        Err(error) if native_throwable_sdk::catch_membership(&error)
                            == Some(native_throwable_sdk::CatchMembership::SurfaceOutOfResources) => {
                            self.handle_out_of_resources(&error)?;
                            return Ok(false);
                        },
                        Err(error) => return Err(error),
                        Ok(_) => {},
                    }
                    self.fields.lock().unwrap_or_else(|e| e.into_inner()).full_redraw_needed = true;
                    self.schedule_traversals()?;
                    return Ok(false);
                }
                if !self.draw_software(x_offset, y_offset, scaling_required, &dirty)? {
                    return Ok(false);
                }
            }
        }
        if animating_pan {
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).full_redraw_needed = true;
            self.schedule_traversals()?;
        }
        Ok(use_async)
    }

    unsafe fn draw_software(&self, x_offset: i32, y_offset: i32, scaling_required: bool,
        dirty: &Arc<Mutex<crate::native_rect::Rect>>) -> Result<bool, CallbackFailure> {
        // Same try covers lock and setDensity. The original Surface canvas
        // and locked native strong both remain owned across draw and finally.
        let locked = (|| {
            let canvas = self.surface.lock_canvas(Some(dirty))?;
            canvas.set_density(self.fields.lock().unwrap_or_else(|e| e.into_inner()).density);
            Ok::<_, CallbackFailure>(canvas)
        })();
        let canvas = match locked {
            Ok(canvas) => canvas,
            Err(error) if native_throwable_sdk::catch_membership(&error)
                == Some(native_throwable_sdk::CatchMembership::SurfaceOutOfResources) => {
                self.handle_out_of_resources(&error)?;
                return Ok(false);
            },
            Err(error) if native_throwable_sdk::catch_membership(&error)
                == Some(native_throwable_sdk::CatchMembership::IllegalArgument) => {
                self.log_draw_failure("Could not lock surface", &error)?;
                self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout_requested = true;
                return Ok(false);
            },
            Err(error) => return Err(error),
        };
        let drawn = (|| {
            if !canvas.is_opaque() || y_offset != 0 || x_offset != 0 {
                canvas.draw_color_mode(0, 0)?;
            }
            *dirty.lock().unwrap_or_else(|e| e.into_inner()) = crate::native_rect::Rect::default();
            self.fields.lock().unwrap_or_else(|e| e.into_inner()).is_animating = false;
            let view = self.fields.lock().unwrap_or_else(|e| e.into_inner()).view.clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?;
            view.allocation()?.inherited_view().mark_drawn();
            canvas.translate(x_offset.wrapping_neg() as f32, y_offset.wrapping_neg() as f32);
            let translator = self.fields.lock().unwrap_or_else(|e| e.into_inner()).translator.clone();
            if let Some(translator) = translator {
                let scale = translator.application_scale();
                canvas.scale(scale, scale);
            }
            let noncompat_density = self.fields.lock().unwrap_or_else(|e| e.into_inner()).noncompat_density;
            canvas.set_screen_density(if scaling_required { noncompat_density } else { 0 });
            let view = self.fields.lock().unwrap_or_else(|e| e.into_inner()).view.clone()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?.rooted()?;
            let drawing = crate::native_view::DrawingCanvas::Raster(&canvas);
            view.with_read(|read| view.allocation()?.draw_in_read(&drawing, read))?;
            self.draw_accessibility_focused_drawable_if_needed(&drawing)
        })();
        // Original finally is NOT first-error-wins: an IAE from unlock logs,
        // sets layoutRequested, and return false overrides a pending body throw.
        match self.surface.unlock_canvas_and_post(Some(&canvas)) {
            Err(error) if native_throwable_sdk::catch_membership(&error)
                == Some(native_throwable_sdk::CatchMembership::IllegalArgument) => {
                self.log_draw_failure("Could not unlock surface", &error)?;
                self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout_requested = true;
                Ok(false)
            },
            Err(error) => Err(error),
            Ok(()) => { drawn?; Ok(true) },
        }
    }
    unsafe fn log_draw_failure(&self, message: &str, error: &CallbackFailure)
        -> Result<(), CallbackFailure> {
        let tag = self.fields.lock().unwrap_or_else(|e| e.into_inner()).tag.clone();
        let readout = native_throwable_sdk::borrowed_readout(error)
            .unwrap_or(native_throwable_print_abi::BorrowedException::UNAVAILABLE);
        crate::native_log_output::write_exception_utf16(0, 6, &tag, &units(message), readout)
            .map(|_| ()).map_err(crate::native_log_output::LogPrintFailure::into_callback_failure)
    }
    unsafe fn handle_out_of_resources(&self, error: &CallbackFailure)
        -> Result<(), CallbackFailure> {
        self.log_draw_failure("OutOfResourcesException initializing HW surface", error)?;
        let window = self.window.get().expect("original W assigned").as_binder();
        match self.window_session.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?
            .out_of_memory_status(Some(&window)) {
            Ok(false) if native_process_uid::my_uid() != 1000 => {
                let tag = self.fields.lock().unwrap_or_else(|e| e.into_inner()).tag.clone();
                // Original Slog warning before the original Process.killProcess.
                crate::native_log_output::warning(3, &String::from_utf16_lossy(&tag),
                    "No processes killed for memory; killing self");
                crate::native_process_signal_client::kill_process(getpid());
            },
            Ok(_) => {},
            Err(status) => {
                let error = native_binder_failure_sdk::status_to_callback_failure(status);
                if !native_binder_death::is_remote_callback_failure(&error) { return Err(error); }
            },
        }
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).layout_requested = true;
        Ok(())
    }
    fn window_callback(&self, index: usize) -> Result<Arc<dyn crate::native_view_root_impl::WindowCallbacks>, CallbackFailure> {
        let callback = {
            let fields = self.fields.lock().unwrap_or_else(|e| e.into_inner());
            fields.window_callbacks.get(index).cloned().ok_or(fields.window_callbacks.len())
        }.map_err(|size| native_throwable_sdk::index_out_of_bounds_message(Some(
            &format!("Index {index} out of bounds for length {size}").to_utf16_vec())))?;
        callback.ok_or_else(native_throwable_sdk::null_pointer_failure)
    }
    unsafe fn update_content_draw_bounds(&self) -> Result<bool, CallbackFailure> {
        let mut updated = false;
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).use_mt_renderer {
            let count = self.fields.lock().unwrap_or_else(|e| e.into_inner()).window_callbacks.len();
            for index in (0..count).rev() {
                let callback = self.window_callback(index)?;
                let insets = *self.window_attributes.attributes().surface_insets.lock().unwrap_or_else(|e| e.into_inner());
                let width = self.fields.lock().unwrap_or_else(|e| e.into_inner()).width;
                let height = self.fields.lock().unwrap_or_else(|e| e.into_inner()).height;
                updated |= callback.on_content_drawn(insets.left, insets.top, width, height)?;
            }
        }
        // Original non-short-circuit OR retains the final live state reads.
        let resizing = self.fields.lock().unwrap_or_else(|e| e.into_inner()).drag_resizing;
        Ok(updated | (resizing && self.fields.lock().unwrap_or_else(|e| e.into_inner()).report_next_draw))
    }
    unsafe fn request_draw_window(&self) -> Result<(), CallbackFailure> {
        if !self.fields.lock().unwrap_or_else(|e| e.into_inner()).use_mt_renderer { return Ok(()); }
        if self.fields.lock().unwrap_or_else(|e| e.into_inner()).report_next_draw {
            let count = self.fields.lock().unwrap_or_else(|e| e.into_inner()).window_callbacks.len() as i32;
            let latch = Arc::new(CountDownLatch::new(count)
                .map_err(|failure| CallbackFailure::from_uncaught(failure))?);
            let retired = self.fields.lock().unwrap_or_else(|e| e.into_inner()).window_draw_count_down.replace(latch);
            drop(retired);
        }
        let count = self.fields.lock().unwrap_or_else(|e| e.into_inner()).window_callbacks.len();
        for index in (0..count).rev() {
            let callback = self.window_callback(index)?;
            let report = self.fields.lock().unwrap_or_else(|e| e.into_inner()).report_next_draw;
            callback.on_request_draw(report)?;
        }
        Ok(())
    }

    unsafe fn perform_content_capture_initial_report(&self) -> Result<(), CallbackFailure> {
        self.fields.lock().unwrap_or_else(|e| e.into_inner()).perform_content_capture = false;
        let _root_view = self.fields.lock().unwrap_or_else(|e| e.into_inner()).view.clone();
        if native_trace_client::is_tag_enabled(TRACE_VIEW) {
            native_trace_client::trace_begin(TRACE_VIEW, Some("dispatchContentCapture() for ViewRootImpl"));
        }
        let result = (|| {
            if !self.is_content_capture_enabled()? { return Ok(()); }
            Err(unpaired("Root positive ContentCapture session bounds/initial structure"))
        })();
        native_trace_client::trace_end(TRACE_VIEW);
        result
    }
    pub(super) unsafe fn is_content_capture_enabled(&self) -> Result<bool, CallbackFailure> {
        let value = self.fields.lock().unwrap_or_else(|e| e.into_inner()).content_capture_enabled;
        match value {
            1 => Ok(true), 2 => Ok(false),
            0 => {
                let enabled = if self.context.content_capture_options()?.is_none() { false }
                    else { return Err(unpaired("Root actual AttachInfo.getContentCaptureManager/isContentCaptureEnabled")); };
                self.fields.lock().unwrap_or_else(|e| e.into_inner()).content_capture_enabled = if enabled { 1 } else { 2 };
                Ok(enabled)
            },
            _ => {
                let _written = native_log_println::println(5, &units("ViewRootImpl"),
                    &units(&format!("isContentCaptureEnabled(): invalid state {value}")));
                Ok(false)
            },
        }
    }
}
extern "C" {
    // Existing bionic interface used by original Process.myPid.
    fn getpid() -> i32;
}
