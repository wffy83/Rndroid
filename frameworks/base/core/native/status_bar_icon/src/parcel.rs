// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original StatusBarIcon Parcelable fields, header kinds and mutation order.
use super::*;
use binder::binder_impl::BorrowedParcel;
use native_binder_death::proxy;
use crate::native_parcel_owner::value::{self, ParcelableCreatorMatch};
use crate::native_parcel_owner::parcelable::Creator as ParcelableCreator;
use crate::native_parcel_owner::parcel::Parcel;

const ICON_CLASS: &str = "android.graphics.drawable.Icon";
const USER_CLASS: &str = "android.os.UserHandle";
const STATUS_ICON_CLASS: &str = "com.android.internal.statusbar.StatusBarIcon";

fn is_name(units: &[u16], name: &str) -> bool { units.iter().copied().eq(name.encode_utf16()) }
fn icon_creator(name: &[u16]) -> ParcelableCreatorMatch<Arc<Icon>> {
    if is_name(name, ICON_CLASS) { ParcelableCreatorMatch::Creator(Icon::read_from_parcel) }
    else if is_name(name, USER_CLASS) || is_name(name, STATUS_ICON_CLASS) { ParcelableCreatorMatch::NotSubclass }
    else { ParcelableCreatorMatch::Unimplemented }
}
fn read_user(source: &BorrowedParcel<'_>) -> Result<Arc<UserHandle>, CallbackFailure> {
    UserHandle::from_parcel(&mut &*source)
}
fn user_creator(name: &[u16]) -> ParcelableCreatorMatch<Arc<UserHandle>> {
    if is_name(name, USER_CLASS) { ParcelableCreatorMatch::Creator(read_user) }
    else if is_name(name, ICON_CLASS) || is_name(name, STATUS_ICON_CLASS) { ParcelableCreatorMatch::NotSubclass }
    else { ParcelableCreatorMatch::Unimplemented }
}

impl StatusBarIcon {
    /// Original Parcel constructor: field initializers precede readFromParcel;
    /// this does not call the resource-package-repair constructor.
    pub fn from_parcel(source: &BorrowedParcel<'_>) -> Result<Arc<Self>, CallbackFailure> {
        let value = Arc::new(Self { fields: Mutex::new(Fields { user: None, package: None,
            icon: None, icon_level: 0, visible: true, number: 0, content_description: None }) });
        value.read_from_parcel(source)?;
        Ok(value)
    }
    /// Original incremental field replacement. A failing later read leaves the
    /// successfully committed prefix on an existing object; no atomic snapshot replaces it.
    /// Old object finalizers run outside the extra Native field borrow.
    pub fn read_from_parcel(&self, source: &BorrowedParcel<'_>) -> Result<(), CallbackFailure> {
        let icon = value::read_parcelable(source, ICON_CLASS, icon_creator)?;
        let retired = std::mem::replace(&mut lock(&self.fields).icon, icon);
        drop(retired);
        let package = proxy::read_string16_original(source)?.map(Arc::from);
        let retired = std::mem::replace(&mut lock(&self.fields).package, package);
        drop(retired);
        let user = value::read_parcelable(source, USER_CLASS, user_creator)?;
        let retired = std::mem::replace(&mut lock(&self.fields).user, user);
        drop(retired);
        lock(&self.fields).icon_level = proxy::read_int(source);
        lock(&self.fields).visible = proxy::read_int(source) != 0;
        lock(&self.fields).number = proxy::read_int(source);
        let description = crate::native_text_utils::parcel::read_char_sequence(source)?;
        let retired = std::mem::replace(&mut lock(&self.fields).content_description, description);
        drop(retired);
        Ok(())
    }
    /// Original writeToParcel: nullable class-name headers for Icon and UserHandle,
    /// then level/visibility/number and TextUtils CharSequence. Nested flags are zero.
    pub fn write_to_parcel(&self, destination: &mut BorrowedParcel<'_>, _flags: i32)
        -> Result<(), CallbackFailure> {
        let icon = lock(&self.fields).icon.clone();
        value::write_parcelable(destination, icon.as_deref(), ICON_CLASS, 0,
            |icon, parcel, flags| icon.write_to_parcel(parcel, flags))?;
        let package = lock(&self.fields).package.clone();
        proxy::write_string16(destination, package.as_deref())
            .map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let user = lock(&self.fields).user.clone();
        value::write_parcelable(destination, user.as_deref(), USER_CLASS, 0,
            |user, parcel, flags| user.write_to_parcel(parcel, flags)
                .map_err(native_binder_failure_sdk::status_to_callback_failure))?;
        let level = lock(&self.fields).icon_level;
        proxy::write_int(destination, level).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let visible = self.visible();
        proxy::write_int(destination, i32::from(visible)).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let number = lock(&self.fields).number;
        proxy::write_int(destination, number).map_err(native_binder_failure_sdk::status_to_callback_failure)?;
        let description = lock(&self.fields).content_description.clone();
        crate::native_text_utils::parcel::write_char_sequence(description.as_ref(), destination, 0)
    }
}

/// Original class-owned StatusBarIcon.CREATOR; no dynamic creator registry.
pub struct Creator;
/// Same original public singleton, with no instance state.
pub const CREATOR: Creator = Creator;
impl ParcelableCreator<BorrowedParcel<'_>> for Creator {
    type Value = Arc<StatusBarIcon>;
    type Array = Vec<Option<Arc<StatusBarIcon>>>;
    type Error = CallbackFailure;
    fn create_from_parcel(&self, source: &mut BorrowedParcel<'_>) -> Result<Self::Value, Self::Error> {
        StatusBarIcon::from_parcel(source)
    }
    fn new_array(&self, size: i32) -> Result<Self::Array, Self::Error> {
        if size < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
            &size.to_string().encode_utf16().collect::<Vec<_>>()))); }
        let mut output = Vec::new();
        output.try_reserve_exact(size as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        output.resize_with(size as usize, || None);
        Ok(output)
    }
}

/// The same declaring CREATOR for Parcel's typed ArrayMap API, retaining actual
/// class references in the original compact-map owner rather than copying fields.
impl<'p> ParcelableCreator<Parcel<'p>> for Creator {
    type Value = StatusBarIconReference;
    type Array = Vec<Option<StatusBarIconReference>>;
    type Error = CallbackFailure;
    fn create_from_parcel(&self, source: &mut Parcel<'p>) -> Result<Self::Value, Self::Error> {
        source.with_borrowed(|source| StatusBarIcon::from_parcel(source)).map(StatusBarIconReference::new)
    }
    fn new_array(&self, size: i32) -> Result<Self::Array, Self::Error> {
        if size < 0 { return Err(native_throwable_sdk::negative_array_size_message(Some(
            &size.to_string().encode_utf16().collect::<Vec<_>>()))); }
        let mut output = Vec::new();
        output.try_reserve_exact(size as usize).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        output.resize_with(size as usize, || None);
        Ok(output)
    }
}
