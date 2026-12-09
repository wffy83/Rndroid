// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/os/Message.java
// Copyright (C) 2006 The Android Open Source Project

//! Message.java's public operations over its original shared allocation.
use super::*;
use binder::binder_impl::BorrowedParcel;
use native_binder_death::{failure::status_to_callback_failure, proxy};
use crate::native_parcel_value_io::parcelable::{Creator, Parcelable as ParcelableBehavior};

pub const UID_NONE: i32 = -1;

/// value / outward loan / the same Message.obj, independent of replacement and
/// recycle / last returned or copied reference release. This field-specific
/// handle does not add an Object base type or a class registry.
#[derive(Clone)]
pub struct MessageObjectReference(Arc<MessageObject>);
impl MessageObjectReference {
    pub fn from_rust(value: Arc<dyn RustMessageObject>) -> Self {
        let identity = value.identity().as_raw();
        Self(Arc::new(MessageObject::Rust { value, identity }))
    }
    pub fn identity(&self) -> u64 { self.0.identity() }
    /// A projection of the retained actual object; absence means the object was
    /// issued by the existing foreign Parcelable boundary, not that obj is null.
    pub fn as_rust(&self) -> Option<Arc<dyn RustMessageObject>> {
        match self.0.as_ref() {
            MessageObject::Rust { value, .. } => Some(value.clone()),
            MessageObject::Foreign { .. } => None,
        }
    }
    /// # Safety
    /// Same original object's invocation/thread requirement as Message.toString.
    pub unsafe fn to_string_utf16(&self) -> Result<Option<Vec<u16>>, CallbackFailure> {
        object_text(&self.0)
    }
}

/// Original declaring Parcelable capability for Message.obj. The real reader
/// supplies its known class owners, just as existing Parcel value readers do;
/// Message does not own a class registry, loader or another Parcelable engine.
pub trait MessageObjectCreator {
    /// name is the actual wire class declaration. The returned object is that
    /// declaring owner's actual object, with its identity, text and writer.
    fn create(&self, name: &[u16], source: &BorrowedParcel<'_>)
        -> Result<Option<Arc<dyn RustMessageObject>>, CallbackFailure>;
}

/// object_creator / borrowed capability / actual declaring owners / synchronous create call.
pub struct MessageCreator<'a> {
    pub object_creator: &'a dyn MessageObjectCreator,
}

impl<'p> Creator<BorrowedParcel<'p>> for MessageCreator<'_> {
    type Value = ObtainedMessage;
    type Array = Vec<Option<ObtainedMessage>>;
    type Error = CallbackFailure;
    fn create_from_parcel(&self, source: &mut BorrowedParcel<'p>)
        -> Result<Self::Value, Self::Error> {
        let result = ObtainedMessage::obtain();
        result.read_from_parcel(source, self.object_creator)?;
        Ok(result)
    }
    fn new_array(&self, size: i32) -> Result<Self::Array, Self::Error> {
        if size < 0 {
            return Err(native_throwable_sdk::negative_array_size_message(Some(
                &size.to_string().to_utf16_vec())));
        }
        let mut result = Vec::new();
        result.try_reserve_exact(size as usize)
            .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        result.resize_with(size as usize, || None);
        Ok(result)
    }
}

