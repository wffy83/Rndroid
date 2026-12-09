// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Safe public ClipData and Item operations over Framework-owned references.

use super::{complete, Intent};
use native_application_abi::{Reference, SharedReference};
use native_handler_runtime::CallbackFailure;
use native_spannable_client::CharSequence;
use native_uri_abi::{Text, UriReference};
use native_uri_client::Uri;
use std::{ffi::c_void, mem::MaybeUninit, ptr};

/// The same original ClipData and its mutable item list.
#[derive(Clone)]
pub struct ClipData(SharedReference);

/// The same original ClipData.Item and its retained Intent and Uri.
#[derive(Clone)]
pub struct ClipItem(SharedReference);

impl ClipData {
    /// Original public constructor, with one initial Item and the declared MIME types.
    pub fn new(label: Option<&CharSequence>, mime_types: &[Option<&[u16]>], item: &ClipItem)
        -> Result<Self, CallbackFailure> {
        let mime_types: Vec<_> = mime_types.iter().map(|value| Text::new(*value)).collect();
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_clip_data_sdk_new(label.map_or(ptr::null(), |label| ptr::from_ref(label.as_reference())),
            mime_types.as_ptr(), mime_types.len(), item.0.as_reference(), output.as_mut_ptr()) })?;
        Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))
    }

    /// Original addItem. Existing Intent and ClipData aliases see the appended item.
    pub fn add_item(&self, item: &ClipItem) -> Result<(), CallbackFailure> {
        complete(unsafe { native_clip_data_sdk_add_item(self.0.as_reference(), item.0.as_reference()) })
    }

    /// Original getItemCount on the current item list.
    pub fn item_count(&self) -> Result<i32, CallbackFailure> {
        let mut count = 0;
        complete(unsafe { native_clip_data_sdk_item_count(self.0.as_reference(), &mut count) })?;
        Ok(count)
    }

    /// Original getItemAt, retaining the selected item through subsequent list changes.
    pub fn item_at(&self, index: i32) -> Result<ClipItem, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_clip_data_sdk_item_at(self.0.as_reference(), index, output.as_mut_ptr()) })?;
        Ok(ClipItem(unsafe { SharedReference::from_owned(output.assume_init()) }))
    }
}

impl ClipItem {
    /// Original public Item constructor. The owner enforces HTML's plain-text companion.
    pub fn new(text: Option<&CharSequence>, html: Option<&[u16]>, intent: Option<&Intent>,
        uri: Option<&Uri>) -> Result<Self, CallbackFailure> {
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_clip_item_sdk_new(text.map_or(ptr::null(), |text| ptr::from_ref(text.as_reference())),
            Text::new(html), intent.map_or(ptr::null(), |intent| ptr::from_ref(intent.as_reference())),
            uri.map_or(ptr::null(), |uri| ptr::from_ref(uri.as_reference())), output.as_mut_ptr()) })?;
        Ok(Self(unsafe { SharedReference::from_owned(output.assume_init()) }))
    }

    /// Original getIntent. Mutating it changes the same nested Intent observed by this Item.
    pub fn intent(&self) -> Result<Option<Intent>, CallbackFailure> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_clip_item_sdk_intent(self.0.as_reference(), &mut present, output.as_mut_ptr()) })?;
        Ok(present.then(|| unsafe { Intent::from_owned_reference(output.assume_init()) }))
    }

    /// Original getUri, retaining the same nullable Uri.
    pub fn uri(&self) -> Result<Option<Uri>, CallbackFailure> {
        let mut present = false;
        let mut output = MaybeUninit::<UriReference>::uninit();
        complete(unsafe { native_clip_item_sdk_uri(self.0.as_reference(), &mut present, output.as_mut_ptr()) })?;
        Ok(present.then(|| Uri::from_reference(&unsafe { output.assume_init() })))
    }
}

impl Intent {
    /// Original nullable setClipData. The receiver retains the same mutable clip object.
    pub fn set_clip_data(&self, clip: Option<&ClipData>) -> Result<(), CallbackFailure> {
        complete(unsafe { native_intent_sdk_set_clip_data(self.as_reference(),
            clip.map_or(ptr::null(), |clip| clip.0.as_reference())) })
    }

    /// Original getClipData, preserving aliases and the null/empty distinction.
    pub fn clip_data(&self) -> Result<Option<ClipData>, CallbackFailure> {
        let mut present = false;
        let mut output = MaybeUninit::uninit();
        complete(unsafe { native_intent_sdk_clip_data(self.as_reference(), &mut present, output.as_mut_ptr()) })?;
        Ok(present.then(|| ClipData(unsafe { SharedReference::from_owned(output.assume_init()) })))
    }

    /// Original putExtra with a Uri Parcelable, including a present null value.
    pub fn put_uri_extra(&self, name: &str, uri: Option<&Uri>) -> Result<&Self, CallbackFailure> {
        complete(unsafe { native_intent_sdk_put_uri_extra(self.as_reference(), name.as_ptr(), name.len(),
            uri.map_or(ptr::null(), |uri| ptr::from_ref(uri.as_reference()))) })?;
        Ok(self)
    }

    /// Original putParcelableArrayListExtra for a nullable list of Uri values.
    pub fn put_uri_array_list_extra(&self, name: &str, uris: Option<&[Option<&Uri>]>)
        -> Result<&Self, CallbackFailure> {
        let arguments: Vec<_> = uris.unwrap_or_default().iter().map(|value|
            value.map_or(ptr::null(), |uri| ptr::from_ref(uri.as_reference()))).collect();
        complete(unsafe { native_intent_sdk_put_uri_list_extra(self.as_reference(), name.as_ptr(), name.len(),
            arguments.as_ptr(), arguments.len(), uris.is_some()) })?;
        Ok(self)
    }
}

extern "C" {
    fn native_clip_data_sdk_new(label: *const Reference, mime_types: *const Text, count: usize,
        item: *const Reference, output: *mut Reference) -> *mut c_void;
    fn native_clip_item_sdk_new(text: *const Reference, html: Text, intent: *const Reference,
        uri: *const UriReference, output: *mut Reference) -> *mut c_void;
    fn native_clip_data_sdk_add_item(clip: *const Reference, item: *const Reference) -> *mut c_void;
    fn native_clip_data_sdk_item_count(clip: *const Reference, count: *mut i32) -> *mut c_void;
    fn native_clip_data_sdk_item_at(clip: *const Reference, index: i32, output: *mut Reference) -> *mut c_void;
    fn native_clip_item_sdk_intent(item: *const Reference, present: *mut bool, output: *mut Reference) -> *mut c_void;
    fn native_clip_item_sdk_uri(item: *const Reference, present: *mut bool, output: *mut UriReference) -> *mut c_void;
    fn native_intent_sdk_set_clip_data(intent: *const Reference, clip: *const Reference) -> *mut c_void;
    fn native_intent_sdk_clip_data(intent: *const Reference, present: *mut bool, output: *mut Reference) -> *mut c_void;
    fn native_intent_sdk_put_uri_extra(intent: *const Reference, name: *const u8, length: usize,
        uri: *const UriReference) -> *mut c_void;
    fn native_intent_sdk_put_uri_list_extra(intent: *const Reference, name: *const u8, length: usize,
        uris: *const *const UriReference, count: usize, present: bool) -> *mut c_void;
}
