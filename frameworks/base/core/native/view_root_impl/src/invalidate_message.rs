// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original H MSG_INVALIDATE's same View object, canonical Message and same queue.
use super::ViewRootImpl;
use native_application_abi::Reference;
use native_handler_runtime::{CallbackFailure, ObjectToken};
use crate::native_view::ViewReference;
use std::{any::Any, sync::Arc};

struct ViewMessage { view: ViewReference, identity: ObjectToken }
impl crate::native_message::RustMessageObject for ViewMessage {
    fn as_any(&self) -> &dyn Any { self }
    fn identity(&self) -> ObjectToken { self.identity }
    unsafe fn to_string_utf16(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        self.view.allocation()?.to_string_utf16().map(Some)
    }
}
impl ViewRootImpl {
    pub(super) fn send_invalidate_delayed(&self, borrowed_view: &Reference, delay_millis: i64)
        -> Result<(), CallbackFailure> {
        let view = unsafe { ViewReference::from_borrowed_reference(borrowed_view) }
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let identity = view.object_token()?;
        let message = native_message_client::Message::obtain();
        message.set_what(1);
        unsafe {
            crate::native_message::set_rust_object(message.as_raw(), Some(Arc::new(ViewMessage { view, identity })));
            // Owned same H additionally carries its independent whole Root source;
            // the Message object retains the same View/component through recycle.
            let _posted = crate::native_message::send_to_handler_delayed(message.as_raw(),
                self.outward_handler()?.into_owned_native_handle(), delay_millis)
                .map_err(|failure| CallbackFailure::from_owned_handle(failure))?;
        }
        Ok(())
    }
    pub(super) unsafe fn handle_invalidate_message(&self, message: &native_message_client::Message)
        -> Result<(), CallbackFailure> {
        let object = crate::native_message::rust_object(message.as_raw())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let view = object.as_any().downcast_ref::<ViewMessage>()
            .ok_or_else(|| CallbackFailure::new(std::io::Error::new(
                std::io::ErrorKind::Unsupported, "MSG_INVALIDATE non-View mObj cast is unpaired")))?;
        view.view.view().invalidate()
    }
}
