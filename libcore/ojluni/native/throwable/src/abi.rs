// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original Throwable text and producer-declared catch facts; no hierarchy or state registry.
#![allow(missing_docs)]
use std::ffi::c_void;

/// Immutable declaration facts from the original concrete class's constructor.
#[derive(Clone,Copy)]
pub struct ExceptionClass{
    /// Resident class name; not supplied by a failure's diagnostic text.
    pub name:&'static str,
    /// Original checked/runtime membership.
    pub runtime:bool,
    /// Original selected Java catch membership.
    pub membership:CatchMembership,
    /// Original Parcel.getExceptionCode of this concrete class.
    pub parcel_code:i8,
    /// Original DeadSystemException class fact for Log filtering.
    pub dead_system:bool,
}
/// The two original superclass message forms, with different evaluation order.
pub enum ExceptionMessage<'a>{
    /// String argument evaluated before entry to the superclass constructor.
    Direct(Option<&'a [u16]>),
    /// Throwable(Throwable): capture first, then invoke cause.toString().
    CauseToString,
}

pub type Text = unsafe extern "C" fn(*mut c_void, *const u8, usize);
pub type Describe = unsafe extern "C" fn(*const c_void, *mut c_void, Text);
/// Stateless adapter for an original Native producer's Display implementation.
/// # Safety
/// raw borrows T through this synchronous call; emit/context accept borrowed UTF-8 and
/// neither the formatter nor sink may unwind. No copy, type guess or stack capture occurs.
pub unsafe extern "C" fn describe_display<T: std::fmt::Display>(raw: *const c_void,
    context: *mut c_void, emit: Text) {
    struct Sink { context: *mut c_void, emit: Text }
    impl std::fmt::Write for Sink {
        fn write_str(&mut self, text: &str) -> std::fmt::Result {
            unsafe { (self.emit)(self.context, text.as_ptr(), text.len()); }
            Ok(())
        }
    }
    use std::fmt::Write;
    write!(Sink { context, emit }, "{}", &*raw.cast::<T>()).expect("synchronous diagnostic sink");
}
#[repr(C)]
pub struct TextResult {
    /// 0 owned formatted text; 1 error not handled by the selected producer readout;
    /// 2 allocation/maximum String length failure; 3 malformed Native UTF-8 contract.
    pub code: i32,
    pub units: *mut u16,
    pub length: usize,
    pub capacity: usize,
    /// Allocating producer's opaque release context; not a Rust value in a consumer.
    pub release_context: *mut c_void,
    /// Releases these owned UTF-16 units in their allocating producer. Failed results have
    /// no allocation. The scalar span is passed back unchanged, never rebuilt as Vec here.
    pub release: Option<unsafe extern "C" fn(*mut c_void, *mut u16, usize, usize)>,
}
impl TextResult {
    pub const fn failed(code: i32) -> Self {
        Self {
            code,
            units: std::ptr::null_mut(),
            length: 0,
            capacity: 0,
            release_context: std::ptr::null_mut(),
            release: None,
        }
    }
}
extern "C" {
    /// Copy a producer's localized message without a class prefix. Null is represented by
    /// Description.has_message, not by a null pointer with a nonzero length.
    pub fn native_throwable_message_utf16(message: *const u16, length: usize) -> TextResult;
    pub fn native_throwable_message_utf8(message: *const u8, length: usize) -> TextResult;
    /// Get only the message from the original immutable Native producer, without synthesizing
    /// a class, cause or stack. The description has the same UTF-8 contract as the method below.
    pub fn native_throwable_message_described(
        payload: *const c_void,
        describe: Describe,
    ) -> TextResult;
    /// Class name is already resolved valid UTF-8. Message is the original localized String;
    /// has_message distinguishes null from empty. All inputs are borrowed, no getter is copied.
    pub fn native_throwable_text_utf16(
        class: *const u8,
        class_length: usize,
        message: *const u16,
        message_length: usize,
        has_message: bool,
    ) -> TextResult;
    /// Selected immutable native error producers expose a NON-NULL message as UTF-8 chunks.
    /// Describe runs synchronously after the producer resolved the class name, without locks.
    /// It cannot unwind; this formats message only, not a cause or captured stack.
    pub fn native_throwable_text_described(
        class: *const u8,
        class_length: usize,
        payload: *const c_void,
        describe: Describe,
    ) -> TextResult;
    /// Consumes one result, releasing in its allocating owner. Non-success is a no-op.
    pub fn native_throwable_text_release(text: TextResult);
}

