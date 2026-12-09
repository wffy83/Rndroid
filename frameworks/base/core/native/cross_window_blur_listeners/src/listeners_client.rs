// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Pure API SDK; sInstance/sLock/listeners/enabled remain in Framework.
#[path="abi.rs"]mod abi;
pub use abi::{Listener,ListenerIdentity};
use native_application_abi::Reference;
use native_handler_runtime::{CallbackFailure, ContextMainExecutor};
use native_view_client::MainValueFactory;
use std::{ffi::c_void, mem::MaybeUninit, rc::Rc};
impl ListenerIdentity{
    /// Original default Object.hashCode/identity of this same Consumer.
    pub fn of_local<T: ?Sized>(original: &Rc<T>) -> Self {
        let identity = Rc::as_ptr(original).cast::<()>().addr() as u64;
        Self{identity,hash:identity as u32 as i32}
    }
}
impl Listener{
    /// Retains the original Consumer and registration data through queued calls
    /// on their Application Looper, including calls accepted before removal.
    pub fn local<T, F>(factory: MainValueFactory, consumer: Rc<T>, callback: F) -> Result<Self, CallbackFailure>
    where T: 'static, F: Fn(&T, bool) -> Result<(), CallbackFailure> + 'static {
        // API: M:android.view.CrossWindowBlurListeners#addListener(java.util.concurrent.Executor,java.util.function.Consumer<java.lang.Boolean>)
        unsafe extern "C" fn invoke<T, F>(value: *const Reference, enabled: bool) -> *mut c_void
        where T: 'static, F: Fn(&T, bool) -> Result<(), CallbackFailure> + 'static {
            // The owner borrows exactly the tuple issued by this constructor
            // after checking its Looper. The registration holds it to return.
            let (consumer, callback) = unsafe { &*(*value).as_ptr().cast::<(Rc<T>, F)>() };
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback(consumer, enabled)))
                .unwrap_or_else(|_| Err(CallbackFailure::new(std::io::Error::other("CrossWindowBlur listener panicked"))))
                .err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }

        let key = ListenerIdentity::of_local(&consumer);
        let value = factory.create_typed(Rc::new((consumer, callback)))?.into_field_value();
        Ok(Self { value, key, invoke: invoke::<T, F> })
    }
}
/// SDK lease of the ONE original Framework CrossWindowBlurListeners singleton.
pub struct CrossWindowBlurListeners(Reference);
impl CrossWindowBlurListeners{
    /// Returns the original singleton; initialization stays in its Frame owner.
    pub fn get_instance()->Result<Self,CallbackFailure>{
        extern "C"{fn native_cross_window_blur_sdk_instance(out:*mut Reference)->*mut c_void;}
        let mut output=MaybeUninit::uninit();unsafe{checked(native_cross_window_blur_sdk_instance(output.as_mut_ptr()))?;Ok(Self(output.assume_init()))}
    }
    /// Registers the same Consumer on its actual Context HandlerExecutor.
    /// The original registry and already queued actions own the supplied data.
    pub fn add_listener(&self,executor:Option<&ContextMainExecutor>,listener:Option<&Listener>)->Result<(),CallbackFailure>{
        extern "C"{fn native_cross_window_blur_sdk_add(value:*const Reference,executor:*const ContextMainExecutor,listener:*const Listener)->*mut c_void;}
        unsafe{checked(native_cross_window_blur_sdk_add(&self.0,executor.map_or(std::ptr::null(),|value|value),listener.map_or(std::ptr::null(),|value|value)))}
    }
    /// Removes this same original Consumer by its canonical identity.
    pub fn remove_listener(&self,listener:Option<&ListenerIdentity>)->Result<(),CallbackFailure>{
        extern "C"{fn native_cross_window_blur_sdk_remove(value:*const Reference,listener:*const ListenerIdentity)->*mut c_void;}
        unsafe{checked(native_cross_window_blur_sdk_remove(&self.0,listener.map_or(std::ptr::null(),|value|value)))}
    }
}
fn checked(failure:*mut c_void)->Result<(),CallbackFailure>{if failure.is_null(){Ok(())}else{Err(unsafe{CallbackFailure::from_owned_handle(failure)})}}
