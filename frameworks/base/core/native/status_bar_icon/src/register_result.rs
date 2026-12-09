// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original RegisterStatusBarResult: snapshot map, shared array fields and the
//! complete ordered Parcelable body. StatusBarManagerService retains UI authority;
//! this immutable record owns only the values returned by registerStatusBar.
#[cfg(native_framework_libcore)]
use crate::native_binder_failure_sdk;
use super::{StatusBarIconReference, CREATOR};
use binder::{binder_impl::BorrowedParcel, SpIBinder};
use binder::unstable_api::AsNative;
use crate::native_appearance_region::AppearanceRegion;
use crate::native_array_map_sdk_owner::original::ArrayMap;
use native_binder_death::proxy;
use native_handler_runtime::CallbackFailure;
use native_java_lang_string_sdk::Utf16String;
use crate::native_letterbox_details::LetterboxDetails;
use crate::native_parcel_owner::{parcel::Parcel, typed, value::{self, ParcelableCreatorMatch}};
use std::sync::Arc;

/// Actual ArrayMap<String, StatusBarIcon>, preserving its shared storage/ordering.
pub type IconMap = ArrayMap<Utf16String, StatusBarIconReference>;
/// Same fixed-length reference array. Elements and the Rects inside each value
/// remain mutable/aliased; constructors retain the actual array rather than clone it.
pub type ReferenceArray<T> = value::ParcelableArray<Arc<T>>;

