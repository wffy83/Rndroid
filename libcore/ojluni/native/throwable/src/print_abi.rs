// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! Throwable.java's original PrintStreamOrWriter. Borrowed, synchronous, no owner registry.
#![allow(missing_docs)]
use std::ffi::c_void;
pub use native_system_output_abi::{CallResult, Format, FormatCode, LockedBody, Text,Formatted,Failure};

/// The target owns locking and println dispatch. It remains live for the complete print;
/// callbacks borrow all arguments and must not unwind. Results transfer original output
/// failures to the caller. This is not an OutputStream or a replacement PrintWriter owner.
#[repr(C)]
pub struct PrintStreamOrWriter {
    pub receiver: *const c_void,
    pub with_lock: unsafe extern "C" fn(*const c_void, *mut c_void, LockedBody) -> CallResult,
    pub object: unsafe extern "C" fn(*const c_void, *const c_void, Format) -> CallResult,
    pub text: unsafe extern "C" fn(*const c_void, *const u16, usize) -> CallResult,
}
pub type PrintStack = unsafe extern "C" fn(*const c_void, *const PrintStreamOrWriter) -> CallResult;
/// Actual original no-argument printStackTrace override. It selects its own
/// System.err and preserves its own synchronization/failure sequence; the
/// explicit PrintStream/PrintWriter overload keeps the independent PrintStack.
/// Invoked without an explicit print target, using the virtual printer's own System.err selection.
pub type PrintNoArgs = PrintStack;
/// The exact immutable leaf projection, only when supplied by its original producer.
pub type LeafView = unsafe extern "C" fn(*const c_void) -> leaf::View;
pub type GetCause = unsafe extern "C" fn(*const c_void) -> Cause;

/// Original Framework Throwable operations carried with an opaque local Binder exception.
/// The producer supplies this borrowed C-ABI table; consumers never derive it from Status
/// codes. No Binder dependency/state belongs here, and no process pointer crosses a Parcel.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct LocalExceptionReadout {
    pub describe: Option<native_throwable_text_abi::Describe>,
    pub print_stack: Option<PrintStack>,
    /// Optional actual no-argument override on this SAME readout context.
    /// None takes Throwable's existing default System.err/target path.
    pub print_no_args: Option<PrintNoArgs>,
    pub leaf_view: Option<LeafView>,
    /// Original root fields and getCause, for non-leaf constructors. Shared root identity
    /// also owns the reached try-with-resources suppression state; no custom getters implied.
    pub root_view: Option<LeafView>,
    pub get_cause: Option<GetCause>,
    /// Original producer-declared class membership used by Log, not a text-name heuristic.
    pub unknown_host: bool,
    pub dead_system: bool,
    pub thread_death: bool,
    /// Actual producer-declared RuntimeException membership, independent of Parcel encoding.
    /// In particular an unencodable RuntimeException is not a checked RemoteException.
    pub runtime_exception: bool,
    /// Actual producer-declared java.lang.Error membership. A checked exception and an
    /// unavailable readout are both non-RuntimeException, neither is evidence of Error.
    pub java_error: bool,
}

/// Borrowed original exception operations. The enclosing error lease protects this context;
/// it can differ from a forwarding adapter's ownership payload. Never release it separately
/// or invoke its operations on that adapter. Null means unavailable, not an empty Throwable.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct BorrowedException {
    pub context: *const c_void,
    pub operations: LocalExceptionReadout,
}
impl BorrowedException {
    /// Positive original producer facts for Java catch(Exception). Missing or
    /// opaque readout, Error and ThreadDeath are never inferred to be Exception.
    /// This is a read-only predicate on the existing facts, not a class hierarchy.
    /// # Safety
    /// The original owning Throwable/failure and its callback code remain retained
    /// through this synchronous read, including any producer-provided root view.
    pub unsafe fn is_exception(&self) -> bool {
        use native_throwable_text_abi::CatchMembership;
        if self.context.is_null() || self.operations.java_error
            || self.operations.thread_death { return false; }
        if self.operations.runtime_exception || self.operations.unknown_host
            || self.operations.dead_system { return true; }
        matches!(self.root()
            .and_then(|root| unsafe { root.description.as_ref() })
            .and_then(native_throwable_text_abi::Description::catch_membership),
            // Reuse the already-published registered-receiver Exception facts for
            // every original AT catch(Exception); these are concrete Native types,
            // not a class-name hierarchy guess. Other/OutOfMemory remain excluded.
            Some(CatchMembership::Security | CatchMembership::IllegalArgument
                | CatchMembership::MissingResource | CatchMembership::NullPointer
                | CatchMembership::SuperNotCalled | CatchMembership::XmlPullParser
                | CatchMembership::InflateException | CatchMembership::NameNotFound
                | CatchMembership::IndexOutOfBounds | CatchMembership::ArrayIndexOutOfBounds | CatchMembership::NumberFormat
                | CatchMembership::SurfaceOutOfResources | CatchMembership::WindowManagerBadToken
                | CatchMembership::IOException | CatchMembership::FileNotFound | CatchMembership::EndOfFile | CatchMembership::ResourcesNotFound
                | CatchMembership::InvocationTarget | CatchMembership::NoSuchAlgorithm | CatchMembership::UriSyntax
                | CatchMembership::Cancellation | CatchMembership::Exception | CatchMembership::ClassCast
                | CatchMembership::IllegalState | CatchMembership::AppSearch | CatchMembership::DateTime
                | CatchMembership::DatabaseException(_)))
    }

