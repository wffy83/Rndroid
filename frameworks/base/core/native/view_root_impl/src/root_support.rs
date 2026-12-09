// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Remaining same-Root readers, delayed H22 producer and selected callback gates.
#[cfg(native_framework_libcore)]
use crate::native_event_log_client;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::*;
use window_focus::unpaired;

impl ViewRootImpl {
    pub(super) unsafe fn post_invalidate_world_delayed(&self, delay: i64) -> Result<(), CallbackFailure> {
        let message = native_message_client::Message::obtain();
        message.set_what(22);
        let _posted = crate::native_message::send_to_handler_delayed(message.as_raw(),
            self.outward_handler()?.into_owned_native_handle(), delay)
            .map_err(|failure| CallbackFailure::from_owned_handle(failure))?;
        Ok(()) // Original sendEmptyMessageDelayed's Boolean is ignored.
    }
    pub(super) unsafe fn handle_invalidate_world(&self) -> Result<(), CallbackFailure> {
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        if let Some(view) = view { invalidate_world(&view.rooted()?)?; }
        Ok(())
    }
    pub(super) unsafe fn construct_input_compat_override(&self, _name: &str)
        -> Result<Option<crate::native_input_event_compat_processor::InputEventCompatProcessor>, CallbackFailure> {
        // Original selected config.xml value is empty; default construction is
        // already real. Non-empty overrides require their actual native class
        // producer and original caught failure/log/null assignment, not a guessed
        // ClassNotFound or a silently selected default processor.
        Err(unpaired("Root non-empty compatibility processor override constructor is not implemented"))
    }
    pub(super) unsafe fn local_window_token_text(&self, _token: &binder::SpIBinder)
        -> Result<Vec<u16>, CallbackFailure> {
        // W, plain leash and remote BinderProxy identities are handled by the
        // caller. A different local subclass must use its real producer/toString.
        Err(unpaired("Root arbitrary local Window token subclass diagnostic is not implemented"))
    }
    pub(super) unsafe fn dispatch_window_size_is_changing(&self, _get_frame: impl Fn() -> crate::native_rect::Rect)
        -> Result<(), CallbackFailure> {
        // Entered only for an active drag resize with MT renderer. The selected
        // full-screen Home does not initiate user drag resizing; its normal H4/H5
        // size/configuration and frame commits remain implemented in resize_dispatch.
        Err(unpaired("Root active drag WindowCallbacks.onWindowSizeIsChanging is not implemented"))
    }
    pub(super) unsafe fn rebind_rebuilt_child(&self) -> Result<(), CallbackFailure> {
        let view = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone();
        if let Some(view) = view {
            let allocation = view.rooted()?.allocation()?;
            if let Some(taker) = allocation.root_surface_taker() {
                let had_surface_callback = self.fields.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).surface_holder_callback.is_some();
                if had_surface_callback {
                    return Err(unpaired("Root remove callback from preserved TakenSurfaceHolder"));
                }
                let surface = taker.will_take_surface();
                let take_surface = surface.is_some();
                {
                    let mut fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                    fields.surface_holder_callback = surface;
                    if !take_surface { fields.surface_holder.take(); }
                }
                if take_surface { self.create_taken_surface_holder()?; }

                let input = taker.will_take_input_queue();
                let take_input = input.is_some();
                let previous = std::mem::replace(&mut self.fields.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner).input_queue_callback, input);
                drop(previous);
                if take_input {
                    return Err(unpaired("Root onInputQueueCreated for preserved InputQueue"));
                }
            }
        }
        let resources = self.context.view_resources()?.ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let configuration = crate::native_system_resources::reference_configuration_object(resources.borrowed_handle())
            .map_err(super::resource_failure)?;
        self.update_last_configuration_from_resources(&configuration)?;
        self.report_next_draw("rebuilt");
        let stopped = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner).stopped;
        if stopped { self.set_window_stopped(false)?; }
        Ok(())
    }
    pub(super) unsafe fn dispatch_fake_focus(&self) -> Result<(), CallbackFailure> {
        let upcoming = {
            let _monitor = self.monitor.enter();
            let fields = self.fields.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            fields.window_focus_changed && fields.upcoming_window_focus
        };
        let current = self.attach_info.get().expect("original AttachInfo assigned")
            .has_window_focus.load(Ordering::Relaxed);
        if upcoming || current { return Ok(()); }
        let owned = self.rooted().owned()?;
        self.log_fake_focus("Giving fake focus to ", "reason=unity bug workaround");
        self.dispatch_focus_event(&owned, true, true)?;
        self.log_fake_focus("Removing fake focus from ", "reason=timeout callback");
        self.dispatch_focus_event(&owned, false, true)
    }
    fn log_fake_focus(&self, prefix: &str, reason: &str) {
        let mut message: Vec<u16> = prefix.to_utf16_vec();
        match self.base_package_name.get().expect("original base package assigned") {
            Some(package) => message.extend(package),
            None => message.extend("null".encode_utf16()),
        }
        let _written = native_event_log_client::write_event_array(62001, Some(&[
            native_event_log_client::EventItem::StringUtf16(&message),
            native_event_log_client::EventItem::String(reason),
        ]));
    }
}
unsafe fn invalidate_world(view: &ViewReference) -> Result<(), CallbackFailure> {
    let allocation = view.allocation()?;
    allocation.invalidate()?;
    if let Some(group) = allocation.inherited_group() {
        let mut index = 0;
        // Original live getChildCount/getChildAt after each child's invalidation.
        while index < group.child_count() {
            group.with_child_at(index, |child| {
                let child = child.ok_or_else(native_throwable_sdk::null_pointer_failure)?.inherited_view().reference()?;
                invalidate_world(&child)
            })?;
            index += 1;
        }
    }
    Ok(())
}
