// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! SliceProviderWrapper's platform callbacks on the original attached AndroidX subclass.
use super::{protocol, SliceProviderWrapper, Subclass};
use native_bundle_object_client::{Bundle, Parcelable, ParcelableList};
use native_content_provider_image_abi as image;
use native_content_types::{ContentArguments, ContentValue};
use native_handler_runtime::CallbackFailure;
use native_slice_provider_client::{SliceCallbackRequest, ON_BIND, ON_DESCENDANTS, ON_PERMISSION,
    ON_PINNED, ON_UNPINNED};
use native_throwable_sdk::{has_catch_membership, null_pointer_failure, CatchMembership};
use native_uri_client::Uri;
use std::{collections::BTreeMap, ffi::c_void, ptr};

type Result<T> = std::result::Result<T, CallbackFailure>;

/// Virtual hooks of the same original AndroidX provider instance after attachInfo.
pub trait SliceRequests: Subclass {
    /// onBindSlice's scoped supported specs, followed by SliceConvert.unwrap into this
    /// platform Parcelable. The per-call loan retires before platform StrictMode is restored.
    fn on_bind_slice(&self, uri: Option<&Uri>, supported: &ParcelableList)
        -> Result<Option<Parcelable>>;

    /// Permission request Slice from the subclass request and original platform fallback.
    fn permission_slice(&self, uri: &Uri, caller: Option<&[u16]>) -> Result<Parcelable>;

    /// Original empty base onSlicePinned.
    fn on_slice_pinned(&self, _uri: Option<&Uri>) -> Result<()> { Ok(()) }

    /// Original empty base onSliceUnpinned.
    fn on_slice_unpinned(&self, _uri: Option<&Uri>) -> Result<()> { Ok(()) }

    /// Original base onGetSliceDescendants returns an empty collection.
    fn slice_descendants(&self, _uri: Option<&Uri>) -> Result<Vec<Uri>> { Ok(Vec::new()) }
}

impl<B: SliceRequests> SliceProviderWrapper<B> {
    /// Original super.call with this attached wrapper's virtual callback. The superclass receives
    /// the real Binder caller and validates each embedded Uri before this dispatch runs.
    /// # Safety
    /// The request/receiver are the live synchronous Provider image loans.
    pub unsafe fn call(&self, request: &image::Call, output: *mut c_void, receive: image::CallReceiver)
        -> Result<()> {
        self.superclass.call(request, output, receive, |callback, out, reply| {
            let values = self.dispatch_slice(callback)?;
            if let Some(values) = values.as_ref() {
                let view = image::BundleView::new(Some(values));
                let (values, values_len, has_values) = view.entries();
                reply(out, &image::CallResult { values, values_len, has_values, generation: 0 });
            } else {
                reply(out, ptr::null());
            }
            Ok(())
        })
    }

    unsafe fn dispatch_slice(&self, request: &SliceCallbackRequest) -> Result<Option<ContentArguments>> {
        let uri = request.uri.as_ref().map(Uri::from_reference);
        match request.operation {
            ON_BIND => {
                if request.specs.is_null() { return Err(null_pointer_failure()) }
                let specs = ParcelableList::from_borrowed(request.specs);
                let slice = match self.inner.business.on_bind_slice(uri.as_ref(), &specs) {
                    Ok(value) => value,
                    Err(error) if has_catch_membership(&error, CatchMembership::Exception) => {
                        let uri = uri.as_ref().ok_or_else(null_pointer_failure)?.spelling()?;
                        log_invalid(&uri, &error)?;
                        None
                    }
                    Err(error) => return Err(error),
                };
                Ok(Some(one_value("slice", slice.map_or(ContentValue::Null, ContentValue::Parcelable))))
            }
            ON_PERMISSION => {
                let uri = uri.as_ref().ok_or_else(null_pointer_failure)?;
                let value = self.inner.business.permission_slice(uri, request.package.borrowed())?;
                Ok(Some(one_value("slice", ContentValue::Parcelable(value))))
            }
            ON_PINNED | ON_UNPINNED => {
                let pinned = request.operation == ON_PINNED;
                if pinned {
                    self.inner.business.on_slice_pinned(uri.as_ref())?;
                } else {
                    self.inner.business.on_slice_unpinned(uri.as_ref())?;
                }
                self.update_pins(uri, pinned)?;
                Ok(None)
            }
            ON_DESCENDANTS => {
                let uris = self.inner.business.slice_descendants(uri.as_ref())?;
                let parcelables: Vec<_> = uris.iter().map(Uri::as_parcelable).collect();
                let slots: Vec<_> = parcelables.iter().map(Some).collect();
                let bundle = Bundle::new();
                bundle.put_parcelable_list(Some("slice_descendants"), Some(&slots))?;
                let list = bundle.get_parcelable_array_list(Some("slice_descendants"))?
                    .ok_or_else(null_pointer_failure)?;
                Ok(Some(one_value("slice_descendants", ContentValue::ParcelableList(list))))
            }
            _ => Err(protocol("invalid original SliceProvider callback")),
        }
    }

    fn update_pins(&self, uri: Option<Uri>, pinned: bool) -> Result<()> {
        let mut uris = self.inner.pinned_uris.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if uris.is_none() {
            let manager = self.manager.as_ref().ok_or_else(null_pointer_failure)?;
            *uris = Some(manager.pinned_slices()?);
        }
        let uris = uris.as_mut().expect("original pinned Slice list set");
        let key = uri.as_ref().map(Uri::spelling).transpose()?;
        let mut index = None;
        for (position, existing) in uris.iter().enumerate() {
            if existing.as_ref().map(Uri::spelling).transpose()? == key {
                index = Some(position);
                break;
            }
        }
        match (pinned, index) {
            (true, None) => uris.push(uri),
            (false, Some(index)) => { uris.remove(index); }
            _ => {}
        }
        Ok(())
    }
}

fn one_value(name: &str, value: ContentValue) -> ContentArguments {
    ContentArguments(BTreeMap::from([(name.to_owned(), value)]))
}

fn log_invalid(uri: &[u16], error: &CallbackFailure) -> Result<()> {
    let message = format!("Slice with URI {} is invalid.", String::from_utf16_lossy(uri));
    let result = if let Some(cause) = native_throwable_sdk::retained_cause(error) {
        unsafe { native_log_wtf::wtf_exception(native_log_output::MAIN,
            "SliceProviderWrapper", &message, cause) }
    } else {
        native_log_wtf::wtf_message(native_log_output::MAIN, "SliceProviderWrapper", &message)
    };
    result.map(|_| ()).map_err(|error| error.into_callback_failure())
}
