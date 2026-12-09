// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! DisplayContent's system-gesture exclusion calculation and listener delivery.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use native_framework::RegionIterator;
use native_framework::native_system_gesture_exclusion_listener::{CallFailure, Listener, ListenerReference};

type RegionObject = Arc<Mutex<Region>>;
const DIFFERENCE: i32 = 0;
const INTERSECT: i32 = 1;
const UNION: i32 = 2;
const TYPE_SYSTEM_GESTURES: i32 = 1 << 4;
const FLAG_NOT_TOUCHABLE: u32 = 0x10;

impl DisplayContent {
    fn exclusion_fields(&self) -> Result<(Arc<RemoteCallbackList>, RegionObject, RegionObject, bool), CallbackFailure> {
        let fields = self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let fields = fields.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        Ok((
            fields.system_gesture_exclusion_listeners.clone(),
            fields.system_gesture_exclusion.clone(),
            fields.system_gesture_exclusion_unrestricted.clone(),
            fields.system_gesture_exclusion_was_restricted,
        ))
    }

    pub(in crate::window_manager) fn gesture_exclusion_listener(&self, listener: Option<Arc<Listener>>, register: bool)
        -> Result<(), CallbackFailure>
    {
        self.gesture_exclusion_listener_from_binder(
            listener.map(|listener| Arc::new(ListenerReference::from_object(listener))), register,
        )
    }

    pub(in crate::window_manager) fn gesture_exclusion_listener_from_binder(
        &self,
        listener: Option<Arc<ListenerReference>>,
        register: bool,
    ) -> Result<(), CallbackFailure> {
        let listener = listener.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (listeners, _, _, _) = self.exclusion_fields()?;
        let binder = listener.as_binder()?;
        let status_to_failure = native_framework::native_binder_failure_sdk::status_to_callback_failure;
        if !register {
            return listeners.unregister(&binder).map(|_| ()).map_err(status_to_failure);
        }

        // The cookie carries the actual asInterface result associated with this registration.
        listeners.register_with_cookie(binder, Some(listener.clone())).map_err(status_to_failure)?;
        let changed = listeners.registered_callback_count() == 1
            && self.update_system_gesture_exclusion()?;
        if !changed {
            let (_, region, unrestricted, restricted) = self.exclusion_fields()?;
            catch_remote(
                listener.on_changed(self.display_id_for_root(), Some(&region),
                    restricted.then_some(&unrestricted)),
                "Failed to notify SystemGestureExclusionListener during register",
            )?;
        }
        Ok(())
    }

    pub(in crate::window_manager) fn update_system_gesture_exclusion(&self) -> Result<bool, CallbackFailure> {
        let (listeners, stored, unrestricted, _) = self.exclusion_fields()?;
        if listeners.registered_callback_count() == 0 {
            return Ok(false);
        }
        let mut region = Region::obtain();
        // Calculation precedes the original recycle finally.
        let restricted = self.calculate_system_gesture_exclusion(&mut region, Some(&unrestricted))?;
        self.fields_through_session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut().expect("original DisplayContent fields").system_gesture_exclusion_was_restricted =
            restricted;
        {
            let mut stored = stored.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            if stored.equals_region(Some(&region)) {
                region.recycle();
                return Ok(false);
            }
            stored.set(&region);
        }

        let region = Arc::new(Mutex::new(region));
        let result = (|| {
            // Java finishes explicitly after reverse delivery. An unchecked local failure
            // leaves RemoteCallbackList's broadcast active, but still recycles the Region.
            let callbacks = listeners.begin_broadcast_explicit_typed()
                .map_err(WindowManagerService::broadcast_failure)?;
            for index in (0..callbacks.callbacks().len()).rev() {
                let listener = callbacks.cookie(index)
                    .and_then(|cookie| cookie.downcast_ref::<ListenerReference>())
                    .ok_or_else(|| crate::window_manager::display_area::ordering_failure(
                        "SystemGestureExclusion listener registration lacks its interface"))?;
                catch_remote(
                    listener.on_changed(self.display_id_for_root(), Some(&region),
                        restricted.then_some(&unrestricted)),
                    "Failed to notify SystemGestureExclusionListener",
                )?;
            }
            callbacks.finish_typed().map_err(WindowManagerService::broadcast_failure)?;
            Ok(true)
        })();
        match Arc::try_unwrap(region) {
            Ok(region) => region.into_inner().unwrap_or_else(std::sync::PoisonError::into_inner).recycle(),
            Err(retained) => {
                // A synchronous local consumer can retain the Region object. Clear it at the
                // original recycle point and leave allocation release to its final owner.
                retained.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_empty();
            }
        }
        result
    }