    pub const UNAVAILABLE: Self = Self { context: std::ptr::null(),
        operations: LocalExceptionReadout { print_no_args: None, describe: None, print_stack: None, leaf_view: None,
            root_view: None, get_cause: None, unknown_host: false, dead_system: false,
            java_error: false, thread_death: false, runtime_exception: false } };

    /// # Safety
    /// The original owning lease remains retained through every use of the borrowed fields.
    pub unsafe fn root(&self) -> Option<leaf::View> {
        if self.context.is_null() { return None; }
        self.operations.root_view.or(self.operations.leaf_view).map(|read| read(self.context))
    }
    /// Original most-derived toString, including UTF-16 and an original thrown
    /// failure. The root projection supplies an override without duplicating
    /// Throwable fields; older UTF-8 producers retain their existing formatter.
    /// # Safety
    /// This exception's owning lease remains live through the synchronous call.
    pub unsafe fn format_to_string(&self)->native_system_output_abi::Formatted {
        let root=self.root();
        if let Some(root)=root.as_ref(){
            if let Some(format)=root.to_string{return format(root.format_receiver)}
        }
        let text=if let Some(root)=root{
            (*root.description).text()
        }else if let Some(describe)=self.operations.describe{
            native_throwable_text_abi::native_throwable_message_described(self.context,describe)
        }else{native_throwable_text_abi::TextResult::failed(1)};
        formatted_text(text)
    }
    /// # Safety
    /// Same retained, immutable producer contract. Unknown readout is not a null cause.
    pub unsafe fn cause(&self) -> Result<Option<Self>, FormatCode> {
        if self.context.is_null() { return Err(FormatCode::UnsupportedReadout); }
        if let Some(read) = self.operations.get_cause {
            let cause = read(self.context);
            if cause.context.is_null() { return Ok(None); }
            if cause.readout.context.is_null() { return Err(FormatCode::UnsupportedReadout); }
            Ok(Some(cause.readout))
        } else if self.operations.leaf_view.is_some() { Ok(None) }
        else { Err(FormatCode::UnsupportedReadout) }
    }
}

/// Adapts the existing owned UTF-16 String result to the existing virtual
/// Object.toString output contract. This adds no object state or text copy.
/// # Safety
/// Consumes exactly one producer-owned text result, including its release hook.
pub unsafe fn formatted_text(text:native_throwable_text_abi::TextResult)
    ->native_system_output_abi::Formatted{
    use native_system_output_abi::{Formatted,FormatCode,Text,Failure};
    let code=match text.code{0=>FormatCode::Complete,2=>FormatCode::Allocation,
        3=>FormatCode::InvalidNativeText,_=>FormatCode::UnsupportedReadout};
    let value=if text.code==0{Text{units:text.units,length:text.length,
        context:Box::into_raw(Box::new(text)).cast(),release:Some(release_formatted_text)}}
    else{native_throwable_text_abi::native_throwable_text_release(text);
        Text{units:std::ptr::null(),length:0,context:std::ptr::null_mut(),release:None}};
    Formatted{text:value,failure:Failure::success(),code}
}
// API: M:java.lang.Object#toString()
unsafe extern "C" fn release_formatted_text(context:*mut c_void){
    native_throwable_text_abi::native_throwable_text_release(
        *Box::from_raw(context.cast::<native_throwable_text_abi::TextResult>()));
}

