// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original LightsService.onStart ordering and permission-gated ILightsManager read methods.
//! Both endpoints retain the same owner/light instances. No application-session state is
//! implemented here: openSession/closeSession/setLightStates and dump remain unfinished.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use super::{lock, LightsService};
use binder::binder_impl::{Binder, BorrowedParcel, InterfaceClass, Remotable, TransactionCode};
use binder::{Interface, Status, StatusCode};
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_framework_binder_dispatch_client::{Endpoint, Transaction};
use native_framework::native_handler_runtime::MessageQueue;
use crate::native_system_service::SystemService;
use std::sync::{Arc, Once};
use native_framework::native_lights_manager_client::{Light, LightsResult, LocalLights, StatusRef, DESCRIPTOR};

pub struct LightsLifecycle {
    owner: Arc<LightsService>,
    binder: Binder<LightsBinder>,
}
impl LightsLifecycle {
    pub fn new(context: NativeApplicationContext, queue: &MessageQueue) -> super::Result<Self> {
        let owner = LightsService::new(queue)?;
        // Java constructs mManagerService after populateAvailableLights returns.
        let service = Arc::new(ManagerService { context, owner: owner.clone() });
        let binder = Binder::new(LightsBinder { service: service.clone() });
        // queryLocalInterface must reach the same service/permission/monitor without an
        // artificial Binder transaction or changed identity in system_server.
        unsafe extern "C" fn release(pointer: *mut std::ffi::c_void) {
            drop(Arc::from_raw(pointer.cast::<ManagerService>()));
        }
        unsafe extern "C" fn get_lights(pointer: *mut std::ffi::c_void, complete: LightsResult,
            output: *mut std::ffi::c_void) {
            match (*pointer.cast::<ManagerService>()).get_lights() {
                Ok(lights) => {
                    let views: Vec<_> = lights.iter().map(|light| Light::view(Some(light))).collect();
                    complete(output, StatusRef::OK, true, views.as_ptr(), views.len());
                },
                Err(error) => complete(output, StatusRef::borrow(&error), false, std::ptr::null(), 0),
            }
        }
        static TABLE: LocalLights = LocalLights { get_lights };
        assert!(unsafe { native_framework::native_framework_binder_client::attach_interface(&binder.as_binder(), DESCRIPTOR,
            Arc::into_raw(service).cast_mut().cast(), (&TABLE as *const LocalLights).cast(), release) });
        Ok(Self { owner, binder })
    }
}
impl SystemService for LightsLifecycle {
    fn name(&self) -> &'static str { "com.android.server.lights.LightsService" }
    fn on_start(&self) -> Result<(), String> {
        // A later Binder-publication failure does not roll back the original LocalService.
        self.owner.publish_local().map_err(|error| error.to_string())?;
        native_framework::native_framework_service_manager::add_service("lights", self.binder.as_binder())
            .map_err(|error| error.to_string())
    }
}
struct ManagerService { context: NativeApplicationContext, owner: Arc<LightsService> }
impl ManagerService {
    fn get_lights(&self) -> binder::Result<Vec<Light>> {
        self.context.enforce_calling_or_self_permission("android.permission.CONTROL_DEVICE_LIGHTS",
            Some("getLights requires CONTROL_DEVICE_LIGHTS_PERMISSION"))?;
        let _guard = self.owner.monitor.enter();
        Ok(self.owner.by_id.values().filter(|light| !(0..8).contains(&light.hw.r#type.0))
            .map(|light| Light { id: light.hw.id, name: Some("Light".to_utf16_vec()),
                ordinal: light.hw.ordinal, kind: i32::from(light.hw.r#type.0), capabilities: 0 }).collect())
    }
}
struct LightsBinder { service: Arc<ManagerService> }
fn endpoint(code: TransactionCode) -> Option<Endpoint> {
    let (method_name, trace_name) = match code {
        1 => ("getLights", "AIDL::java::ILightsManager::getLights::server"),
        2 => ("getLightState", "AIDL::java::ILightsManager::getLightState::server"),
        _ => return None,
    };
    Some(Endpoint { binder_class: "com.android.server.lights.LightsService$LightsManagerBinderService",
        method_name, transaction_code: code as i32, trace_name: Some(trace_name) })
}
extern "C" fn before_header(code: u32, _input: *const std::ffi::c_void,
    _output: *mut std::ffi::c_void, flags: u32, _context: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
    endpoint(code).map_or(std::ptr::null_mut(), |entry|
        native_framework::native_framework_binder_dispatch_client::preopen(entry, flags))
}
impl Remotable for LightsBinder {
    fn get_descriptor() -> &'static str { "android.hardware.lights.ILightsManager" }
    fn get_class() -> InterfaceClass {
        static INIT: Once = Once::new();
        static mut CLASS: Option<InterfaceClass> = None;
        INIT.call_once(|| unsafe {
            let class = InterfaceClass::new::<Binder<Self>>();
            native_framework::native_framework_binder_dispatch_client::install_header_hooks(class, before_header);
            CLASS = Some(class);
        });
        // INIT synchronizes the one process-local class initialization.
        unsafe { CLASS.expect("Lights Binder class initialized") }
    }
    fn on_dump(&self, _file: &std::fs::File, _args: &[&std::ffi::CStr]) -> Result<(), StatusCode> {
        Err(StatusCode::UNKNOWN_TRANSACTION)
    }
    fn on_transact(&self, code: TransactionCode, data: &BorrowedParcel<'_>,
        reply: &mut BorrowedParcel<'_>) -> Result<(), StatusCode> {
        let Some(entry) = endpoint(code) else {
            // These are known API-34 void transactions, not unknown Binder extensions.
            // The original proxy can ignore transact=false and accept an empty reply;
            // never let an unimplemented session operation appear to have succeeded.
            return if (3..=5).contains(&code) {
                reply.write(&Status::new_exception_str(binder::ExceptionCode::UNSUPPORTED_OPERATION,
                    Some("Native Lights session operations are not implemented")))
            } else { Err(StatusCode::UNKNOWN_TRANSACTION) };
        };
        let mut dispatch = Transaction::enter(entry)?;
        let result = (|| {
            let id = if code == 2 {
                let decoded = (|| {
                    let id: i32 = data.read()?;
                    if data.get_data_position() != data.get_data_size() { return Err(StatusCode::BAD_VALUE); }
                    Ok(id)
                })();
                match decoded { Ok(id) => id,
                    Err(error) => return dispatch.recover_parcel_decode_failure(error, reply) }
            } else { 0 };
            // Original methods do NOT clear Binder identity. Release the owner monitor before
            // generated reply serialization, preserving the permission/lock/call boundary.
            if code == 1 {
                let lights = match self.service.get_lights() {
                    Ok(lights) => lights,
                    Err(error) => return dispatch.recover_service_failure(&error, reply),
                };
                reply.write(&Status::ok())?;
                reply.write(&(lights.len() as i32))?;
                for light in lights {
                    reply.write(&1i32)?; // Typed-list element present.
                    reply.write(&light.id)?;
                    reply.write("Light")?;
                    reply.write(&light.ordinal)?;
                    reply.write(&light.kind)?;
                    reply.write(&light.capabilities)?;
                }
                Ok(())
            } else {
                if let Err(error) = self.service.context.enforce_calling_or_self_permission(
                    "android.permission.CONTROL_DEVICE_LIGHTS",
                    Some("getLightState(@TestApi) requires CONTROL_DEVICE_LIGHTS permission")) {
                    return dispatch.recover_service_failure(&error, reply);
                }
                let result = {
                    let _guard = self.service.owner.monitor.enter();
                    self.service.owner.by_id.get(&id).filter(|light| !(0..8).contains(&light.hw.r#type.0))
                        .map(|light| lock(&light.state).color)
                        .ok_or_else(|| Status::new_exception_str(binder::ExceptionCode::ILLEGAL_ARGUMENT,
                            Some(format!("Invalid light: {id}"))))
                };
                match result {
                    Err(error) => dispatch.recover_service_failure(&error, reply),
                    Ok(color) => {
                        reply.write(&Status::ok())?;
                        reply.write(&1i32)?;
                        reply.write(&color)?;
                        reply.write(&0i32) // LightState(color) player ID.
                    }
                }
            }
        })();
        dispatch.finish(data, reply);
        result
    }
}
