// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original registered receiver's outward target and allocating-code admission.
//!
//! The component's resident receiver remains inward. Only its actual dispatcher
//! publication upgrades the original Application binding; accepted Record/Args
//! keep those exact roots through callback, cancellation and release.

use super::{ContextReceiverError, NativeBroadcastReceiverObject, RegisteredReceiverBody};
use native_handler_runtime::CallbackFailure;
use std::mem::MaybeUninit;

impl NativeBroadcastReceiverObject {
    pub(super) fn for_registration(&self) -> Result<Self, CallbackFailure> {
        if self.outward_root.is_some() || self.resident_outward.is_some() {
            return Ok(self.clone());
        }
        // Resident Native subclasses have real strong Rust fields, not APP
        // Fields/code metadata. Promote their constructor-issued SAME owner
        // outside the receiver-body mutex; a retired implicit this is not null.
        if let Some(owner)=&self.resident_enclosing{
            let owner=owner.upgrade().ok_or_else(||ContextReceiverError::Native(
                "original resident receiver enclosing allocation retired".to_owned()).into_callback_failure())?;
            let mut receiver=self.clone();receiver.resident_outward=Some(owner);return Ok(receiver);
        }
        let (dispatch, resident_source) = match &self.receiver {
            RegisteredReceiverBody::Sdk { dispatch, _source, .. } => (dispatch, _source),
            RegisteredReceiverBody::Native(_) => return Ok(self.clone()),
        };
        let mut target_output = MaybeUninit::uninit();
        let mut target_present = false;
        let mut code_output = MaybeUninit::uninit();
        let mut code_present = false;
        let mut code_required = false;
        let failure = unsafe { (dispatch.outward_reference)(dispatch.object.as_ptr(),
            target_output.as_mut_ptr(), &mut target_present,
            code_output.as_mut_ptr(), &mut code_present, &mut code_required) };
        // Locals retire in reverse declaration order; target always precedes code.
        let code = if code_present {
            Some(unsafe { native_application_abi::SharedReference::from_owned(code_output.assume_init()) })
        } else {
            resident_source.clone()
        };
        let target = target_present.then(|| unsafe {
            native_application_abi::SharedReference::from_owned(target_output.assume_init())
        });
        if !failure.is_null() {
            let original = unsafe { CallbackFailure::from_owned_handle(failure) };
            return Err(original);
        }
        if code_required && !code_present {
            // The resident source has actually retired. This is an explicit
            // Native boundary, not an Android Exception or a replacement source.
            let failure = ContextReceiverError::Native(
                "original registered receiver Application source was retired".to_owned())
                .into_callback_failure();
            return Err(failure);
        }
        let mut receiver = self.clone();
        receiver.outward_root = target;
        if let RegisteredReceiverBody::Sdk { _source, .. } = &mut receiver.receiver {
            *_source = code;
        }
        Ok(receiver)
    }
}