/// Original public final fields. The map constructor copies entries; the two
/// array references and each icon/Binder object retain their original identities.
/// Holding table: icons / owned independent map / snapshot entries / record end;
/// appearance_regions, letterbox_details / shared arrays / original input arrays /
/// last alias; ime_token / same Binder / original IME token / last alias;
/// package_name / immutable value / original package UTF-16 / record end.
pub struct RegisterStatusBarResult {
    /// Independent copy of the registration-time compact icon map.
    pub icons: IconMap,
    /// Original primary disabled flags.
    pub disabled_flags1: i32,
    /// Original default-display appearance bits.
    pub appearance: i32,
    /// Same nullable appearance-region array.
    pub appearance_regions: Option<ReferenceArray<AppearanceRegion>>,
    /// Original IME visibility bits.
    pub ime_window_vis: i32,
    /// Original IME back disposition.
    pub ime_back_disposition: i32,
    /// Original IME-switcher flag.
    pub show_ime_switcher: bool,
    /// Original secondary disabled flags.
    pub disabled_flags2: i32,
    /// Same nullable real IME Binder token.
    pub ime_token: Option<SpIBinder>,
    /// Original IME navbar-colour ownership flag.
    pub navbar_color_managed_by_ime: bool,
    /// Original system-bars behavior.
    pub behavior: i32,
    /// Original requested visible inset types.
    pub requested_visible_types: i32,
    /// Original nullable application package value.
    pub package_name: Option<Arc<[u16]>>,
    /// Original transient-bar inset types.
    pub transient_bar_types: i32,
    /// Same nullable letterbox-details array.
    pub letterbox_details: Option<ReferenceArray<LetterboxDetails>>,
}
impl RegisterStatusBarResult {
    /// Reference to this same original record for Android API SDK consumers.
    pub fn as_reference(self: &Arc<Self>) -> native_application_abi::Reference {
        super::register_sdk::reference(self.clone())
    }
    /// Original constructor: independent ArrayMap copy first, then field assignment.
    pub fn new(icons: Option<&IconMap>, disabled_flags1: i32, appearance: i32,
        appearance_regions: Option<ReferenceArray<AppearanceRegion>>, ime_window_vis: i32,
        ime_back_disposition: i32, show_ime_switcher: bool, disabled_flags2: i32,
        ime_token: Option<SpIBinder>, navbar_color_managed_by_ime: bool, behavior: i32,
        requested_visible_types: i32, package_name: Option<Arc<[u16]>>, transient_bar_types: i32,
        letterbox_details: Option<ReferenceArray<LetterboxDetails>>) -> Result<Self, CallbackFailure> {
        let copied_icons = IconMap::new_empty();
        if let Some(icons) = icons { copied_icons.put_all_array_map(Some(icons))?; }
        Ok(Self { icons: copied_icons, disabled_flags1, appearance, appearance_regions,
            ime_window_vis, ime_back_disposition, show_ime_switcher, disabled_flags2, ime_token,
            navbar_color_managed_by_ime, behavior, requested_visible_types, package_name,
            transient_bar_types, letterbox_details })
    }
    /// Original CREATOR reads all fields before invoking the copying constructor.
    /// The temporary Parcel holder borrows the same AParcel; it owns no second buffer.
    pub fn from_parcel(source: &BorrowedParcel<'_>) -> Result<Self, CallbackFailure> {
        // Binder reads have a shared input view and an interior mutable cursor.
        // This scoped view is used only by the original reads below; it neither
        // writes/appends data nor escapes into an independently reentrant call.
        let mut view = unsafe { BorrowedParcel::from_raw(source.as_native().cast_mut()) }
            .expect("live Binder input");
        let mut parcel = Parcel::obtain_holder(&mut view)?;
        let icons = typed::create_typed_array_map(&mut parcel, Some(&CREATOR))?;
        let (disabled1, appearance, regions, ime_vis, ime_back, switcher, disabled2, token,
            ime_color, behavior, requested, package, transient, letterbox) = parcel.with_borrowed(|source| {
            let disabled1 = proxy::read_int(source);
            let appearance = proxy::read_int(source);
            let regions = value::read_parcelable_array(source, REGION_CLASS, region_creator)?;
            let ime_vis = proxy::read_int(source);
            let ime_back = proxy::read_int(source);
            let switcher = proxy::read_int(source) != 0;
            let disabled2 = proxy::read_int(source);
            let token = proxy::read_strong_binder(source);
            let ime_color = proxy::read_int(source) != 0;
            let behavior = proxy::read_int(source);
            let requested = proxy::read_int(source);
            let package = proxy::read_string16_original(source)?.map(Arc::from);
            let transient = proxy::read_int(source);
            let letterbox = value::read_parcelable_array(source, LETTERBOX_CLASS, letterbox_creator)?;
            Ok::<_, CallbackFailure>((disabled1, appearance, regions, ime_vis, ime_back, switcher,
                disabled2, token, ime_color, behavior, requested, package, transient, letterbox))
        })?;
        Self::new(icons.as_ref(), disabled1, appearance, regions, ime_vis, ime_back, switcher,
            disabled2, token, ime_color, behavior, requested, package, transient, letterbox)
    }
    /// Original writeToParcel flags/order: typed ArrayMap first; AppearanceRegion
    /// Parcelable array uses zero flags; LetterboxDetails array uses caller flags.
    pub fn write_to_parcel(&self, destination: &mut BorrowedParcel<'_>, flags: i32)
        -> Result<(), CallbackFailure> {
        let mut parcel = Parcel::obtain_holder(destination)?;
        typed::write_typed_array_map(&mut parcel, Some(&self.icons), flags,
            &|icon, parcel, flags| parcel.with_borrowed(|native| icon.object().write_to_parcel(native, flags)))?;
        parcel.with_borrowed(|destination| {
            let write_int = proxy::write_int;
            let original = native_binder_failure_sdk::status_to_callback_failure;
            write_int(destination, self.disabled_flags1).map_err(original)?;
            write_int(destination, self.appearance).map_err(original)?;
            value::write_parcelable_array(destination, self.appearance_regions.as_ref(), REGION_CLASS, 0,
                |region, destination, flags| region.write_to_parcel(destination, flags))?;
            write_int(destination, self.ime_window_vis).map_err(original)?;
            write_int(destination, self.ime_back_disposition).map_err(original)?;
            write_int(destination, i32::from(self.show_ime_switcher)).map_err(original)?;
            write_int(destination, self.disabled_flags2).map_err(original)?;
            native_binder_failure_sdk::write_strong_binder(destination, self.ime_token.as_ref())?;
            write_int(destination, i32::from(self.navbar_color_managed_by_ime)).map_err(original)?;
            write_int(destination, self.behavior).map_err(original)?;
            write_int(destination, self.requested_visible_types).map_err(original)?;
            proxy::write_string16(destination, self.package_name.as_deref()).map_err(original)?;
            write_int(destination, self.transient_bar_types).map_err(original)?;
            value::write_parcelable_array(destination, self.letterbox_details.as_ref(), LETTERBOX_CLASS, flags,
                |details, destination, flags| details.write_to_parcel(destination, flags))
        })
    }
    /// Original no-FD contents declaration.
    pub fn describe_contents(&self) -> i32 { 0 }
}

const REGION_CLASS: &str = "com.android.internal.view.AppearanceRegion";
const LETTERBOX_CLASS: &str = "com.android.internal.statusbar.LetterboxDetails";
fn is_name(units: &[u16], name: &str) -> bool { units.iter().copied().eq(name.encode_utf16()) }
fn known_other_class(name: &[u16]) -> bool {
    [REGION_CLASS, LETTERBOX_CLASS, "android.graphics.Rect", "android.os.UserHandle",
        "android.graphics.drawable.Icon", "com.android.internal.statusbar.StatusBarIcon"]
        .iter().any(|class| is_name(name, class))
}
fn read_region(source: &BorrowedParcel<'_>) -> Result<Arc<AppearanceRegion>, CallbackFailure> {
    AppearanceRegion::from_parcel(source).map(Arc::new)
}
fn read_letterbox(source: &BorrowedParcel<'_>) -> Result<Arc<LetterboxDetails>, CallbackFailure> {
    LetterboxDetails::from_parcel(source).map(Arc::new)
}
fn region_creator(name: &[u16]) -> ParcelableCreatorMatch<Arc<AppearanceRegion>> {
    if is_name(name, REGION_CLASS) { ParcelableCreatorMatch::Creator(read_region) }
    else if known_other_class(name) { ParcelableCreatorMatch::NotSubclass }
    else { ParcelableCreatorMatch::Unimplemented }
}
fn letterbox_creator(name: &[u16]) -> ParcelableCreatorMatch<Arc<LetterboxDetails>> {
    if is_name(name, LETTERBOX_CLASS) { ParcelableCreatorMatch::Creator(read_letterbox) }
    else if known_other_class(name) { ParcelableCreatorMatch::NotSubclass }
    else { ParcelableCreatorMatch::Unimplemented }
}