    pub(in crate::window_manager) fn calculate_system_gesture_exclusion(
        &self,
        out: &mut Region,
        unrestricted: Option<&RegionObject>,
    ) -> Result<bool, CallbackFailure> {
        out.set_empty();
        if let Some(unrestricted) = unrestricted {
            unrestricted.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_empty();
        }

        let mut unhandled = Region::obtain();
        let frames = self.display_frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let (width, height) = frames.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .gesture_dimensions();
        unhandled.set_rect(0, 0, width, height);

        let raw = self.insets_state_controller_for_policy()
            .map_err(crate::window_manager::display_area::ordering_failure)?.raw_state();
        let (frame, insets) = {
            let state = raw.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            let frame = state.display_frame();
            (frame, state.calculate_insets(frame, TYPE_SYSTEM_GESTURES, false))
        };
        let left = Rect { right: frame.left.wrapping_add(insets[0]), ..frame };
        let right = Rect { left: frame.right.wrapping_sub(insets[2]), ..frame };
        {
            let mut fields = self.fields_through_session.lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let fields = fields.as_mut().expect("original DisplayContent fields");
            fields.system_gesture_frame_left = left;
            fields.system_gesture_frame_right = right;
        }

        let mut touchable = Region::obtain();
        let mut local = Region::obtain();
        let limit = self.system_gesture_exclusion_limit.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let mut remaining = [limit; 2];
        let recents = self.service_for_window()?.recents_animation_controller_for_keep_clear();
        self.for_all_windows_top_to_bottom(&mut |window| {
            let window = window.retained_window_reference();
            let ignore_recents = match &recents {
                Some(recents) => recents.should_apply_input_consumer(
                    window.token.as_activity_record().map(Arc::as_ref))?,
                None => false,
            };
            if !window.can_receive_touch_input()? || !window.is_visible()
                || window.has_layout_flag_for_keyguard(FLAG_NOT_TOUCHABLE)
                || unhandled.is_empty() || ignore_recents
            {
                return Ok(false);
            }

            window.effective_touchable_region(&mut touchable)?;
            touchable.op_region(&unhandled, INTERSECT);
            window.gesture_exclusion_local(&touchable, &mut local)?;

            if window.gesture_exclusion_restrictions(false) {
                remaining[0] = add_to_global_and_consume_limit(&local, out, &left, remaining[0], &window, 0)?;
                remaining[1] = add_to_global_and_consume_limit(&local, out, &right, remaining[1], &window, 1)?;
                let mut middle = Region::obtain();
                middle.set(&local);
                middle.op_rect(left.left, left.top, left.right, left.bottom, DIFFERENCE);
                middle.op_rect(right.left, right.top, right.right, right.bottom, DIFFERENCE);
                out.op_region(&middle, UNION);
                middle.recycle();
            } else {
                if window.gesture_exclusion_restrictions(true) {
                    add_to_global_and_consume_limit(&local, out, &left, i32::MAX, &window, 0)?;
                    add_to_global_and_consume_limit(&local, out, &right, i32::MAX, &window, 1)?;
                }
                out.op_region(&local, UNION);
            }
            if let Some(unrestricted) = unrestricted {
                unrestricted.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
                    .op_region(&local, UNION);
            }
            unhandled.op_region(&touchable, DIFFERENCE);
            Ok(false)
        })?;
        local.recycle();
        touchable.recycle();
        unhandled.recycle();
        Ok(remaining[0] < limit || remaining[1] < limit)
    }
}

fn add_to_global_and_consume_limit(
    local: &Region,
    global: &mut Region,
    edge: &Rect,
    limit: i32,
    window: &crate::window_manager::window_state::WindowState,
    side: usize,
) -> Result<i32, CallbackFailure> {
    let mut region = Region::obtain();
    region.set(local);
    region.op_rect(edge.left, edge.top, edge.right, edge.bottom, INTERSECT);

    // RegionUtils visits separate Rect values in reverse RegionIterator order.
    let mut iterator = RegionIterator::new(&region);
    let mut rectangles = Vec::new();
    let mut rect = Rect::default();
    while iterator.next(Some(&mut rect))? {
        rectangles.push(rect);
    }
    drop(iterator);

    let mut remaining = limit;
    let mut requested = 0i32;
    for mut rect in rectangles.into_iter().rev() {
        if remaining <= 0 {
            break;
        }
        let height = rect.bottom.wrapping_sub(rect.top);
        requested = requested.wrapping_add(height);
        if height > remaining {
            rect.top = rect.bottom.wrapping_sub(remaining);
        }
        remaining = remaining.wrapping_sub(height);
        global.op_rect(rect.left, rect.top, rect.right, rect.bottom, UNION);
    }

    window.set_last_exclusion_heights(side, requested, limit.wrapping_sub(remaining))?;
    region.recycle();
    Ok(remaining)
}

fn catch_remote(result: Result<(), CallFailure>, message: &str) -> Result<(), CallbackFailure> {
    match result {
        Ok(()) => Ok(()),
        Err(failure) if failure.remote_exception => {
            let readout = native_throwable_sdk::borrowed_readout(&failure.original)
                .ok_or_else(|| failure.original.clone())?;
            unsafe {
                native_framework::native_log_output::write_exception_utf16(
                    native_framework::native_log_output::SYSTEM, 6, crate::window_manager::WINDOW_MANAGER_LOG_TAG,
                    &message.to_utf16_vec(), readout,
                )
            }.map(|_| ()).map_err(native_framework::native_log_output::LogPrintFailure::into_callback_failure)
        }
        Err(failure) => Err(failure.original),
    }
}