/// Original cause reference. No ownership transfers when reading a borrowed Cause view.
/// The constructor consumes one reference; a non-null context requires release. The readout
/// borrows that lease but keeps its original context, even when context is an ownership adapter.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Cause {
    pub context: *mut c_void,
    pub release: Option<unsafe extern "C" fn(*mut c_void)>,
    pub describe: Option<native_throwable_text_abi::Describe>,
    pub print_stack: Option<PrintStack>,
    pub readout: BorrowedException,
}
pub mod caused {
    use super::*;
    use native_throwable_text_abi::{Description, Text};
    extern "C" {
        pub fn native_throwable_caused_create(description: Description, trace: *mut c_void,
            cause: Cause) -> *mut c_void;
        pub fn native_throwable_caused_retain(root: *mut c_void);
        pub fn native_throwable_caused_release(root: *mut c_void);
        pub fn native_throwable_caused_root_view(root: *const c_void) -> leaf::View;
        /// Borrowed original cause identity/operations; keep root retained for all uses.
        pub fn native_throwable_caused_get_cause(root: *const c_void) -> Cause;
        pub fn native_throwable_caused_describe_utf8(root: *const c_void, context: *mut c_void, emit: Text);
        pub fn native_throwable_caused_print(root: *const c_void, target: *const PrintStreamOrWriter) -> CallResult;
    }
}
extern "C" {
    /// Prints an original receiver, including its virtual toString, on the shared graph path.
    /// All borrowed references and operations must remain live through the synchronous call.
    pub fn native_throwable_print_exception(root: BorrowedException,
        target: *const PrintStreamOrWriter) -> CallResult;
    // Borrows (including null) the original System output receiver; no retain or field read.
    pub fn native_throwable_print_stream_target(stream: *const c_void) -> PrintStreamOrWriter;
}

/// Original Throwable fields for admitted constructors and the reached empty-stack setter.
/// No general mutable hierarchy, Java frame projection or process-global registry is implied.
pub mod leaf {
    use super::{c_void, BorrowedException, CallResult, Cause, FormatCode, PrintStreamOrWriter};
    use native_throwable_text_abi::{Description, Text};
    /// Borrowed C-layout fields, valid only while the caller retains the owning leaf.
    /// Description is read-only; never move/drop it through this view. Trace may be absent.
    #[repr(C)]
    pub struct View {
        pub description: *const Description,
        pub trace: *const c_void,
        /// Borrowed identity of the same shared Throwable fields, including suppression.
        /// Only the shared owner creates this value; forwarding adapters preserve it.
        pub shared_root: *const c_void,
        /// Producer's actual stackTrace=[] fact, read under the same Throwable field monitor.
        /// The retained native capture may still exist; null capture alone is not empty.
        pub stack_trace_empty: bool,
        /// Borrowed most-derived receiver, retained by the enclosing readout.
        /// It does not replace or own shared_root.
        pub format_receiver:*const c_void,
        /// Actual Object.toString override, when the original class has one.
        /// None keeps its existing default/legacy producer operation.
        pub to_string:Option<native_system_output_abi::Format>,
    }
    /// Applies LayoutInflater's original empty stack argument on the same Throwable object.
    /// # Safety
    /// The caller retains a fresh writable exception from the shared original constructors;
    /// its root projection is the same owner Leaf, not foreign fields or an opaque adapter.
    pub unsafe fn set_empty_stack_trace(root: BorrowedException) -> Result<(), FormatCode> {
        let view = root.root().ok_or(FormatCode::UnsupportedReadout)?;
        native_throwable_leaf_set_empty_stack_trace(view.shared_root);
        Ok(())
    }
    extern "C" {
        /// Consumes one distinct, non-null, owned failure from an original TWR close.
        /// root is a live View.shared_root. The caller guarantees no self-suppression or
        /// ownership cycle (a fresh close failure cannot reference the earlier read failure).
        /// This narrow internal entry does not implement the public invalid-argument path.
        pub fn native_throwable_suppress_close(root: *const c_void, failure: Cause);
        /// Transfers one description and nullable Native capture. The producer follows the
        /// original source order (capture BEFORE message). Does not capture/recapture.
        pub fn native_throwable_leaf_create(description: Description, trace: *mut c_void) -> *mut c_void;
        pub fn native_throwable_leaf_retain(leaf: *mut c_void);
        pub fn native_throwable_leaf_release(leaf: *mut c_void);
        pub fn native_throwable_leaf_view(leaf: *const c_void) -> View;
        /// Same live writable root and original non-null empty argument contract as above.
        pub fn native_throwable_leaf_set_empty_stack_trace(root: *const c_void);
        pub fn native_throwable_leaf_print(leaf: *const c_void,
            target: *const PrintStreamOrWriter) -> CallResult;
        /// Only for creators whose original class/message are valid Native UTF-8 (including
        /// a null message). The complete description must be available. No allocation or
        /// lossy replacement; do not register this capability for arbitrary UTF-16 messages.
        pub fn native_throwable_leaf_describe_utf8(leaf: *const c_void, context: *mut c_void, emit: Text);
        /// Original fatal-dump consumer, same UTF-8-origin contract. Includes the retained
        /// Native capture through its shared formatter, never Java class/source projections.
        pub fn native_throwable_leaf_dump_native_utf8(leaf: *const c_void, context: *mut c_void, emit: Text);
    }
}
