// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/view/SurfaceControl.java
// Copyright (C) 2013 The Android Open Source Project

//! Same allocating SurfaceControl/Transaction references for original APP API calls.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use crate::native_surface_control_client::{SurfaceControl, Transaction};
use native_application_abi::Reference;
use native_handler_runtime::CallbackFailure;
use std::{ffi::c_void, sync::{Arc, Mutex}};

/// Original static token getter from the same libgui process state.
/// # Safety
/// The returned nonnull Binder transfers one strong native lease.
// API: M:android.view.SurfaceControl.Transaction#getDefaultApplyToken()
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_default_apply_token()
    -> *mut binder::unstable_api::AIBinder {
    use binder::unstable_api::AsNative;
    let Some(mut token) = Transaction::default_apply_token() else { return std::ptr::null_mut(); };
    let pointer = token.as_native_mut();
    std::mem::forget(token);
    pointer
}

/// Same original Java-equivalent Transaction wrapper and mature libgui allocation.
pub struct TransactionObject(Mutex<Transaction>);
impl TransactionObject {
    /// Same allocating Transaction wrapper's exclusive native borrow. Internal
    /// BLAST/Parcel/commit callers operate this object rather than copying a peer.
    pub fn with_transaction<T>(&self, operation: impl FnOnce(&mut Transaction) -> T) -> T {
        operation(&mut self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }
    /// Adopt the one newly allocated Transaction, including its wrapper reparent state.
    pub fn new(transaction: Transaction) -> Arc<Self> { Arc::new(Self(Mutex::new(transaction))) }
    /// Original opaque API identity, retained rather than copied by APP consumers.
    pub fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain_transaction, release_transaction, native_application_abi::ReferenceClass::SURFACE_TRANSACTION) }
    }
    /// Same allocating issuer check used by callbacks and SDK operations.
    /// # Safety
    /// The reference is live throughout this synchronous retain.
    pub unsafe fn from_borrowed_reference(value: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        check(value, native_application_abi::ReferenceClass::SURFACE_TRANSACTION)?;
        retain_transaction(value.as_ptr());
        Ok(Arc::from_raw(value.as_ptr().cast()))
    }
}
impl SurfaceControl {
    /// Same SurfaceControl wrapper; no native reference copy/new leash is allocated.
    pub fn as_reference(self: &Arc<Self>) -> Reference {
        unsafe { Reference::from_class_parts(Arc::into_raw(self.clone()).cast(), retain_surface, release_surface, native_application_abi::ReferenceClass::SURFACE_CONTROL) }
    }
    /// Actual issuing Frame owner validates before reading an opaque SurfaceControl.
    /// # Safety
    /// The reference remains live until the synchronous retain completes.
    pub unsafe fn from_borrowed_reference(value: &Reference) -> Result<Arc<Self>, CallbackFailure> {
        check(value, native_application_abi::ReferenceClass::SURFACE_CONTROL)?;
        retain_surface(value.as_ptr());
        Ok(Arc::from_raw(value.as_ptr().cast()))
    }
}
fn check(value: &Reference, class: native_application_abi::ReferenceClass) -> Result<(), CallbackFailure> {
    if !value.has_class(class) {
        Err(CallbackFailure::new(std::io::Error::new(std::io::ErrorKind::InvalidData,
            "SurfaceControl API reference has an unpaired allocating issuer")))
    } else { Ok(()) }
}
fn complete(result: Result<(), CallbackFailure>) -> *mut c_void {
    result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
}