/// Catch membership declared at a concrete original constructor, never inferred from text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CatchMembership {
    /// The original constructor produces SecurityException or a declared subclass.
    Security,
    /// The original constructor produces IllegalArgumentException or a declared subclass.
    IllegalArgument,
    /// The original constructor is known not to belong to any selected catch class.
    Other,
    /// The original constructor produces MissingResourceException or a declared subclass.
    MissingResource,
    /// The original constructor produces NullPointerException or a declared subclass.
    NullPointer,
    /// Original final SuperNotCalledException, declared only by its concrete constructor.
    SuperNotCalled,
    /// Original XmlPullParserException, declared only at its real parser throw site.
    XmlPullParser,
    /// Original InflateException, declared only by its concrete constructor.
    InflateException,
    /// Original checked PackageManager.NameNotFoundException, from its concrete producer.
    NameNotFound,
    /// Original IndexOutOfBoundsException, including its concrete array/string subclasses.
    IndexOutOfBounds,
    /// Original NumberFormatException, also an IllegalArgumentException for parent catches.
    NumberFormat,
    /// Original Surface.OutOfResourcesException, declared by its concrete constructor.
    SurfaceOutOfResources,
    /// Original WindowManager.BadTokenException, declared only at its concrete throw site.
    WindowManagerBadToken,
    /// Original IOException or a constructor-declared checked subclass.
    IOException,
    /// Original Resources.NotFoundException; distinct from MissingResourceException.
    ResourcesNotFound,
    /// Original checked InvocationTargetException, from its actual cause constructor.
    InvocationTarget,
    /// Concrete android.database producer class. Values 1..=19 are the existing
    /// DatabaseExceptionClass discriminants, not SQLite codes or class-name guesses.
    DatabaseException(u8),
    /// Original OutOfMemoryError, declared only by its actual allocation producer.
    OutOfMemory,
    /// Original IllegalStateException, declared at its concrete constructor.
    IllegalState,
    /// Original checked AppSearchException, declared by its actual Framework
    /// constructor. Its subclass fields/readout stay in that original owner.
    AppSearch,
    /// Original checked NoSuchAlgorithmException, declared at its concrete construction.
    NoSuchAlgorithm,
    /// Original checked URISyntaxException, declared at its actual constructor.
    UriSyntax,
    /// Original CancellationException, with its declared IllegalState ancestor.
    Cancellation,
    /// Exception or a checked subclass, declared by its actual superclass constructor.
    /// This does not assign a more specific catch category or classify opaque errors.
    Exception,
    /// Original ClassCastException or a subclass declared by its actual producer.
    ClassCast,
    /// Original EOFException or a subclass declared by its actual constructor.
    EndOfFile,
    /// Original ArrayIndexOutOfBoundsException, including subclasses whose
    /// actual producer declares this superclass; distinct from string/base bounds.
    ArrayIndexOutOfBounds,
    /// Original DateTimeException, including subclasses whose real producer
    /// declares this superclass. Never inferred from a resolved class name.
    DateTime,
    /// Actual ParcelableException producer; also a RuntimeException, with its own wire body.
    ParcelableException,
    /// Actual FileNotFoundException producer; also an IOException at parent catch sites.
    FileNotFound,
}