impl Default for ObtainedMessage {
    fn default() -> Self { Self::new() }
}
impl ObtainedMessage {
    /// # Safety
    /// raw is a borrowed live Message issued by this same owner (including a
    /// dispatch argument). The returned handle owns one independent reference.
    pub unsafe fn from_borrowed(raw: *const c_void) -> Self {
        let original = acquire(raw);
        original.fields.lock().unwrap().retain_outward();
        Self(original)
    }
    /// Original public constructor bypasses the recycled-object pool.
    pub fn new() -> Self {
        Self(Message::new_outward())
    }
    pub fn obtain() -> Self { Self(obtain_outward()) }
    /// Original obtain(Message): flags/time are new defaults; the same target
    /// and callback are copied only after the independent shallow Bundle copy.
    pub fn obtain_from(original: &Self) -> Result<Self, CallbackFailure> {
        let result = Self::obtain();
        result.copy_payload(original, false)?;
        result.set_target(original.target().as_ref());
        result.set_callback(original.callback());
        Ok(result)
    }
    /// The six Handler/value overloads differ only by these field assignments;
    /// absent object/args keep the exact Message.obtain defaults.
    pub fn obtain_with(target: Option<&Handler>, what: i32, arg1: i32, arg2: i32,
        object: Option<MessageObjectReference>) -> Self {
        let result = Self::obtain();
        result.set_target(target);
        result.set_what(what).set_arg1(arg1).set_arg2(arg2);
        result.set_object(object);
        result
    }
    pub fn obtain_with_callback(target: Option<&Handler>, callback: Option<Arc<dyn RustMessageCallback>>)
        -> Self {
        let result = Self::obtain();
        result.set_target(target);
        result.set_callback(callback);
        result
    }
    pub fn scalars(&self) -> Scalars { self.0.scalars() }
    pub fn when(&self) -> i64 { self.scalars().when }
    pub fn set_when(&self, value: i64) {
        self.0.fields.lock().unwrap().scalars.when = value;
    }
    pub fn set_what(&self, value: i32) -> &Self {
        self.0.fields.lock().unwrap().scalars.what = value;
        self
    }
    pub fn set_arg1(&self, value: i32) -> &Self {
        self.0.fields.lock().unwrap().scalars.arg1 = value;
        self
    }
    pub fn set_arg2(&self, value: i32) -> &Self {
        self.0.fields.lock().unwrap().scalars.arg2 = value;
        self
    }
    pub fn set_sending_uid(&self, value: i32) {
        self.0.fields.lock().unwrap().scalars.sending_uid = value;
    }
    pub fn set_work_source_uid(&self, value: i32) {
        self.0.fields.lock().unwrap().scalars.work_source_uid = value;
    }
    pub fn is_asynchronous(&self) -> bool { self.scalars().flags & ASYNCHRONOUS != 0 }
    pub fn set_asynchronous(&self, value: bool) { self.0.set_asynchronous(value); }
    pub fn is_in_use(&self) -> bool { self.scalars().flags & IN_USE != 0 }
    pub fn mark_in_use(&self) { self.0.fields.lock().unwrap().scalars.flags |= IN_USE; }
    pub fn target(&self) -> Option<Handler> { self.0.fields.lock().unwrap().rooted_target() }
    pub fn set_target(&self, target: Option<&Handler>) {
        self.set_owned_target(target.cloned());
    }
    /// Assigns a complete original Handler whose current source is already retained.
    pub fn set_owned_target(&self, target: Option<Handler>) {
        self.0.replace_target(target.map(MessageTarget::new));
    }
    pub fn callback(&self) -> Option<Arc<dyn RustMessageCallback>> {
        self.0.fields.lock().unwrap().callback.clone()
    }
    pub fn set_callback(&self, callback: Option<Arc<dyn RustMessageCallback>>) -> &Self {
        self.0.replace_callback(callback);
        self
    }
    pub fn object(&self) -> Option<MessageObjectReference> {
        self.0.fields.lock().unwrap().object.clone().map(MessageObjectReference)
    }
    pub fn set_object(&self, value: Option<MessageObjectReference>) {
        self.0.replace_object(value.map(|value| value.0));
    }
    pub fn set_rust_object(&self, value: Option<Arc<dyn RustMessageObject>>) {
        self.0.replace_object(value.map(rust_message_object));
    }
    pub fn object_identity(&self) -> u64 { self.0.object_identity() }
    pub fn reply_to(&self) -> Option<SpIBinder> { self.0.fields.lock().unwrap().reply_to.clone() }
    pub fn set_reply_to(&self, value: Option<SpIBinder>) {
        let old = std::mem::replace(&mut self.0.fields.lock().unwrap().reply_to, value);
        drop(old);
    }
    pub fn peek_data(&self) -> Option<Bundle> { self.0.fields.lock().unwrap().data.clone() }
    pub fn get_data(&self) -> Bundle {
        let mut fields = self.0.fields.lock().unwrap();
        fields.data.get_or_insert_with(Bundle::new).clone()
    }
    pub fn set_data(&self, data: Option<Bundle>) {
        let old = std::mem::replace(&mut self.0.fields.lock().unwrap().data, data);
        drop(old);
    }
    /// Original copyFrom leaves target, callback, timestamp and queue linkage
    /// untouched, while clearing only IN_USE from the copied flags.
    pub fn copy_from(&self, original: &Self) -> Result<(), CallbackFailure> {
        self.copy_payload(original, true)
    }
    fn copy_payload(&self, original: &Self, copy_flags: bool) -> Result<(), CallbackFailure> {
        let (scalars, object, reply_to) = {
            let fields = original.0.fields.lock().unwrap();
            (fields.scalars, fields.object.clone(), fields.reply_to.clone())
        };
        let retired = {
            let mut fields = self.0.fields.lock().unwrap();
            if copy_flags { fields.scalars.flags = scalars.flags & !FLAGS_TO_CLEAR_ON_COPY_FROM; }
            fields.scalars.what = scalars.what;
            fields.scalars.arg1 = scalars.arg1;
            fields.scalars.arg2 = scalars.arg2;
            let old = (std::mem::replace(&mut fields.object, object),
                std::mem::replace(&mut fields.reply_to, reply_to));
            fields.scalars.sending_uid = scalars.sending_uid;
            fields.scalars.work_source_uid = scalars.work_source_uid;
            old
        };
        drop(retired);
        // A failed Bundle allocation leaves the scalar/object prefix committed
        // and the previous destination data intact, as in Message.java.
        let data = original.peek_data().map(|value| value.shallow_copy()).transpose()?;
        self.set_data(data);
        Ok(())
    }
    /// Void Message.sendToTarget ignores Handler's false result on a dead queue.
    pub fn send_to_target(&self) -> Result<(), CallbackFailure> {
        let target = self.target().ok_or_else(|| native_throwable_sdk::null_pointer_message(Some(
            &"Attempt to invoke virtual method 'boolean android.os.Handler.sendMessage(android.os.Message)' on a null object reference".to_utf16_vec())))?;
        #[cfg(target_os = "android")]
        self.send_delayed(target, 0)?;
        #[cfg(not(target_os = "android"))]
        unsafe { target.send_message(self.as_raw())?; }
        Ok(())
    }
    /// Original Handler.sendMessageDelayed with the existing complete target.
    /// Android's accepted Message stays owned by the original queue.
    #[cfg(target_os = "android")]
    pub fn send_delayed(&self, target: Handler, delay_millis: i64) -> Result<bool, CallbackFailure> {
        unsafe {
            send_delayed(self.0.clone(), target.into_owned_native_handle(), delay_millis)
                .map_err(|failure| CallbackFailure::from_owned_handle(failure))
        }
    }