/// # Safety
/// The raw Parcel remains borrowed through reading and the output is writable.
// API: F:android.view.SurfaceControl.Transaction#CREATOR
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_transaction_read(parcel: *const c_void,
    output: *mut Reference) -> *mut c_void {
    complete((|| {
        let parcel = binder::binder_impl::BorrowedParcel::from_raw(parcel.cast_mut().cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        let transaction = Transaction::from_parcel(&parcel)?;
        output.write(TransactionObject::new(transaction).as_reference());
        Ok(())
    })())
}

/// # Safety
/// The caller lends this live transaction and a writable Parcel for the synchronous write.
// API: M:android.view.SurfaceControl.Transaction#writeToParcel(android.os.Parcel,int)
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_transaction_write(value: *const Reference,
    parcel: *mut c_void, flags: i32) -> *mut c_void {
    complete((|| {
        let mut parcel = binder::binder_impl::BorrowedParcel::from_raw(parcel.cast())
            .ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        transaction(value)?.with_transaction(|transaction| transaction.write_to_parcel(&mut parcel, flags))
    })())
}

/// Exact immediate original Builder API chain; no second APP-owned SurfaceControl or handle.
/// # Safety
/// Live issued session/optional parent and borrowed text spans outlive synchronous return.
// API: C:android.view.SurfaceControl.Builder#<init>(android.view.SurfaceSession), M:android.view.SurfaceControl.Builder#setParent(android.view.SurfaceControl), M:android.view.SurfaceControl.Builder#setColorLayer(), M:android.view.SurfaceControl.Builder#setName(String), M:android.view.SurfaceControl.Builder#setCallsite(String), M:android.view.SurfaceControl.Builder#build()
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_color_layer(session: *const Reference,
    parent: *const Reference, name: *const u8, length: usize, callsite: *const u8,
    callsite_length: usize, output: *mut Reference) -> *mut c_void {
    complete(build_named_layer(session, parent, name, length, callsite, callsite_length, output, false))
}
const _: native_surface_control_sdk::ColorLayerConstructor = native_surface_control_sdk_color_layer;

/// # Safety
/// Same borrowed Builder/session/parent sources stay live to the synchronous return.
// API: C:android.view.SurfaceControl.Builder#<init>(android.view.SurfaceSession), M:android.view.SurfaceControl.Builder#setParent(android.view.SurfaceControl), M:android.view.SurfaceControl.Builder#setEffectLayer(), M:android.view.SurfaceControl.Builder#setName(String), M:android.view.SurfaceControl.Builder#setCallsite(String), M:android.view.SurfaceControl.Builder#build()
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_effect_layer(session: *const Reference,
    parent: *const Reference, name: *const u8, length: usize, callsite: *const u8,
    callsite_length: usize, output: *mut Reference) -> *mut c_void {
    complete(build_named_layer(session, parent, name, length, callsite, callsite_length, output, true))
}

/// # Safety
/// The original parent, borrowed UTF-16 name and writable output stay live through build.
// API: C:android.view.SurfaceControl.Builder#<init>(), M:android.view.SurfaceControl.Builder#setParent(android.view.SurfaceControl), M:android.view.SurfaceControl.Builder#setContainerLayer(), M:android.view.SurfaceControl.Builder#setHidden(boolean), M:android.view.SurfaceControl.Builder#setName(String), M:android.view.SurfaceControl.Builder#build()
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_visible_container_layer(
    parent: *const Reference, name: *const u16, length: usize, output: *mut Reference,
) -> *mut c_void {
    complete((|| {
        let parent = surface(parent)?;
        let title = if length == 0 { &[] } else { std::slice::from_raw_parts(name, length) };
        let mut builder = crate::native_surface_control_client::SurfaceControlBuilder::new_without_session();
        let layer = builder.set_name_utf16(title).set_container_layer()
            .set_hidden(false).set_parent(parent).build()
            .map_err(crate::native_surface_control_client::SurfaceCreateError::into_callback_failure)?;
        output.write(layer.as_reference());
        Ok(())
    })())
}

unsafe fn build_named_layer(session: *const Reference, parent: *const Reference, name: *const u8,
    length: usize, callsite: *const u8, callsite_length: usize, output: *mut Reference, effect: bool)
    -> Result<(), CallbackFailure> {
        let session = crate::native_surface_session_client::SurfaceSession::from_borrowed_reference(
            session.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let mut builder = crate::native_surface_control_client::SurfaceControlBuilder::new(&session).map_err(crate::native_surface_control_client::SurfaceCreateError::into_callback_failure)?;
        let parent = parent.as_ref().map(|parent| SurfaceControl::from_borrowed_reference(parent)).transpose()?;
        builder.set_parent_nullable(parent);
        if effect {
            builder.set_effect_layer();
        } else {
            builder.set_color_layer();
        }
        let name = std::str::from_utf8(std::slice::from_raw_parts(name, length)).map_err(CallbackFailure::new)?;
        builder.set_name(name);
        let callsite = std::str::from_utf8(std::slice::from_raw_parts(callsite, callsite_length)).map_err(CallbackFailure::new)?;
        builder.set_callsite(callsite);
        output.write(builder.build().map_err(crate::native_surface_control_client::SurfaceCreateError::into_callback_failure)?.as_reference());
        Ok(())
}

/// # Safety
/// The session, screenshot source, parent and start transaction are live
/// issuing references. Outputs are writable for this synchronous capture.
// API: M:android.window.ScreenCapture#captureLayers(android.window.ScreenCapture.LayerCaptureArgs), M:com.android.internal.policy.TransitionAnimation#configureScreenshotLayer(android.view.SurfaceControl.Transaction,android.view.SurfaceControl,android.window.ScreenCapture.ScreenshotHardwareBuffer), M:com.android.internal.policy.TransitionAnimation#getBorderLuma(android.hardware.HardwareBuffer,android.graphics.ColorSpace)
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_capture_rotation_layer(
    session: *const Reference, source: *const Reference, parent: *const Reference,
    start: *const Reference, width: i32, height: i32, out: *mut Reference,
    luma: *mut f32, present: *mut bool) -> *mut c_void {
    complete((|| {
        let session = crate::native_surface_session_client::SurfaceSession::from_borrowed_reference(
            session.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)?;
        let source = surface(source)?;
        let parent = surface(parent)?;
        let start = transaction(start)?;
        let crop = crate::native_rect::Rect { left: 0, top: 0, right: width, bottom: height };
        present.write(false);
        let Some(capture) = crate::native_surface_control_client::capture_layers::capture_transition_snapshot(&source, crop, true)?
        else { return Ok(()); };
        let result = (|| {
            let mut builder = crate::native_surface_control_client::SurfaceControlBuilder::new(&session)
                .map_err(crate::native_surface_control_client::SurfaceCreateError::into_callback_failure)?;
            let snapshot = builder.set_parent(parent).set_name("RotationLayer")
                .set_callsite("ShellRotationAnimation").set_blast_layer().set_opaque(true)
                .build().map_err(crate::native_surface_control_client::SurfaceCreateError::into_callback_failure)?;
            start.with_transaction(|transaction| {
                transaction.set_secure(&snapshot, capture.contains_secure_layers())?;
                capture.configure_screenshot_layer(transaction, &snapshot)?;
                transaction.show(&snapshot)?;
                Ok::<(), CallbackFailure>(())
            })?;
            luma.write(capture.border_luma()?);
            out.write(snapshot.as_reference());
            present.write(true);
            Ok(())
        })();
        capture.buffer.close();
        result
    })())
}

/// # Safety
/// Live issuing references remain borrowed through the synchronous same-owner mutation.
// API: M:android.view.SurfaceControl.Transaction#setLayer(android.view.SurfaceControl,int)
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_transaction_layer(value: *const Reference,
    control: *const Reference, layer: i32) -> *mut c_void {
    complete((|| { let transaction = transaction(value)?; let control = surface(control)?;
        transaction.with_transaction(|transaction| transaction.set_layer(&control, layer).map(|_| ())) })())
}
/// # Safety
/// Live issuing references remain borrowed through reparent and wrapper release.
// API: M:android.view.SurfaceControl.Transaction#remove(android.view.SurfaceControl)
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_transaction_remove(value: *const Reference,
    control: *const Reference) -> *mut c_void {
    complete((|| { let transaction = transaction(value)?; let control = surface(control)?;
        transaction.with_transaction(|transaction| transaction.remove(&control).map(|_| ())) })())
}
/// # Safety
/// Live issuing references and the selected scalar color remain valid through mutation.
// API: M:android.view.SurfaceControl.Transaction#setColor(android.view.SurfaceControl,float[])
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_transaction_color(value: *const Reference,
    control: *const Reference, red: f32, green: f32, blue: f32) -> *mut c_void {
    complete((|| { let transaction = transaction(value)?; let control = surface(control)?;
        transaction.with_transaction(|transaction| transaction.set_color(&control, [red, green, blue]).map(|_| ())) })())
}

// API: M:android.view.SurfaceControl#setUnreleasedWarningCallSite(String)
/// Same allocating SurfaceControl and its original CloseGuard, after isValid.
/// # Safety
/// value and non-null UTF-8 callsite units remain live through synchronous return.
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_unreleased_callsite(value: *const Reference,
    text: *const u8, length: usize) -> *mut c_void {
    complete((|| {
        let value = value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
        if text.is_null() { return Err(native_throwable_sdk::null_pointer_failure()); }
        let text = std::str::from_utf8(std::slice::from_raw_parts(text, length)).map_err(CallbackFailure::new)?;
        SurfaceControl::from_borrowed_reference(value)?.set_unreleased_warning_call_site(text)
    })())
}
// API: C:android.view.SurfaceControl.Transaction#<init>()
unsafe extern "C" fn retain_transaction(value: *const c_void) { Arc::increment_strong_count(value.cast::<TransactionObject>()); }
// API: C:android.view.SurfaceControl.Transaction#<init>()
unsafe extern "C" fn release_transaction(value: *const c_void) { drop(Arc::from_raw(value.cast::<TransactionObject>())); }
// API: M:android.view.SurfaceControl#isValid()
/// Original same-wrapper mNativeObject test, without checkNotReleased.
/// # Safety
/// value is live and output is a writable Boolean through synchronous return.
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_is_valid(value: *const Reference,
    output: *mut bool) -> *mut c_void {
    complete((|| { output.write(surface(value)?.is_valid()); Ok(()) })())
}
// API: M:android.view.SurfaceControl.Transaction#setMatrix(android.view.SurfaceControl,float,float,float,float)
/// Original scalar matrix API; no APP native handle or transaction authority.
/// # Safety
/// Both present issuing references remain live through synchronous return.
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_transaction_matrix(value: *const Reference,
    control: *const Reference, dsdx: f32, dtdx: f32, dtdy: f32, dsdy: f32) -> *mut c_void {
    complete((|| { let transaction = transaction(value)?; let control = surface(control)?;
        transaction.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .set_matrix(&control, dsdx, dtdx, dtdy, dsdy)?; Ok(()) })())
}
// API: M:android.view.SurfaceControl.Transaction#setWindowCrop(android.view.SurfaceControl,android.graphics.Rect)
/// Original deprecated nullable Rect crop overload, including target check.
/// # Safety
/// References are live; a nonnull crop spans four borrowed coordinates.
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_transaction_window_crop(value: *const Reference,
    control: *const Reference, crop: *const i32) -> *mut c_void {
    complete((|| { let transaction = transaction(value)?; let control = surface(control)?;
        let crop = if crop.is_null() { None } else {
            Some(crate::native_rect::Rect { left: *crop, top: *crop.add(1), right: *crop.add(2), bottom: *crop.add(3) })
        };
        transaction.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
            .set_window_crop_rect(&control, crop)?; Ok(()) })())
}
// API: M:android.view.SurfaceControl#release()
unsafe extern "C" fn retain_surface(value: *const c_void) { Arc::increment_strong_count(value.cast::<SurfaceControl>()); }
// API: M:android.view.SurfaceControl#release()
unsafe extern "C" fn release_surface(value: *const c_void) { drop(Arc::from_raw(value.cast::<SurfaceControl>())); }
unsafe fn transaction(value: *const Reference) -> Result<Arc<TransactionObject>, CallbackFailure> {
    TransactionObject::from_borrowed_reference(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
}
unsafe fn surface(value: *const Reference) -> Result<Arc<SurfaceControl>, CallbackFailure> {
    SurfaceControl::from_borrowed_reference(value.as_ref().ok_or_else(native_throwable_sdk::null_pointer_failure)?)
}
// API: C:android.view.SurfaceControl.Transaction#<init>()
#[no_mangle]
/// Original SurfaceControl or Transaction API operation.
/// # Safety
/// Input references remain live and present output slots are writable. A text receiver, when supplied, is non-unwinding and reads its synchronous borrowed UTF16 span before returning.
pub unsafe extern "C" fn native_surface_control_sdk_transaction_new(output: *mut Reference) -> *mut c_void {
    output.write(TransactionObject::new(Transaction::new()).as_reference());
    std::ptr::null_mut()
}
// API: M:android.view.SurfaceControl.Transaction#close()
#[no_mangle]
/// Original SurfaceControl or Transaction API operation.
/// # Safety
/// Input references remain live and present output slots are writable. A text receiver, when supplied, is non-unwinding and reads its synchronous borrowed UTF16 span before returning.
pub unsafe extern "C" fn native_surface_control_sdk_transaction_close(value: *const Reference) -> *mut c_void {
    complete((|| { transaction(value)?.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).close(); Ok(()) })())
}
// API: M:android.view.SurfaceControl.Transaction#apply()
#[no_mangle]
/// Original SurfaceControl or Transaction API operation.
/// # Safety
/// Input references remain live and present output slots are writable. A text receiver, when supplied, is non-unwinding and reads its synchronous borrowed UTF16 span before returning.
pub unsafe extern "C" fn native_surface_control_sdk_transaction_apply(value: *const Reference) -> *mut c_void {
    complete((|| { transaction(value)?.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).apply(); Ok(()) })())
}
// API: M:android.view.SurfaceControl.Transaction#show(android.view.SurfaceControl)
#[no_mangle]
/// Original SurfaceControl or Transaction API operation.
/// # Safety
/// Input references remain live and present output slots are writable. A text receiver, when supplied, is non-unwinding and reads its synchronous borrowed UTF16 span before returning.
pub unsafe extern "C" fn native_surface_control_sdk_transaction_show(value: *const Reference, control: *const Reference) -> *mut c_void {
    complete((|| { let transaction = transaction(value)?; let control = surface(control)?;
        transaction.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).show(&control)?; Ok(()) })())
}
// API: M:android.view.SurfaceControl.Transaction#hide(android.view.SurfaceControl)
#[no_mangle]
/// Original SurfaceControl or Transaction API operation.
/// # Safety
/// Input references remain live and present output slots are writable. A text receiver, when supplied, is non-unwinding and reads its synchronous borrowed UTF16 span before returning.
pub unsafe extern "C" fn native_surface_control_sdk_transaction_hide(value: *const Reference, control: *const Reference) -> *mut c_void {
    complete((|| { let transaction = transaction(value)?; let control = surface(control)?;
        transaction.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).hide(&control)?; Ok(()) })())
}
// API: M:android.view.SurfaceControl.Transaction#setPosition(android.view.SurfaceControl,float,float)
#[no_mangle]
/// Original SurfaceControl or Transaction API operation.
/// # Safety
/// Input references remain live and present output slots are writable. A text receiver, when supplied, is non-unwinding and reads its synchronous borrowed UTF16 span before returning.
pub unsafe extern "C" fn native_surface_control_sdk_transaction_position(value: *const Reference, control: *const Reference, x: f32, y: f32) -> *mut c_void {
    complete((|| { let transaction = transaction(value)?; let control = surface(control)?;
        transaction.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_position(&control, x, y)?; Ok(()) })())
}
/// Original integer setWindowCrop, not the nullable Rect overload.
/// # Safety
/// Both same-owner references are live throughout this synchronous call.
// API: M:android.view.SurfaceControl.Transaction#setWindowCrop(android.view.SurfaceControl,int,int)
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_transaction_window_crop_size(
    value: *const Reference, control: *const Reference, width: i32, height: i32) -> *mut c_void {
    complete((|| { let transaction = transaction(value)?; let control = surface(control)?;
        transaction.with_transaction(|transaction| transaction.set_window_crop(&control,
            width, height).map(|_| ())) })())
}
/// Original setCornerRadius, preserving negative reset values and its same native owner.
/// # Safety
/// Both same-owner references are live throughout this synchronous call.
// API: M:android.view.SurfaceControl.Transaction#setCornerRadius(android.view.SurfaceControl,float)
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_transaction_corner_radius(
    value: *const Reference, control: *const Reference, radius: f32) -> *mut c_void {
    complete((|| { let transaction = transaction(value)?; let control = surface(control)?;
        transaction.with_transaction(|transaction| transaction.set_corner_radius(&control,
            radius).map(|_| ())) })())
}
/// # Safety
/// The transaction is a live reference from the Framework Transaction owner.
// API: M:android.view.SurfaceControl.Transaction#setFrameTimelineVsync(long)
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_transaction_frame_timeline(
    value: *const Reference, vsync: i64) -> *mut c_void {
    complete(transaction(value).map(|transaction| transaction.with_transaction(|transaction| {
        transaction.set_frame_timeline_vsync(vsync);
    })))
}
// API: M:android.view.SurfaceControl.Transaction#setAlpha(android.view.SurfaceControl,float)
#[no_mangle]
/// Original SurfaceControl or Transaction API operation.
/// # Safety
/// Input references remain live and present output slots are writable. A text receiver, when supplied, is non-unwinding and reads its synchronous borrowed UTF16 span before returning.
pub unsafe extern "C" fn native_surface_control_sdk_transaction_alpha(value: *const Reference, control: *const Reference, alpha: f32) -> *mut c_void {
    complete((|| { let transaction = transaction(value)?; let control = surface(control)?;
        transaction.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner).set_alpha(&control, alpha)?; Ok(()) })())
}
// API: M:android.view.SurfaceControl#release()
#[no_mangle]
/// Original SurfaceControl or Transaction API operation.
/// # Safety
/// Input references remain live and present output slots are writable. A text receiver, when supplied, is non-unwinding and reads its synchronous borrowed UTF16 span before returning.
pub unsafe extern "C" fn native_surface_control_sdk_release(value: *const Reference) -> *mut c_void { complete(surface(value).and_then(|value| value.release())) }
// API: M:android.view.SurfaceControl#isSameSurface(android.view.SurfaceControl)
#[no_mangle]
/// Original SurfaceControl or Transaction API operation.
/// # Safety
/// Input references remain live and present output slots are writable. A text receiver, when supplied, is non-unwinding and reads its synchronous borrowed UTF16 span before returning.
pub unsafe extern "C" fn native_surface_control_sdk_same_surface(first: *const Reference, second: *const Reference, output: *mut bool) -> *mut c_void {
    complete((|| { let first = surface(first)?; let second = surface(second)?; output.write(first.is_same_surface(&second)); Ok(()) })())
}
// API: M:java.lang.Object#toString()
#[no_mangle]
/// Original SurfaceControl or Transaction API operation.
/// # Safety
/// Input references remain live and present output slots are writable. A text receiver, when supplied, is non-unwinding and reads its synchronous borrowed UTF16 span before returning.
pub unsafe extern "C" fn native_surface_control_sdk_string(value: *const Reference,
    receive: unsafe extern "C" fn(*mut c_void, *const u16, usize), output: *mut c_void) -> *mut c_void {
    complete((|| { let value = surface(value)?;
        let mut text: Vec<u16> = "Surface(name=".to_utf16_vec();
        let name = value.name.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
        text.extend(name.as_deref().unwrap_or(&"null".to_utf16_vec()));
        text.extend(format!(")/@0x{:x}", value.identity_hash_code() as u32).encode_utf16());
        receive(output, text.as_ptr(), text.len()); Ok(()) })())
}