/// A concrete producer's resolved type, localized message and selected catch facts.
/// Unknown membership stays unknown; the class string is not a type authority.
#[repr(C)]
pub struct Description {
    class: *const u8,
    class_length: usize,
    message: TextResult,
    has_message: bool,
    catch_membership: u8,
    // Concrete Parcel.getExceptionCode fact. 127 is unavailable, never code zero.
    parcel_exception_code: i8,
}
impl Description {
    pub fn failed(code: i32) -> Self {
        Self {
            class: std::ptr::null(),
            class_length: 0,
            message: TextResult::failed(code),
            has_message: false,
            catch_membership: 0,
            parcel_exception_code: 127,
        }
    }
    pub fn utf16(class: &'static str, message: Option<&[u16]>) -> Self {
        let units = message.unwrap_or_default();
        Self {
            class: class.as_ptr(),
            class_length: class.len(),
            message: unsafe { native_throwable_message_utf16(units.as_ptr(), units.len()) },
            has_message: message.is_some(),
            catch_membership: 0,
            parcel_exception_code: 127,
        }
    }
    /// Original immutable concrete-class fact held by the same Throwable owner.
    /// # Safety
    /// Class bytes stay retained until this description is destroyed. This is
    /// declaration metadata, not class-name-based catch or hierarchy inference.
    pub unsafe fn declared_utf16(class: &str, message: Option<&[u16]>) -> Self {
        let mut result = Self::utf16("java.lang.Exception", message);
        result.class = class.as_ptr();
        result.class_length = class.len();
        result
    }
    pub fn utf8(class: &'static str, message: Option<&str>) -> Self {
        let bytes = message.unwrap_or_default().as_bytes();
        Self {
            class: class.as_ptr(),
            class_length: class.len(),
            message: unsafe { native_throwable_message_utf8(bytes.as_ptr(), bytes.len()) },
            has_message: message.is_some(),
            catch_membership: 0,
            parcel_exception_code: 127,
        }
    }
    /// Owns only a copied String value in this allocating caller; no Throwable/cache/state
    /// is constructed. Null and empty messages remain distinct, including isolated surrogates.
    pub fn owned_utf16(class: &'static str, message: Option<&[u16]>) -> Self {
        Self::snapshot(class.as_ptr(), class.len(), message)
    }
    fn snapshot(class: *const u8, class_length: usize, message: Option<&[u16]>) -> Self {
        let source = message.unwrap_or_default();
        let mut units = Vec::new();
        if source.len() > i32::MAX as usize || units.try_reserve_exact(source.len()).is_err() {
            return Self { class, class_length, message: TextResult::failed(2),
                has_message: message.is_some(), catch_membership: 0, parcel_exception_code: 127 };
        }
        units.extend_from_slice(source);
        let value = Self { class, class_length, has_message: message.is_some(), catch_membership: 0,
            parcel_exception_code: 127,
            message: TextResult { code: 0, units: units.as_mut_ptr(), length: units.len(),
                capacity: units.capacity(), release_context: std::ptr::null_mut(),
                release: Some(release_snapshot) } };
        std::mem::forget(units);
        value
    }
    /// # Safety
    /// The original payload and synchronous/non-unwinding UTF-8 message getter remain borrowed.
    pub unsafe fn described(
        class: &'static str,
        payload: *const c_void,
        describe: Describe,
    ) -> Self {
        Self {
            class: class.as_ptr(),
            class_length: class.len(),
            message: native_throwable_message_described(payload, describe),
            has_message: true,
            catch_membership: 0,
            parcel_exception_code: 127,
        }
    }
    pub fn code(&self) -> i32 {
        self.message.code
    }
    /// Borrow the original resolved class/nullable message without another allocation.
    pub fn class_name(&self) -> Option<&str> {
        if self.code() != 0 || self.class_length == 0 { return None; }
        Some(unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(self.class, self.class_length)) })
    }
    /// Already-resolved producer class is independent of copying the localized message.
    pub fn resolved_class_name(&self) -> Option<&str> {
        if self.class_length == 0 { return None; }
        Some(unsafe { std::str::from_utf8_unchecked(
            std::slice::from_raw_parts(self.class, self.class_length)) })
    }
    /// Separate getMessage facts: legitimate null is Ok(None); failed producer readout is
    /// Err(code), never a null String or proof of a UTF conversion/append failure.
    pub fn nullable_message(&self) -> Result<Option<&[u16]>, i32> {
        if self.code() != 0 { return Err(self.code()); }
        Ok(self.message())
    }
    pub fn message(&self) -> Option<&[u16]> {
        if self.code() != 0 || !self.has_message { return None; }
        Some(unsafe { std::slice::from_raw_parts(self.message.units, self.message.length) })
    }
    pub fn reclassify(&mut self, class: &'static str) {
        self.class = class.as_ptr();
        self.class_length = class.len();
        self.catch_membership = 0;
        self.parcel_exception_code = 127;
    }
    /// Records a fact owned by this concrete constructor, without changing Throwable fields.
    pub fn with_catch_membership(mut self, membership: CatchMembership) -> Self {
        self.catch_membership = match membership {
            CatchMembership::Security => 1,
            CatchMembership::IllegalArgument => 2,
            CatchMembership::Other => 3,
            CatchMembership::MissingResource => 4,
            CatchMembership::NullPointer => 5,
            CatchMembership::SuperNotCalled => 6,
            CatchMembership::XmlPullParser => 7,
            CatchMembership::InflateException => 8,
            CatchMembership::NameNotFound => 9,
            CatchMembership::IndexOutOfBounds => 10,
            CatchMembership::NumberFormat => 11,
            CatchMembership::SurfaceOutOfResources => 12,
            CatchMembership::WindowManagerBadToken => 13,
            CatchMembership::IOException => 14,
            CatchMembership::ResourcesNotFound => 15,
            CatchMembership::InvocationTarget => 16,
            CatchMembership::OutOfMemory => 17,
            CatchMembership::IllegalState => 18,
            CatchMembership::AppSearch => 19,
            CatchMembership::NoSuchAlgorithm => 20,
            CatchMembership::UriSyntax => 21,
            CatchMembership::Cancellation => 22,
            CatchMembership::Exception => 23,
            CatchMembership::ClassCast => 24,
            CatchMembership::EndOfFile => 25,
            CatchMembership::ArrayIndexOutOfBounds => 26,
            CatchMembership::DateTime => 27,
            CatchMembership::ParcelableException => 28,
            CatchMembership::FileNotFound => 29,
            CatchMembership::DatabaseException(class) => {
                assert!((1..=19).contains(&class), "concrete DatabaseExceptionClass");
                64 + class
            },
        };
        self
    }
    /// Reads only a producer declaration. Failed or undeclared descriptions remain unknown.
    pub fn catch_membership(&self) -> Option<CatchMembership> {
        if self.code() != 0 { return None; }
        match self.catch_membership {
            1 => Some(CatchMembership::Security),
            2 => Some(CatchMembership::IllegalArgument),
            3 => Some(CatchMembership::Other),
            4 => Some(CatchMembership::MissingResource),
            5 => Some(CatchMembership::NullPointer),
            6 => Some(CatchMembership::SuperNotCalled),
            7 => Some(CatchMembership::XmlPullParser),
            8 => Some(CatchMembership::InflateException),
            9 => Some(CatchMembership::NameNotFound),
            10 => Some(CatchMembership::IndexOutOfBounds),
            11 => Some(CatchMembership::NumberFormat),
            12 => Some(CatchMembership::SurfaceOutOfResources),
            13 => Some(CatchMembership::WindowManagerBadToken),
            14 => Some(CatchMembership::IOException),
            15 => Some(CatchMembership::ResourcesNotFound),
            16 => Some(CatchMembership::InvocationTarget),
            17 => Some(CatchMembership::OutOfMemory),
            18 => Some(CatchMembership::IllegalState),
            19 => Some(CatchMembership::AppSearch),
            20 => Some(CatchMembership::NoSuchAlgorithm),
            21 => Some(CatchMembership::UriSyntax),
            22 => Some(CatchMembership::Cancellation),
            23 => Some(CatchMembership::Exception),
            24 => Some(CatchMembership::ClassCast),
            25 => Some(CatchMembership::EndOfFile),
            26 => Some(CatchMembership::ArrayIndexOutOfBounds),
            27 => Some(CatchMembership::DateTime),
            28 => Some(CatchMembership::ParcelableException),
            29 => Some(CatchMembership::FileNotFound),
            class @ 65..=83 => Some(CatchMembership::DatabaseException(class - 64)),
            _ => None,
        }
    }
    /// Records the original concrete producer's Parcel encoding, independent of catch facts.
    /// Zero is a known unencodable exception; unavailable producers must not declare zero.
    pub fn with_parcel_exception_code(mut self, code: i8) -> Self {
        assert!((-9..=0).contains(&code), "original Parcel exception code");
        self.parcel_exception_code = code;
        self
    }
    /// Selected concrete SDK constructors are non-Parcelable. Other/unknown is not proof of
    /// an unencodable RuntimeException, and no class-name or diagnostic matching occurs here.
    pub fn parcel_exception_code(&self) -> Option<i8> {
        if self.code() != 0 { return None; }
        if self.parcel_exception_code != 127 { return Some(self.parcel_exception_code); }
        match self.catch_membership() {
            Some(CatchMembership::Security) => Some(-1),
            Some(CatchMembership::IllegalArgument | CatchMembership::NumberFormat) => Some(-3),
            Some(CatchMembership::MissingResource | CatchMembership::SuperNotCalled |
                CatchMembership::XmlPullParser | CatchMembership::InflateException |
                CatchMembership::NameNotFound | CatchMembership::IndexOutOfBounds |
                CatchMembership::ArrayIndexOutOfBounds) => Some(0),
            Some(CatchMembership::NullPointer) => Some(-4),
            Some(CatchMembership::Cancellation) => Some(-5),
            _ => None,
        }
    }
    pub fn duplicate(&self) -> Self {
        if self.code() != 0 {
            return Self { class: self.class, class_length: self.class_length,
                message: TextResult::failed(self.code()), has_message: self.has_message,
                catch_membership: self.catch_membership,
                parcel_exception_code: self.parcel_exception_code };
        }
        // Producer-resolved type names are immutable constants. Only the original message
        // value is copied, with an allocating-owner release rather than a private C getter.
        let mut copy = Self::snapshot(self.class, self.class_length, self.message());
        copy.catch_membership = self.catch_membership;
        copy.parcel_exception_code = self.parcel_exception_code;
        copy
    }
    pub fn text(&self) -> TextResult {
        if self.code() != 0 {
            return TextResult::failed(self.code());
        }
        if self.class_length == 0 {
            return TextResult::failed(1);
        }
        unsafe {
            native_throwable_text_utf16(
                self.class,
                self.class_length,
                self.message.units,
                self.message.length,
                self.has_message,
            )
        }
    }
}
impl Drop for Description {
    fn drop(&mut self) {
        let result = std::mem::replace(&mut self.message, TextResult::failed(1));
        if let Some(release) = result.release { unsafe {
            release(result.release_context, result.units, result.length, result.capacity);
        } }
    }
}
// API: M:java.lang.Throwable#getMessage()
unsafe extern "C" fn release_snapshot(_: *mut c_void, units: *mut u16, length: usize,
    capacity: usize) {
    drop(Vec::from_raw_parts(units, length, capacity));
}