    pub fn recycle(&self) -> Result<(), CallbackFailure> {
        let failure = unsafe { native_message_recycle(self.as_raw()) };
        if failure.is_null() { Ok(()) } else { Err(unsafe { CallbackFailure::from_owned_handle(failure) }) }
    }
    pub fn update_check_recycle(target_sdk: i32) { native_message_update_check_recycle(target_sdk); }
    pub fn describe_contents(&self) -> i32 { 0 }
    /// # Safety
    /// Invoke on each stored object's actual permitted thread, as in the original method.
    pub unsafe fn to_string_utf16(&self) -> Result<Vec<u16>, CallbackFailure> {
        self.to_string_at(native_handler_runtime::uptime_millis() as i64)
    }
    /// # Safety
    /// Same object/thread contract as to_string_utf16, with the supplied uptime.
    pub unsafe fn to_string_at(&self, now: i64) -> Result<Vec<u16>, CallbackFailure> {
        message_to_string(self.as_raw(), now)
    }
    /// Original writer order: callback rejection precedes every write; a
    /// non-Parcelable obj fails after the three scalar fields, before presence.
    pub fn write_to_parcel(&self, destination: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure> {
        if self.callback().is_some() { return Err(native_throwable_sdk::runtime_exception_message(Some(
            &"Can't marshal callbacks across processes.".to_utf16_vec()))); }
        proxy::write_int(destination, self.scalars().what).map_err(status_to_callback_failure)?;
        proxy::write_int(destination, self.scalars().arg1).map_err(status_to_callback_failure)?;
        proxy::write_int(destination, self.scalars().arg2).map_err(status_to_callback_failure)?;
        if self.object().is_some() {
            // The original ClassCast catch covers the cast AND all of
            // writeParcelable, including a ClassCast thrown by its real writer.
            let result = (|| {
                let object = unsafe { object_for_parcel(self.as_raw())? };
                proxy::write_int(destination, 1).map_err(status_to_callback_failure)?;
                proxy::write_string16(destination, object.as_ref().map(|value|
                    value.class_name().to_utf16_vec()).as_deref()).map_err(status_to_callback_failure)?;
                if let Some(object) = object {
                    let result = object.write(destination, flags);
                    if !result.failure.is_null() { return Err(unsafe { CallbackFailure::from_owned_handle(result.failure) }); }
                    binder::binder_impl::status_result(result.status).map_err(binder::Status::from)
                        .map_err(status_to_callback_failure)?;
                }
                Ok(())
            })();
            match result {
                Err(error) if native_throwable_sdk::has_catch_membership(&error,
                    native_throwable_sdk::CatchMembership::ClassCast) => return Err(cannot_marshal_object()),
                result => result?,
            }
        } else {
            proxy::write_int(destination, 0).map_err(status_to_callback_failure)?;
        }
        proxy::write_long(destination, self.when()).map_err(status_to_callback_failure)?;
        Bundle::write_nullable(destination, self.peek_data().as_ref())?;
        proxy::write_strong_binder(destination, self.reply_to().as_ref()).map_err(status_to_callback_failure)?;
        proxy::write_int(destination, self.scalars().sending_uid).map_err(status_to_callback_failure)?;
        proxy::write_int(destination, self.scalars().work_source_uid).map_err(status_to_callback_failure)
    }
    fn read_from_parcel(&self, source: &BorrowedParcel<'_>, creator: &dyn MessageObjectCreator)
        -> Result<(), CallbackFailure> {
        self.set_what(proxy::read_int(source));
        self.set_arg1(proxy::read_int(source));
        self.set_arg2(proxy::read_int(source));
        if proxy::read_int(source) != 0 {
            let object = match proxy::read_string16_original(source)? {
                None => None,
                Some(name) => creator.create(&name, source)?,
            };
            self.set_object(object.map(MessageObjectReference::from_rust));
        }
        self.set_when(proxy::read_long(source));
        self.set_data(Bundle::read_nullable(source)?);
        self.set_reply_to(proxy::read_strong_binder(source));
        self.set_sending_uid(proxy::read_int(source));
        self.set_work_source_uid(proxy::read_int(source));
        Ok(())
    }
    /// # Safety
    /// Same original object invocation/thread contract as to_string_utf16.
    pub unsafe fn dump_debug(&self, output: &mut crate::native_proto_output::Output, field_id: i64)
        -> Result<(), crate::native_proto_output_java::WriteError> {
        use crate::native_proto_output_java::{message as proto_message, write_int, write_long, write_string};
        const INT64: i64 = (1 << 40) | (3 << 32);
        const INT32: i64 = (1 << 40) | (5 << 32);
        const STRING: i64 = (1 << 40) | (9 << 32);
        proto_message(output, field_id, |output| {
            write_long(output, INT64 | 1, self.when())?;
            if self.target().is_some() {
                if let Some(callback) = self.callback() {
                    let name = callback.class_name_utf16().ok_or_else(||CallbackFailure::new(MissingRunnableClassMetadata))?;
                    write_string(output, STRING | 2, Some(&name))?;
                } else { write_int(output, INT32 | 3, self.scalars().what)?; }
                if self.scalars().arg1 != 0 { write_int(output, INT32 | 4, self.scalars().arg1)?; }
                if self.scalars().arg2 != 0 { write_int(output, INT32 | 5, self.scalars().arg2)?; }
                let object = self.0.fields.lock().unwrap().object.clone();
                if let Some(object) = object { write_string(output, STRING | 6, object_text(&object)?.as_deref())?; }
                let target = self.target().ok_or_else(native_throwable_sdk::null_pointer_failure)?;
                write_string(output, STRING | 7, Some(&target.message_class_name().to_utf16_vec()))?;
            } else { write_int(output, INT32 | 8, self.scalars().arg1)?; }
            Ok(())
        })
    }
}

impl ParcelableBehavior<BorrowedParcel<'_>> for ObtainedMessage {
    type Error = CallbackFailure;
    fn describe_contents(&self) -> Result<i32, Self::Error> { Ok(0) }
    fn write_to_parcel(&self, destination: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), Self::Error> { ObtainedMessage::write_to_parcel(self, destination, flags) }
}

pub(super) unsafe fn object_text(object: &MessageObject) -> Result<Option<Vec<u16>>, CallbackFailure> {
    match object {
        MessageObject::Rust { value, .. } => value.to_string_utf16(),
        MessageObject::Foreign { value, to_string, .. } => {
            struct Output { text: Option<Vec<u16>> }
            // API: M:java.lang.Object#toString()
            unsafe extern "C" fn emit(context: *mut c_void, data: *const u16, length: usize) {
                let value = if length == 0 { Vec::new() } else { std::slice::from_raw_parts(data, length).to_vec() };
                (*context.cast::<Output>()).text = Some(value);
            }
            let mut output = Output { text: None };
            let failure = to_string(value.as_borrowed(), (&mut output as *mut Output).cast(), emit);
            if failure.is_null() { Ok(output.text) } else { Err(CallbackFailure::from_owned_handle(failure)) }
        }
    }
}
