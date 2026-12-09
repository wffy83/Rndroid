// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! TextServicesManagerInternal.get's original nullable LocalServices/NOP contract.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_handler_runtime::CallbackFailure;
use native_framework::native_local_services::LocalService;
use native_framework::native_spell_checker_info::SpellCheckerInfo;
use std::{ffi::c_void, sync::Arc};

const NAME: &str = "com.android.server.textservices.TextServicesManagerInternal";

/// The original service lease, or the original NOP branch only on actual absence.
pub struct TextServicesManagerInternal {
    service: Option<LocalService>,
}

// Same services.jar Rust call, transported through the original LocalServices
// Record. This is not a C ABI or an APP-facing general callback bridge.
#[repr(C)]
struct Operations {
    current: unsafe fn(*mut c_void, i32) -> Result<Option<Arc<SpellCheckerInfo>>, CallbackFailure>,
}
// The original onStart anonymous TextServicesManagerInternal allocation captures
// this exact Lifecycle, not merely a substitute root of its mService field.
struct InternalService {
    owner: Arc<crate::textservices::Lifecycle>,
}
pub(super) fn publish(owner: Arc<crate::textservices::Lifecycle>) -> Result<(), CallbackFailure> {
    unsafe fn current(
        context: *mut c_void,
        user: i32,
    ) -> Result<Option<Arc<SpellCheckerInfo>>, CallbackFailure> {
        (&*context.cast::<InternalService>())
            .owner
            .service
            .current_for_user(user)
    }
    static TABLE: Operations = Operations { current };
    if unsafe {
        native_framework::native_local_services::add_service_owned(
            NAME,
            Arc::new(InternalService { owner }),
            (&TABLE as *const Operations).cast(),
        )
    } == 0
    {
        Ok(())
    } else {
        Err(
            native_framework::native_throwable_sdk::illegal_state_message(Some(
                &"Overriding service registration"
                    .to_utf16_vec(),
            )),
        )
    }
}

impl TextServicesManagerInternal {
    /// Queries the real shared LocalServices registry on every original get() call.
    pub fn get() -> Self {
        Self {
            service: LocalService::get(NAME),
        }
    }

    /// Returns the same per-user selected metadata under the actual TSMS monitor.
    /// Only genuine LocalServices absence executes the original NOP result.
    pub fn current_spell_checker_for_user(
        &self,
        user_id: i32,
    ) -> Result<Option<Arc<SpellCheckerInfo>>, CallbackFailure> {
        let Some(service)=self.service.as_ref()else{return Ok(None);};
        unsafe { (service.table::<Operations>().current)(service.context(), user_id) }
    }

    /// IMMS's original package-name read from that same selected metadata result.
    pub fn current_spell_checker_package_name(
        &self,
        user_id: i32,
    ) -> Result<Option<String>, CallbackFailure> {
        Ok(self
            .current_spell_checker_for_user(user_id)?
            .map(|info| info.package_name().to_owned()))
    }
}