/// Original Transaction.clear.
/// # Safety
/// The transaction is a live issuing-owner reference.
// API: M:android.view.SurfaceControl.Transaction#clear()
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_transaction_clear(
    value: *const Reference,
) -> *mut c_void {
    complete(transaction(value).map(|transaction| transaction.with_transaction(Transaction::clear)))
}

/// Original merge, including the self-merge branch.
/// # Safety
/// Both transaction references remain valid over the same-owner operation.
// API: M:android.view.SurfaceControl.Transaction#merge(android.view.SurfaceControl.Transaction)
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_transaction_merge(
    value: *const Reference, other: *const Reference,
) -> *mut c_void {
    complete((|| {
        let receiver = transaction(value)?;
        let donor = transaction(other)?;
        if Arc::ptr_eq(&receiver, &donor) {
            return Ok(());
        }
        // Cross-APP work can hold both references; use one consistent lock order.
        if Arc::as_ptr(&receiver) < Arc::as_ptr(&donor) {
            receiver.with_transaction(|receiver| donor.with_transaction(|donor| {
                receiver.merge(donor);
            }));
        } else {
            donor.with_transaction(|donor| receiver.with_transaction(|receiver| {
                receiver.merge(donor);
            }));
        }
        Ok(())
    })())
}

/// Original nullable reparent, including same child/parent retention until apply.
/// # Safety
/// All live reference loans have the corresponding issuing owner.
// API: M:android.view.SurfaceControl.Transaction#reparent(android.view.SurfaceControl,android.view.SurfaceControl)
#[no_mangle]
pub unsafe extern "C" fn native_surface_control_sdk_transaction_reparent(
    value: *const Reference, child: *const Reference, parent: *const Reference,
) -> *mut c_void {
    complete((|| {
        let receiver = transaction(value)?;
        let child = surface(child)?;
        let parent = parent.as_ref().map(|value| SurfaceControl::from_borrowed_reference(value)).transpose()?;
        receiver.with_transaction(|transaction| transaction.reparent_nullable(&child, parent.as_deref()).map(|_| ()))
    })())
}
