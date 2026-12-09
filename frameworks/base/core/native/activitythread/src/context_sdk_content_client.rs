// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Local Content SDK values and callbacks; no resolver cache or transport state is copied.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
#[path = "context_sdk_error.rs"]
mod error;
pub use error::{Error, copied_error, receive_reference, receive_complete, value_call, void_call, parcel_call};
use native_context_sdk_abi::{Complete, ObserverDispatch, ObserverRootFactory,
    Reference, ReferenceResult, Text};
use native_handler_runtime::{CallbackFailure, Handler};
use std::{ffi::c_void, sync::Arc};
/// Immutable URI spelling projected from the original StringUri owner.
#[derive(Clone)]
pub struct ContentUri { encoded:String, original:native_uri_client::Uri }
impl std::fmt::Debug for ContentUri {
    fn fmt(&self,f:&mut std::fmt::Formatter<'_>)->std::fmt::Result { f.debug_tuple("ContentUri").field(&self.encoded).finish() }
}
impl PartialEq for ContentUri { fn eq(&self,other:&Self)->bool { self.encoded==other.encoded } }
impl Eq for ContentUri {}
impl ContentUri {
    /// Original Uri.encode(String), preserving null and every UTF-16 input code unit.
    /// Percent encoding and charset replacement are performed only by the Uri owner.
    pub fn encode(value: Option<&[u16]>) -> Result<Option<String>, Error> {
        extern "C" {
            fn native_uri_sdk_encode(input: native_context_sdk_abi::Utf16, present: bool,
                parcel: *mut c_void, receive: Complete, out: *mut c_void);
        }
        let units = value.unwrap_or(&[]);
        value_call(|parcel, receive, out| unsafe {
            native_uri_sdk_encode(native_context_sdk_abi::Utf16 {
                data: units.as_ptr(), len: units.len(),
            }, value.is_some(), parcel, receive, out)
        })
    }
    /// Original non-null Uri.parse, without content-only normalization or validation.
    pub fn parse(value: impl Into<String>) -> Result<Self, Error> {
        let value = value.into();
        let original=native_uri_client::Uri::parse(Some(&value.to_utf16_vec()))
            .map_err(Error::Original)?;
        Ok(Self{encoded:value,original})
    }
    /// Exact encoded URI spelling.
    pub fn encoded(&self) -> &str { &self.encoded }
    /// The SAME original immutable Uri used as the SettingsCache map key.
    pub fn original_uri(&self)->&native_uri_client::Uri { &self.original }
    /// Projects the transport spelling of an already-created original Uri. This
    /// does not call Uri.parse a second time or replace the retained Uri object.
    pub fn from_uri(uri: &native_uri_client::Uri) -> Result<Self, Error> {
        String::from_utf16(&uri.spelling().map_err(Error::Original)?)
            .map(|encoded|Self{encoded,original:uri.clone()})
            .map_err(|error| Error::Original(CallbackFailure::new(error)))
    }
    /// Original path segments from the Uri owner; decoding is never copied into this client.
    pub fn path_segments(&self) -> Result<Vec<Vec<u16>>, Error> {
        self.original.path_segments().map_err(Error::Original)
    }
}
/// Original complete ContentObserver change payload.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ContentObserverChange {
    /// Original selfChange flag.
    pub self_change: bool,
    /// Original collection, including an empty collection.
    pub uris: Vec<ContentUri>,
    /// Original change flags.
    pub flags: u32,
    /// Original callback user ID.
    pub user_id: i32,
}
type Changed = dyn Fn(ContentObserverChange) -> Result<(), CallbackFailure> + Send + Sync;
struct Callback(Arc<Changed>);
type RootFactory = dyn Fn() -> Result<Arc<Changed>, CallbackFailure> + Send + Sync;
struct Factory(Arc<RootFactory>);
/// Opaque original ContentObserver, not an APEX copy of mTransport or its lock.
pub struct NativeContentObserverTransport(native_application_abi::SharedReference);
impl NativeContentObserverTransport {
    /// Original ContentObserver(null): delivery remains on the incoming Binder thread.
    pub fn new_fallible_direct_original(callback: Arc<Changed>) -> Result<Arc<Self>, Error> {
        Self::construct(None, callback)
    }
    /// Original ContentObserver(handler): one dispatch post is performed by its Framework owner.
    pub fn new_fallible_handler(handler: Handler, callback: Arc<Changed>) -> Result<Arc<Self>, Error> {
        Self::construct(Some(handler), callback)
    }
    /// Original null-Handler observer whose resident factory has only inward edges.
    /// A real escaping native Binder and every accepted direct call root the complete
    /// same subclass; releaseContentObserver clears that generation, not already accepted work.
    /// The actual Application's resident operations keep APP code mapped through release return.
    pub fn new_fallible_direct_rooted(factory: Arc<RootFactory>, source: &Reference)
        -> Result<Arc<Self>, Error> {
        Self::rooted(None, factory, source)
    }
    /// Original ContentObserver(handler), preserving its same Handler and
    /// inward factory. The factory acquires the complete enclosing object
    /// before transport publication/queue acceptance. source separately keeps
    /// callback code resident through final factory/dispatch foreign release.
    pub fn new_fallible_handler_rooted(handler: Handler, factory: Arc<RootFactory>,
        source: &Reference) -> Result<Arc<Self>, Error> {
        Self::rooted(Some(handler), factory, source)
    }
    fn rooted(handler: Option<Handler>, factory: Arc<RootFactory>, source: &Reference)
        -> Result<Arc<Self>, Error> {
        // API: C:android.database.ContentObserver#<init>(android.os.Handler)
        unsafe extern "C" fn retain(owner: *const c_void) { Arc::increment_strong_count(owner.cast::<Factory>()); }
        // API: C:android.database.ContentObserver#<init>(android.os.Handler)
        unsafe extern "C" fn release(owner: *const c_void) { drop(Arc::from_raw(owner.cast::<Factory>())); }
        // API: C:android.database.ContentObserver#<init>(android.os.Handler)
        unsafe extern "C" fn create(owner: *const c_void, output: *mut ObserverDispatch) -> *mut c_void {
            match ((*owner.cast::<Factory>()).0)() {
                Ok(callback) => { output.write(NativeContentObserverTransport::callback_dispatch(callback)); std::ptr::null_mut() },
                Err(failure) => failure.into_owned_handle(),
            }
        }
        let factory = ObserverRootFactory { object: unsafe { native_application_abi::SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(Arc::new(Factory(factory))).cast(), retain, release,
        )) }, create };
        Self::allocate(handler, std::ptr::null(), &factory, source)
    }
    fn callback_dispatch(callback: Arc<Changed>) -> ObserverDispatch {
        // API: C:android.database.ContentObserver#<init>(android.os.Handler)
        unsafe extern "C" fn retain(owner: *const c_void) { Arc::increment_strong_count(owner.cast::<Callback>()); }
        // API: C:android.database.ContentObserver#<init>(android.os.Handler)
        unsafe extern "C" fn release(owner: *const c_void) { drop(Arc::from_raw(owner.cast::<Callback>())); }
        // API: M:android.database.ContentObserver#onChange(boolean,java.util.Collection<android.net.Uri>,int)
        unsafe extern "C" fn changed(owner: *const c_void, raw: *mut c_void) -> *mut c_void {
            use binder::binder_impl::BorrowedParcel;
            let parcel = BorrowedParcel::from_raw(raw.cast()).expect("original observer Parcel");
            let value = (|| -> Result<(bool,Vec<String>,i32,i32), binder::StatusCode> {
                parcel.set_data_position(0)?;
                let self_change = parcel.read()?;
                let uris: Vec<String> = parcel.read()?;
                let flags: i32 = parcel.read()?;
                let user_id = parcel.read()?;
                Ok((self_change,uris,flags,user_id))
            })();
            let result = match value {
                Ok((self_change,uris,flags,user_id)) => {
                    let uris=uris.into_iter().map(ContentUri::parse)
                        .collect::<Result<Vec<_>,_>>().map_err(Error::into_callback_failure);
                    match uris{Ok(uris)=>((*owner.cast::<Callback>()).0)(ContentObserverChange{
                        self_change,uris,flags:flags as u32,user_id}),Err(original)=>Err(original)}
                },
                Err(error) => Err(native_binder_failure_sdk::status_to_callback_failure(error.into())),
            };
            result.err().map_or(std::ptr::null_mut(), CallbackFailure::into_owned_handle)
        }
        ObserverDispatch { object: unsafe { native_application_abi::SharedReference::from_owned(Reference::from_raw_parts(
            Arc::into_raw(Arc::new(Callback(callback))).cast(), retain, release,
        )) }, changed }
    }
    fn construct(handler: Option<Handler>, callback: Arc<Changed>) -> Result<Arc<Self>, Error> {
        let dispatch = Self::callback_dispatch(callback);
        Self::allocate(handler, &dispatch, std::ptr::null(), std::ptr::null())
    }
    fn allocate(handler: Option<Handler>, dispatch: *const ObserverDispatch,
        factory: *const ObserverRootFactory, source: *const Reference) -> Result<Arc<Self>, Error> {
        let mut result: Option<Result<Option<Reference>, Error>> = None;
        unsafe { native_context_sdk_content_observer_new(handler.map_or(std::ptr::null(),
            Handler::into_owned_native_handle), dispatch, factory, source, receive_reference,
            (&mut result as *mut Option<Result<Option<Reference>, Error>>).cast()); }
        result.expect("synchronous observer constructor")?
            // ContentObserver's actual Binder transport and callback factory are synchronized.
            .map(|reference| Arc::new(Self(unsafe {
                native_application_abi::SharedReference::from_owned(reference)
            })))
            .ok_or_else(|| Error::Framework(binder::StatusCode::UNEXPECTED_NULL.into()))
    }
}
/// Retained original ContentService Binder; no endpoint Rust trait crosses this boundary.
#[derive(Clone)]
pub struct ContentService(binder::SpIBinder);
/// Stateless lease of the original Context's ContentResolver C object.
pub struct ContentResolver(native_content_resolver_abi::Resolver);
unsafe impl Send for ContentResolver {}
unsafe impl Sync for ContentResolver {}
impl Clone for ContentResolver {
    fn clone(&self) -> Self { unsafe { (self.0.retain)(self.0.data); } Self(self.0) }
}
impl Drop for ContentResolver {
    fn drop(&mut self) { unsafe { (self.0.release)(self.0.data); } }
}
/// Returns this same Context's original resolver, retaining its original provider map.
pub fn content_resolver(context: &native_application_abi::Context) -> Result<ContentResolver, Error> {
        // API: M:android.content.Context#getContentResolver()
        unsafe extern "C" fn receive(out: *mut c_void, resolver: native_content_resolver_abi::Resolver) {
            *out.cast::<Option<ContentResolver>>() = Some(ContentResolver(resolver));
        }
        let (mut resolver, mut error) = (None, std::ptr::null_mut());
        let code = unsafe { (context.content_resolver)(context.object.as_ptr(),
            (&mut resolver as *mut Option<ContentResolver>).cast(), receive,
            &mut error) };
        if !error.is_null() {
            // Any simultaneously returned resolver retires normally; the single failure
            // lease is adopted unchanged, including actual absent-base NPE and Native gaps.
            return Err(Error::Original(unsafe { CallbackFailure::from_owned_handle(error) }));
        }
        if code != 0 { return Err(Error::Original(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "Context resolver failed without its owned failure")))); }
        resolver.ok_or_else(|| Error::Original(CallbackFailure::new(std::io::Error::new(
            std::io::ErrorKind::Other, "Context resolver success omitted its original reference"))))
}
impl ContentResolver {
    /// Independent SDK lease of this same Context-issued resolver. Both SDK
    /// projections delegate to the original owner; no provider state is copied.
    pub fn resolver_client(&self) -> native_content_resolver_sdk::ContentResolverClient {
        unsafe {
            (self.0.retain)(self.0.data);
            native_content_resolver_sdk::ContentResolverClient::from_owned(self.0)
        }
    }
    /// Retains the same Context-issued resolver reference and its original operations.
    /// This wrapper neither creates another resolver nor reads a private Rust layout.
    pub fn from_sdk_reference(resolver: &native_content_resolver_sdk::ContentResolverClient) -> Self {
        let reference = resolver.as_c_reference();
        unsafe { (reference.retain)(reference.data); }
        Self(reference)
    }
    /// Original Cursor.setNotificationUri stores this same resolver and original Uri.
    /// Framework's AbstractCursor owns the self-observer and registration/close ordering.
    pub fn set_cursor_notification_uri(&self, cursor: &native_database_cursor_client::Cursor,
        uri: &native_uri_client::Uri) -> Result<(), native_database_cursor_client::CursorError> {
        cursor.set_notification_uri(&self.0, uri.as_reference())
    }
    /// Original default registration overload: routing user and constructor-captured
    /// targetSdkVersion come from this same resolver, not caller-supplied constants.
    pub fn register_content_observer(&self, uri: &ContentUri, descendants: bool,
        observer: Arc<NativeContentObserverTransport>) -> Result<(), Error> {
        void_call(|receive, output| unsafe {
            native_context_sdk_content_register_default(self.0.data,
                Text::required(uri.encoded()), descendants, observer.0.as_ptr(), receive, output)
        })
    }
    /// Original explicit-int-user overload. This same resolver supplies its captured
    /// target SDK, while the original passed user (including sentinels) stays unchanged.
    pub fn register_content_observer_for_user(&self, uri: &ContentUri, descendants: bool,
        observer: Arc<NativeContentObserverTransport>, user: i32) -> Result<(), Error> {
        void_call(|receive, output| unsafe {
            native_context_sdk_content_register_user(self.0.data,
                Text::required(uri.encoded()), descendants, observer.0.as_ptr(), user, receive, output)
        })
    }
    /// Existing process-shared ContentResolver service lookup, at this original caller's point.
    pub fn retained_service(&self) -> Result<ContentService, Error> {
        let mut failure = std::ptr::null_mut();
        let service = unsafe { binder::unstable_api::new_spibinder(
            native_content_resolver_get_service(&mut failure)) };
        if !failure.is_null() { return Err(Error::Original(unsafe {
            CallbackFailure::from_owned_handle(failure)
        })); }
        service.map(ContentService).ok_or_else(|| Error::Framework(binder::StatusCode::UNEXPECTED_NULL.into()))
    }
    /// Retained observer registration; a later error does not undo accepted earlier registrations.
    pub fn register_retained_content_observer(&self, service: &ContentService, uri: &ContentUri,
        descendants: bool, observer: Arc<NativeContentObserverTransport>, user: i32, target: i32)
        -> Result<bool, Error> {
        value_call(|parcel, receive, output| unsafe {
            native_context_sdk_content_register(self.0.data, service.0.as_raw(),
                Text::required(uri.encoded()), descendants, observer.0.as_ptr(), user, target,
                parcel, receive, output)
        })
    }
    /// Detaches the same original transport before IPC; failure does not recreate it.
    pub fn unregister_content_observer(&self, observer: &Arc<NativeContentObserverTransport>) -> Result<(), Error> {
        void_call(|receive, output| unsafe {
            native_context_sdk_content_unregister(self.0.data, std::ptr::null_mut(),
                observer.0.as_ptr(), receive, output)
        })
    }
    /// Existing caller-selected service variant; the borrowed Binder remains selected.
    /// This does not perform a second service lookup or construct another transport.
    pub fn unregister_retained_content_observer(&self, service: &ContentService,
        observer: &Arc<NativeContentObserverTransport>) -> Result<(), Error> {
        void_call(|receive, output| unsafe {
            native_context_sdk_content_unregister(self.0.data, service.0.as_raw(),
                observer.0.as_ptr(), receive, output)
        })
    }
}
extern "C" {
    fn native_context_sdk_content_observer_new(handler: *const c_void, dispatch: *const ObserverDispatch,
        factory: *const ObserverRootFactory, source: *const Reference,
        receive: ReferenceResult, output: *mut c_void);
    fn native_content_resolver_get_service(failure: *mut *mut c_void) -> *mut binder::unstable_api::AIBinder;
    fn native_context_sdk_content_register_default(resolver: *const c_void,
        uri: Text, descendants: bool, observer: *const c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_content_register_user(resolver: *const c_void,
        uri: Text, descendants: bool, observer: *const c_void, user: i32,
        receive: Complete, output: *mut c_void);
    fn native_context_sdk_content_register(resolver: *const c_void, service: *mut binder::unstable_api::AIBinder,
        uri: Text, descendants: bool, observer: *const c_void, user: i32, target: i32,
        parcel: *mut c_void, receive: Complete, output: *mut c_void);
    fn native_context_sdk_content_unregister(resolver: *const c_void, service: *mut binder::unstable_api::AIBinder,
        observer: *const c_void, receive: Complete, output: *mut c_void);
}

/// Same original LoadedApk ApplicationInfo targetSdk read, without Resources or manager SDKs.
pub fn application_target_sdk(context: &native_application_abi::Context) -> Result<i32, Error> {
    extern "C" { fn native_context_sdk_application_target_sdk(context: *const c_void,
        parcel: *mut c_void, receive: Complete, output: *mut c_void); }
    value_call(|parcel, receive, output| unsafe {
        native_context_sdk_application_target_sdk(context.object.as_ptr(), parcel, receive, output)
    })
}
