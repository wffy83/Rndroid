// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/widget/Toast.java
// Copyright (C) 2007 The Android Open Source Project

//! Original Toast.makeText's actual constructor chain; no enqueue/show/custom UI
//! implementation is supplied by this constructor-only owner.
#[cfg(native_framework_libcore)]
use crate::native_framework_service_manager;
#[cfg(not(native_framework_libcore))]
use native_framework_service_manager_client as native_framework_service_manager;
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use binder::{SpIBinder, WpIBinder};
use native_application_abi::Reference;
use crate::native_context_impl::NativeApplicationContext;
use native_handler_runtime::{CallbackFailure, Handler, Looper, MessageQueue};
use crate::native_spannable::{TextLease, TextRef};
use native_system_resources_client::Resources;
use crate::native_view::ViewContext;
use crate::native_window_manager_layout_params::WindowAttributes;
use once_cell::sync::OnceCell;
use std::{ffi::c_void, sync::{atomic::Ordering::Relaxed, Arc, Mutex, Weak},
};
mod ids { include!(concat!(env!("OUT_DIR"), "/toast_constructor_resource_ids.rs")); }

// Original Toast.sService only; not NotificationManager.sService or a new broker.
static SERVICE: Mutex<Option<Arc<NotificationService>>> = Mutex::new(None);
struct NotificationService { _binder: SpIBinder,
}
fn notification_service() -> Result<Option<Arc<NotificationService>>, CallbackFailure> {
    if let Some(service) = SERVICE.lock().unwrap().clone() { return Ok(Some(service)); }
    let binder = native_framework_service_manager::get_service("notification")
        .map_err(CallbackFailure::new)?;
    // Original Stub.asInterface(null) is null and does not throw here. The
    // constructor retains the actual service Binder without calling any UI method.
    let service = binder.map(|binder| Arc::new(NotificationService { _binder: binder }));
    let retired = std::mem::replace(&mut *SERVICE.lock().unwrap(), service.clone());
    drop(retired); Ok(service)
}
fn resources(context: &NativeApplicationContext) -> Result<Resources, CallbackFailure> {
    context.context_resources().map_err(|error| error.into_callback_failure())?
        .ok_or_else(native_throwable_sdk::null_pointer_failure)
}
/// The actual incoming Context's existing facet. View is inward: its concrete
/// Activity binding remains weak, while independent API references retain
/// that exact Context through its original owner.
#[derive(Clone)]
enum ContextFacade {
    Native(Arc<NativeApplicationContext>),
    View(Arc<dyn ViewContext>),
}
impl ContextFacade {
    fn resources(&self) -> Result<Resources, CallbackFailure> {
        match self {
            Self::Native(context) => resources(context),
            Self::View(context) => unsafe { context.view_resources() }?
                .ok_or_else(native_throwable_sdk::null_pointer_failure),
        }
    }
    fn package_name(&self) -> Result<String, CallbackFailure> {
        match self {
            Self::Native(context) => Ok(context.package_name()),
            Self::View(context) => context
                .package_name()?
                .map(|name| String::from_utf16_lossy(&name))
                .ok_or_else(native_throwable_sdk::null_pointer_failure),
        }
    }
    fn window_manager(
        &self,
    ) -> Result<Option<crate::native_window_manager_impl::WindowManagerReference>, CallbackFailure> {
        match self {
            Self::Native(context) => context.window_manager().map(Some),
            Self::View(context) => context.window_manager_reference()?.as_ref()
                .map(|reference|unsafe{crate::native_window_manager_impl::WindowManagerReference::from_sdk_reference(reference)})
                .transpose(),
        }
    }
    fn user_id(&self) -> Result<i32, CallbackFailure> {
        match self {
            Self::Native(context) => Ok(context.registration_user_id()),
            Self::View(context) => context.user_id(),
        }
    }
    fn accessibility(
        &self,
        service: Option<&crate::native_accessibility_manager::ServiceReference>,
    ) -> Result<crate::native_accessibility_manager::DirectManager, CallbackFailure> {
        // Original getUserId is the LAST argument expression, before entering
        // the independent AccessibilityManager constructor.
        let user = self.user_id()?;
        match self {
            Self::Native(context) => {
                crate::native_accessibility_manager::new_direct(context.as_ref(), service, user)
                    .map_err(native_binder_failure_sdk::status_to_callback_failure)
            }
            Self::View(context) => {
                let base = context.accessibility_constructor_context()?;
                let constructor = AccessibilityContext {
                    outer: context.as_ref(),
                    base,
                    original: std::cell::RefCell::new(None),
                };
                let manager = crate::native_accessibility_manager::new_direct(&constructor, service, user);
                if let Some(failure) = constructor.original.borrow_mut().take() {
                    return Err(failure);
                }
                manager.map_err(native_binder_failure_sdk::status_to_callback_failure)
            }
        }
    }
}
struct AccessibilityContext<'a> {
    outer: &'a dyn ViewContext,
    base: Arc<dyn native_accessibility_manager_client::ConstructorContext + Send + Sync>,
    original: std::cell::RefCell<Option<CallbackFailure>>,
}
impl AccessibilityContext<'_> {
    fn resources(&self) -> Result<Resources, native_system_resources_client::ResourceReadError> {
        unsafe { self.outer.view_resources() }
            .and_then(|resources| resources.ok_or_else(native_throwable_sdk::null_pointer_failure))
            .map_err(|failure| {
                let original = Some(native_binder_failure_sdk::callback_failure_local_exception(
                    failure.clone(),
                ));
                *self.original.borrow_mut() = Some(failure);
                native_system_resources_client::ResourceReadError {
                    not_found: false,
                    message: "original Toast Context.getResources failed".to_owned(),
                    original,
                }
            })
    }
}
impl crate::native_accessibility_manager::DirectConstructorContext for AccessibilityContext<'_> {
    fn new_main_handler(&self) -> Option<Handler> {
        self.base.new_main_handler()
    }
    fn dimension(&self, id: u32) -> Result<i32, native_system_resources_client::ResourceReadError> {
        self.resources()?.dimension(id)
    }
    fn color(&self, id: u32) -> Result<u32, native_system_resources_client::ResourceReadError> {
        self.resources()?.color_with_theme(id, None)
    }
    fn density(&self) -> Result<f32, native_system_resources_client::ResourceReadError> {
        self.resources()?.density()
    }
}
struct Presenter {
    _resources: Resources,
    _window_manager: Weak<crate::native_window_manager_impl::WindowManagerImpl>,
    _notification: Option<Arc<NotificationService>>,
    _package: String, _context_package: String,
    params: Arc<WindowAttributes>,
    _accessibility: crate::native_accessibility_manager::DirectManager,
    _view: Option<Reference>, _token: Option<SpIBinder>,
}
impl Presenter {
    fn new(context: &ContextFacade, accessibility: Option<&crate::native_accessibility_manager::ServiceReference>,
        notification: Option<Arc<NotificationService>>, package: String,
    ) -> Result<Self, CallbackFailure> {
        let resources = context.resources()?;
        let manager = context.window_manager()?;
        let window_manager = manager
            .as_ref()
            .map_or_else(Weak::new, |manager| Arc::downgrade(&manager.owner()));
        // The local strong lease used by WeakReference construction is no longer
        // resident in Presenter; Context's original cache owns this same manager.
        drop(manager);
        let context_package = context.package_name()?;
        let params = Arc::new(WindowAttributes::default());
        params.height.store(-2, Relaxed); params.width.store(-2, Relaxed);
        params.format.store(-3, Relaxed); params.window_animations.store(ids::ANIMATION_TOAST as i32, Relaxed);
        params.window_type.store(2005, Relaxed); params.fit_insets_ignoring_visibility.store(true, Relaxed);
        *params.title.lock().unwrap() = Some(Arc::from("Toast".to_utf16_vec()));
        params.flags.store(128 | 8 | 16, Relaxed);
        let allow = resources.string_array_classified(ids::CONFIG_TOASTCROSSUSERPACKAGES)
            .map_err(|error| error.into_callback_failure())?;
        if allow.iter().any(|entry| entry.as_deref() == Some(package.as_str())) {
            params.private_flags.store(16, Relaxed);
        }
        // Context.getUserId is read at the original last constructor expression,
        // not process/cross-user singleton selection and not an assumed user zero.
        let accessibility = context.accessibility(accessibility)?;
        Ok(Self { _resources: resources, _window_manager: window_manager, _notification: notification,
            _package: package, _context_package: context_package, params, _accessibility: accessibility,
            _view: None, _token: None,
        })
    }
}
struct TNFields {
    y: i32, gravity: i32,
    _x: i32, _horizontal_margin: f32, _vertical_margin: f32, _duration: i32,
    _view: Option<Reference>, _next_view: Option<Weak<Reference>>, _wm: Option<Reference>,
}
// Original static TN extends ITransientNotification.Stub. The declaration/holder
// exists at construction; its weakly cached native peer is only materialized by
// an actual later asBinder, which the selected makeText constructor never calls.
struct TN {
    _peer: Mutex<Option<WpIBinder>>,
    _presenter: Presenter, _params: Arc<WindowAttributes>,
    _package: String, _token: SpIBinder, _callbacks: Weak<native_array_list_client::ResidentArrayList>,
    handler: OnceCell<Handler>, fields: Mutex<TNFields>,
}
struct TNHandler(Weak<TN>);
impl TN {
    fn new(context: &ContextFacade, package: String, token: SpIBinder,
        callbacks: &Arc<native_array_list_client::ResidentArrayList>, queue: &MessageQueue,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let accessibility = native_framework_service_manager::get_service("accessibility")
            .map_err(CallbackFailure::new)?.map(crate::native_accessibility_manager::service_from_binder).transpose()
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let notification = notification_service()?;
        let presenter = Presenter::new(context, accessibility.as_ref(), notification, package.clone(),
        )?;
        let params = presenter.params.clone();
        let owner = Arc::new(Self { _peer: Mutex::new(None), _presenter: presenter, _params: params,
            _package: package, _token: token, _callbacks: Arc::downgrade(callbacks), handler: OnceCell::new(),
            fields: Mutex::new(TNFields { y: 0, gravity: 0, _x: 0, _horizontal_margin: 0.0,
                _vertical_margin: 0.0, _duration: 0, _view: None, _next_view: None, _wm: None,
            }),
        });
        let body = Arc::new(TNHandler(Arc::downgrade(&owner)));
        let dispatch = native_handler_runtime::message_abi::HandlerDispatchReference {
            context: Arc::as_ptr(&body).cast(), retain: retain_handler, release: release_handler, dispatch: handle_message,
            class_name: b"android.widget.Toast$TN$1".as_ptr(), class_name_length: b"android.widget.Toast$TN$1".len(),
        };
        // This is one original subclass Handler(looper,null), no intermediate
        // Handler identity or extra thread. Its implementation is resident Frame.
        let handler = unsafe { Handler::new_message_on_queue(Some(queue), &dispatch, None) }?;
        owner.handler.set(handler).unwrap_or_else(|_| unreachable!("unpublished TN final Handler"));
        Ok(owner)
    }
}
// API: C:android.os.Handler#<init>(android.os.Looper,android.os.Handler.Callback)
unsafe extern "C" fn retain_handler(data: *const c_void) { Arc::increment_strong_count(data.cast::<TNHandler>()); }
// API: C:android.os.Handler#<init>(android.os.Looper,android.os.Handler.Callback)
unsafe extern "C" fn release_handler(data: *const c_void) { drop(Arc::from_raw(data.cast::<TNHandler>())); }
// API: M:android.os.Handler#handleMessage(android.os.Message)
unsafe extern "C" fn handle_message(data: *const c_void, message: *const c_void) -> *mut c_void {
    let result: Result<(), CallbackFailure> = (|| {
        let _owner = (*data.cast::<TNHandler>()).0.upgrade().ok_or_else(|| unfinished("Toast TN retired Handler receiver"))?;
        match crate::native_message::native_message_scalars(message).what {
            0..=2 => Err(unfinished("Toast TN SHOW/HIDE/CANCEL UI")),
            _ => Ok(()), // Original switch has no default handler/operation.
        }
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Same original Toast allocation retained by the selected Stage field.
pub struct Toast {
    _context: ContextFacade, _token: SpIBinder, _handler: Handler,
    _callbacks: Arc<native_array_list_client::ResidentArrayList>, _tn: Arc<TN>,
    _duration: i32, _text: Option<TextRef>, _next_view: Option<Reference>,
}
impl Toast {
    /// Original resource getText occurs before new Toast/getLooper and all service work.
    /// # Safety
    /// context is the original live Context SDK issuer and stays live through construction.
    pub unsafe fn make_text_resource(context: &Reference, id: u32, duration: i32,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let original = NativeApplicationContext::retain_api_reference(context)?;
        let inward = Arc::new(original.inward_manager_context());
        Self::make_text(ContextFacade::Native(inward), id, duration)
    }
    unsafe fn make_text(
        context: ContextFacade,
        id: u32,
        duration: i32,
    ) -> Result<Arc<Self>, CallbackFailure> {
        let text = context.resources()?.text_sequence(id)?;
        let text = crate::native_spannable::sdk::acquire(text.as_reference())?;
        Self::make_text_value(context, text.clone(), duration)
    }
    unsafe fn make_text_value(
        context: ContextFacade,
        text: TextLease,
        duration: i32,
    ) -> Result<Arc<Self>, CallbackFailure> {
        #[cfg(native_framework_libcore)]
        let token = crate::native_framework_binder::new_plain_token()?;
        #[cfg(not(native_framework_libcore))]
        let token = native_binder_constructor_sdk::new_plain_token()?;
        let queue = Looper::current_queue().ok_or_else(|| {
            native_throwable_sdk::null_pointer_message(Some(
            &"Can't toast on a thread that has not called Looper.prepare()".to_utf16_vec(),
            ))
        })?;
        let handler = Handler::new_on_queue(Some(&queue))?;
        let callbacks = Arc::new(native_array_list_client::ResidentArrayList::new()?);
        let tn = TN::new(&context,
            context.package_name()?, token.clone(), &callbacks, &queue,
        )?;
        let y = context
            .resources()?.dimension(ids::TOAST_Y_OFFSET)
            .map_err(|error| error.into_callback_failure())?;
        tn.fields.lock().unwrap().y = y;
        let gravity = context
            .resources()?.integer(ids::CONFIG_TOASTDEFAULTGRAVITY)
            .map_err(|error| error.into_callback_failure())?;
        tn.fields.lock().unwrap().gravity = gravity;
        let resident = if native_compatibility_client::is_change_enabled(147798919) { Some(text.resident()) }
            else { return Err(unfinished("ToastPresenter getTextToastView for disabled text-toast compatibility change",
            )); };
        Ok(Arc::new(Self { _context: context, _token: token, _handler: handler, _callbacks: callbacks, _tn: tn,
            _duration: duration, _text: resident, _next_view: None,
        }))
    }
}
/// An independent API Toast owns the actual receiver and its exact Context.
/// Resident APP members hold data only; they do not implicitly retain their UI
/// owner. Field order retires the Toast before the captured Context.
struct ToastReference {
    _owner: Arc<Toast>,
    _context_source: Reference,
}
fn reference(owner: Arc<Toast>, supplied: Option<Reference>) -> Result<Reference, CallbackFailure> {
    let context = match supplied {
        Some(context) => context,
        None => match &owner._context {
            ContextFacade::Native(context) => context.native_reference(),
            ContextFacade::View(context) => context.retained_context()?.into_reference(),
        },
    };
    Ok(unsafe { Reference::from_raw_parts( Arc::into_raw(Arc::new(ToastReference {
        _owner: owner, _context_source: context })).cast(), retain, release ) })
}
fn unfinished(path: &'static str) -> CallbackFailure {
    CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::Unsupported,
        format!("NativeBoundary: unimplemented original {path}"),
    ))
}
// API: M:android.widget.Toast#makeText(android.content.Context,int,int)
unsafe extern "C" fn retain(data: *const c_void) {
    Arc::increment_strong_count(data.cast::<ToastReference>());
}
// API: M:android.widget.Toast#makeText(android.content.Context,int,int)
unsafe extern "C" fn release(data: *const c_void) {
    drop(Arc::from_raw(data.cast::<ToastReference>()));
}
// API: M:android.widget.Toast#makeText(android.content.Context,int,int)
unsafe extern "C" fn retain_member(data: *const c_void) { Arc::increment_strong_count(data.cast::<Toast>()); }
// API: M:android.widget.Toast#makeText(android.content.Context,int,int)
unsafe extern "C" fn release_member(data: *const c_void) { drop(Arc::from_raw(data.cast::<Toast>())); }
/// Selected original API constructor; private layout and state remain in Framework.
/// # Safety
/// Supplied Context reference belongs to this Framework product; output is writable.
// API: M:android.widget.Toast#makeText(android.content.Context,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_toast_sdk_make_text_resource(context: *const Reference, id: u32, duration: i32,
    output: *mut Reference,
) -> *mut c_void {
    let result: Result<(), CallbackFailure> = (|| {
        let context = context.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let toast = Toast::make_text_resource(context, id, duration)?;
        output.write(reference(toast, Some(context.clone()))?); Ok(())
    })();
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
/// Same original API invoked with the actual XML constructor Context. The
/// paired result holds the same actual resident data without field metadata.
/// # Safety
/// The caller keeps the same constructor Context/code through all returns.
// API: M:android.widget.Toast#makeText(android.content.Context,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_toast_sdk_make_text_resource_with_context_v2(
    context: *const crate::native_view::object_abi::ConstructorContext,
    id: u32,
    duration: i32,
    output: *mut Reference,
    member: *mut Reference,
) -> *mut c_void {
    let result = (|| {
        let active = crate::native_view::constructor_context::arguments(
            context
                .as_ref()
                .ok_or_else(native_throwable_sdk::null_pointer_failure)?,
        )?;
        let toast =
            Toast::make_text(ContextFacade::View(active.context.clone()), id, duration)?;
        let outward = reference(toast.clone(), None)?;
        let inward = unsafe { Reference::from_raw_parts(
            Arc::into_raw(toast).cast(),
            retain_member,
            release_member,
        ) };
        output.write(outward);
        member.write(inward);
        Ok::<_, CallbackFailure>(())
    })();
    result
        .err()
        .map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}
