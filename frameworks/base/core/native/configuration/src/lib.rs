// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/core/java/android/content/res/Configuration.java
// Copyright (C) 2008 The Android Open Source Project

//! Configuration values and API-34 delta application. This is not AssetManager's projection.

#[cfg(native_framework_libcore)]
use crate::native_floating_decimal as native_float_client;

#[cfg(native_framework_libcore)]
use crate::native_proto_input;
#[cfg(not(native_framework_libcore))]
extern crate self as native_configuration;
#[cfg(not(native_framework_libcore))]
extern crate native_activity_thread_package_manager;
#[cfg(not(native_framework_libcore))]
extern crate native_log_output;
#[cfg(not(native_framework_libcore))]
extern crate native_proto_output;
#[cfg(not(native_framework_libcore))]
extern crate native_rect;
#[cfg(not(native_framework_libcore))]
extern crate native_window_configuration;

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_locale_list_client::LocaleList;
use crate::native_window_configuration::WindowConfiguration;

mod reference;
/// Same-object SDK reference for Configuration's original constructor/callback lifetime.
pub use reference::{fix_up_locale_list_from_fields,diff_field_sources_original,ConfigurationFieldAccess,diagnostic_text_from_fields,equals_fields_original,set_to_fields_original,update_from_fields_original,update_from_field_sources_original,ConfigurationValueFields,copy_value_from_fields_original,ConfigurationBoundsReference, ConfigurationReference};
/// Stateless APP SDK reference; its fields remain in this original owner.
pub use native_configuration_client::Configuration as ConfigurationSdkReference;
mod merged;
/// Original global, override and merged values at Activity configuration transactions.
pub use merged::MergedConfiguration;

/// Failure of Configuration's persisted Proto writer. A locale-owner failure is not
/// misclassified as an I/O error caught by UsageStatsDatabase.
#[derive(Debug)]
pub enum ProtoWriteError {
    /// The shared LocaleList owner could not render its retained tags.
    LocaleTags(String),
    /// The original shared ProtoOutputStream rejected the write.
    Output(crate::native_proto_output::Error),
}
impl std::fmt::Display for ProtoWriteError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LocaleTags(cause) => write!(output, "Configuration locale tags: {cause}"),
            Self::Output(cause) => cause.fmt(output),
        }
    }
}
impl std::error::Error for ProtoWriteError {}
impl From<crate::native_proto_output::Error> for ProtoWriteError {
    fn from(cause: crate::native_proto_output::Error) -> Self { Self::Output(cause) }
}

/// Failure of Configuration's persisted Proto reader. The deprecated repeated-Locale
/// branch needs Locale.Builder's original validation before it can be published.
#[derive(Debug)]
pub enum ProtoReadError {
    /// ProtoInputStream parse/wire error, with its original category intact.
    Input(native_proto_input::Error),
    /// Failure from Configuration.setLocales while parsing LOCALE_LIST.
    LocaleLayout(String),
    /// Same escaping LocaleList constructor or logging Throwable, not an I/O
    /// parse classification or a message-reconstructed exception.
    Original(native_handler_runtime::CallbackFailure),
    /// A deprecated repeated LocaleProto was present; do not silently drop it.
    LegacyLocale,
}
impl std::fmt::Display for ProtoReadError {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Input(cause) => cause.fmt(output),
            Self::LocaleLayout(cause) => write!(output, "Configuration locale layout: {cause}"),
            Self::Original(cause) => cause.fmt(output),
            Self::LegacyLocale => output.write_str("Configuration deprecated LocaleProto needs Locale.Builder"),
        }
    }
}
impl std::error::Error for ProtoReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self { Self::Original(original) => Some(original), _ => None }
    }
}
impl From<native_proto_input::Error> for ProtoReadError {
    fn from(cause: native_proto_input::Error) -> Self { Self::Input(cause) }
}

pub mod wire;
mod parcel;
mod parcel_original;
mod delta;

// These existing LocaleList/TextUtils adapters expose Native diagnostic strings,
// not original Throwable leases. Keep the operation and payload as a Native
// error; never infer an Android catch class from that text.
#[derive(Debug)]
enum LocaleOperationFailure {
    Tags(String),
    LayoutDirection(String),
}
impl std::fmt::Display for LocaleOperationFailure {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Tags(detail) | Self::LayoutDirection(detail) => out.write_str(detail),
        }
    }
}
impl std::error::Error for LocaleOperationFailure {}

/// Framework Configuration state, distinct from its derived AssetManager qualifiers.
#[derive(Clone, Debug)]
pub struct Configuration {
    /// Font scaling; zero is unspecified in deltas.
    pub font_scale: f32,
    /// Mobile country code; zero is unspecified.
    pub mcc: i32,
    /// Mobile network code; zero is unspecified.
    pub mnc: i32,
    /// Shared immutable LocaleList, retaining original Locale identities.
    pub locales: LocaleList,
    /// Original independently writable Configuration.locale. setLocales/Parcel
    /// assign this field; direct assignments reconcile mLocaleList only at the
    /// original fixUpLocaleList points, not at the SDK assignment itself.
    pub locale: Option<native_locale_client::LocaleValue>,
    /// Nullable tag of the original mLocaleList field. The locales payload is
    /// inactive when true; it is not an empty-list substitution for that null.
    /// Only a readInto null creator can set this tag before the original get(0) NPE.
    pub locale_list_is_null: bool,
    /// Whether a caller explicitly selected the locale.
    pub user_set_locale: bool,
    /// Touchscreen type.
    pub touchscreen: i32,
    /// Keyboard type.
    pub keyboard: i32,
    /// Keyboard visibility, before AssetManager's soft-keyboard combination.
    pub keyboard_hidden: i32,
    /// Hardware keyboard visibility.
    pub hard_keyboard_hidden: i32,
    /// Navigation device type.
    pub navigation: i32,
    /// Navigation visibility.
    pub navigation_hidden: i32,
    /// Device orientation.
    pub orientation: i32,
    /// Independent size, long, round, layout-direction and compatibility bits.
    pub screen_layout: i32,
    /// Wide-gamut and HDR fields.
    pub color_mode: i32,
    /// UI type and night mode fields.
    pub ui_mode: i32,
    /// Available width in dp.
    pub screen_width_dp: i32,
    /// Available height in dp.
    pub screen_height_dp: i32,
    /// Smallest available width in dp.
    pub smallest_screen_width_dp: i32,
    /// Compatibility-adjusted width in dp.
    pub compat_screen_width_dp: i32,
    /// Compatibility-adjusted height in dp.
    pub compat_screen_height_dp: i32,
    /// Compatibility-adjusted smallest width in dp.
    pub compat_smallest_screen_width_dp: i32,
    /// Resource density in dots per inch.
    pub density_dpi: i32,
    /// Assets change sequence.
    pub assets_seq: i32,
    /// Configuration ordering sequence; changes do not themselves produce a resource mask.
    pub seq: i32,
    /// Original nested WindowConfiguration value.
    pub window: WindowConfiguration,
    /// Font-weight adjustment, with i32::MAX denoting undefined.
    pub font_weight_adjustment: i32,
    /// Grammatical gender; unlike ordinary qualifiers, zero can clear a prior value.
    pub grammatical_gender: i32,
}
impl Default for Configuration {
    /// Configuration() uses unset, not setToDefaults.
    fn default() -> Self {
        Self { font_scale: 0.0, mcc: 0, mnc: 0, locales: LocaleList::empty(), locale: None, locale_list_is_null: false,
            user_set_locale: false, touchscreen: 0, keyboard: 0, keyboard_hidden: 0,
            hard_keyboard_hidden: 0, navigation: 0, navigation_hidden: 0, orientation: 0,
            screen_layout: 0, color_mode: 0, ui_mode: 0, screen_width_dp: 0, screen_height_dp: 0,
            smallest_screen_width_dp: 0, compat_screen_width_dp: 0, compat_screen_height_dp: 0,
            compat_smallest_screen_width_dp: 0, density_dpi: 0, assets_seq: 0, seq: 0,
            window: WindowConfiguration::default(), font_weight_adjustment: i32::MAX,
            grammatical_gender: 0 }
    }
}
// Same toString formatter shared by value consumers and the original resident
// reference. The latter performs fixUpLocaleList at its original mid-prefix point.
pub(in crate::native_configuration) fn diagnostic_prefix(font_scale:&str,mcc:i32,mnc:i32)->Vec<u16>{
    format!("{{{} {}{}",font_scale,
        if mcc==0{"?mcc".into()}else{format!("{mcc}mcc")},
        if mnc==0xffff{"?mnc".into()}else{format!("{mnc}mnc")}).to_utf16_vec()
}
pub(in crate::native_configuration) fn diagnostic_locales(text:&mut Vec<u16>,is_null:bool,locales:&LocaleList)
    ->Result<(),native_handler_runtime::CallbackFailure>{
    use native_handler_runtime::CallbackFailure;
    if is_null{return Err(native_throwable_sdk::null_pointer_failure());}
    if locales.is_empty(){text.extend(" ?localeList".encode_utf16());}
    else{
        text.extend(" [".encode_utf16());
        for index in 0..locales.len(){
            let locale=locales.get(index as i32).ok_or_else(||CallbackFailure::new(
                std::io::Error::new(std::io::ErrorKind::Other,
                    "Native Configuration retained LocaleList lost an in-range Locale")))?;
            if index!=0{text.push(',' as u16);}
            text.extend(locale.locale_string().map_err(|detail|
                CallbackFailure::new(LocaleOperationFailure::Tags(detail)))?);
        }
        text.push(']' as u16);
    }
    Ok(())
}
pub(in crate::native_configuration) fn diagnostic_end(assets_seq:i32,seq:i32,font_weight_adjustment:i32)->String{
    let mut text=String::new();
    if assets_seq!=0{text.push_str(&format!(" as.{assets_seq}"));}
    if seq!=0{text.push_str(&format!(" s.{seq}"));}
    if font_weight_adjustment==i32::MAX{text.push_str(" ?fontWeightAdjustment");}
    else{text.push_str(&format!(" fontWeightAdjustment={font_weight_adjustment}"));}
    text.push('}');text
}

// Only immutable primitive arguments of the existing scalar text body. It is
// neither a Configuration object/copy nor an independently mutable state owner.
#[derive(Clone,Copy)]
pub(in crate::native_configuration) struct DiagnosticScalars {
    color_mode:i32,
    density_dpi:i32,
    grammatical_gender:i32,
    hard_keyboard_hidden:i32,
    keyboard:i32,
    keyboard_hidden:i32,
    navigation:i32,
    navigation_hidden:i32,
    orientation:i32,
    screen_height_dp:i32,
    screen_layout:i32,
    screen_width_dp:i32,
    smallest_screen_width_dp:i32,
    touchscreen:i32,
    ui_mode:i32,
}
impl DiagnosticScalars {
    pub(in crate::native_configuration) fn read(fields:&Configuration)->Self {Self {color_mode:fields.color_mode,density_dpi:fields.density_dpi,grammatical_gender:fields.grammatical_gender,hard_keyboard_hidden:fields.hard_keyboard_hidden,keyboard:fields.keyboard,keyboard_hidden:fields.keyboard_hidden,navigation:fields.navigation,navigation_hidden:fields.navigation_hidden,orientation:fields.orientation,screen_height_dp:fields.screen_height_dp,screen_layout:fields.screen_layout,screen_width_dp:fields.screen_width_dp,smallest_screen_width_dp:fields.smallest_screen_width_dp,touchscreen:fields.touchscreen,ui_mode:fields.ui_mode}}
    pub(in crate::native_configuration) fn text(&self)->String {
        fn named(value: i32, cases: &[(i32, &str)], prefix: &str) -> String {
            cases.iter().find_map(|(key, text)| (*key == value).then_some(*text))
                .map(str::to_owned).unwrap_or_else(|| format!("{prefix}{value}"))
        }
        let mut tail = String::new();
        match self.grammatical_gender {
            1 => tail.push_str(" neuter"), 2 => tail.push_str(" feminine"),
            3 => tail.push_str(" masculine"), _ => {}
        }
        let direction = self.screen_layout & 0xc0;
        tail.push_str(&named(direction >> 6, &[(0, " ?layoutDir"), (1, " ldltr"),
            (2, " ldrtl")], " layoutDir="));
        for (value, prefix, missing) in [(self.smallest_screen_width_dp, " sw", " ?swdp"),
            (self.screen_width_dp, " w", " ?wdp"), (self.screen_height_dp, " h", " ?hdp")] {
            if value == 0 { tail.push_str(missing); }
            else { tail.push_str(&format!("{prefix}{value}dp")); }
        }
        if self.density_dpi == 0 { tail.push_str(" ?density"); }
        else { tail.push_str(&format!(" {}dpi", self.density_dpi)); }
        tail.push_str(&named(self.screen_layout & 15, &[(0, " ?lsize"), (1, " smll"),
            (2, " nrml"), (3, " lrg"), (4, " xlrg")], " layoutSize="));
        tail.push_str(&named(self.screen_layout & 0x30, &[(0, " ?long"), (0x10, ""),
            (0x20, " long")], " layoutLong="));
        tail.push_str(&named(self.color_mode & 0xc, &[(0, " ?ldr"), (4, ""), (8, " hdr")], " dynamicRange="));
        tail.push_str(&named(self.color_mode & 3, &[(0, " ?wideColorGamut"), (1, ""),
            (2, " widecg")], " wideColorGamut="));
        tail.push_str(&named(self.orientation, &[(0, " ?orien"), (2, " land"), (1, " port")], " orien="));
        tail.push_str(&named(self.ui_mode & 15, &[(0, " ?uimode"), (1, ""), (2, " desk"),
            (3, " car"), (4, " television"), (5, " appliance"), (6, " watch"),
            (7, " vrheadset")], " uimode="));
        tail.push_str(&named(self.ui_mode & 0x30, &[(0, " ?night"), (0x10, ""),
            (0x20, " night")], " night="));
        tail.push_str(&named(self.touchscreen, &[(0, " ?touch"), (1, " -touch"),
            (2, " stylus"), (3, " finger")], " touch="));
        tail.push_str(&named(self.keyboard, &[(0, " ?keyb"), (1, " -keyb"), (2, " qwerty"),
            (3, " 12key")], " keys="));
        tail.push_str(&named(self.keyboard_hidden, &[(0, "/?"), (1, "/v"), (2, "/h"), (3, "/s")], "/"));
        tail.push_str(&named(self.hard_keyboard_hidden, &[(0, "/?"), (1, "/v"), (2, "/h")], "/"));
        tail.push_str(&named(self.navigation, &[(0, " ?nav"), (1, " -nav"), (2, " dpad"),
            (3, " tball"), (4, " wheel")], " nav="));
        tail.push_str(&named(self.navigation_hidden, &[(0, "/?"), (1, "/v"), (2, "/h")], "/"));
        tail.push_str(" winConfig=");
        tail
        }
}

impl Configuration {
    /// Original Configuration.toString used by the reached WindowTokenClient
    /// diagnostics. Locale.toString is read from the retained Locale objects;
    /// it is not reconstructed from BCP-47 tags or Rust Debug output.
    pub fn diagnostic_text(&self) -> Result<Vec<u16>, native_handler_runtime::CallbackFailure> {
        let mut text=diagnostic_prefix(&native_float_client::to_string(self.font_scale),self.mcc,self.mnc);
        diagnostic_locales(&mut text,self.locale_list_is_null,&self.locales)?;
        text.extend(self.diagnostic_scalar_tail().encode_utf16());
        text.extend(self.window.diagnostic_string().encode_utf16());
        text.extend(diagnostic_end(self.assets_seq,self.seq,self.font_weight_adjustment).encode_utf16());
        Ok(text)
    }

    // Only plain scalar formatting occurs here; the resident object's short
    // storage guard never spans Core Float/Locale or WindowConfiguration calls.
    pub(in crate::native_configuration) fn diagnostic_scalar_tail(&self)->String {
        DiagnosticScalars::read(self).text()
    }
    /// Original Configuration.isScreenWideColorGamut; undefined is not YES.
    pub fn is_screen_wide_color_gamut(&self) -> bool {
        self.color_mode & 0x3 == 0x2
    }

    /// API-34 `Configuration.resetScreenLayout`: retain unrelated layout bits while
    /// preparing LONG/SIZE/COMPAT for the WMS WindowContainer screen-layout reduction.
    pub fn reset_screen_layout(layout: i32) -> i32 {
        (layout & !(0x30 | 0x0f | 0x1000_0000)) | (0x20 | 0x04)
    }

    /// API-34 `Configuration.reduceScreenLayout`; the width/height sorting and initial
    /// LONG|SIZE mask remain with the original WMS WindowContainer.computeScreenLayout.
    /// Integer operations use Java i32 overflow and division behavior at the thresholds.
    pub fn reduce_screen_layout(mut layout: i32, long_size_dp: i32,
        short_size_dp: i32) -> i32 {
        let (size, is_long, compat_needed) = if long_size_dp < 470 {
            (0x01, false, false)
        } else {
            let size = if long_size_dp >= 960 && short_size_dp >= 720 {
                0x04
            } else if long_size_dp >= 640 && short_size_dp >= 480 {
                0x03
            } else {
                0x02
            };
            let compat_needed = short_size_dp > 321 || long_size_dp > 570;
            let is_long = long_size_dp.wrapping_mul(3) / 5
                >= short_size_dp.wrapping_sub(1);
            (size, is_long, compat_needed)
        };
        if !is_long { layout = (layout & !0x30) | 0x10; }
        if compat_needed { layout |= 0x1000_0000; }
        if size < (layout & 0x0f) { layout = (layout & !0x0f) | size; }
        layout
    }

    /// API-34 `diff(delta)` for the original non-mutating, non-public-only comparison.
    /// Undefined delta fields are ignored, except grammatical gender, whose zero
    /// value can clear the prior setting.
    pub fn diff(&self, delta: &Self) -> u32 {
        reference::diff_values_original(self,delta,false)
    }

    /// Original diffPublicOnly skips the WindowConfiguration comparison itself.
    pub fn diff_public_only(&self, delta: &Self) -> u32 {
        reference::diff_values_original(self,delta,true)
    }

    /// API-34 `Configuration.hashCode`, including Java's canonical NaN bits and
    /// ordered LocaleList hash. WindowConfiguration is deliberately not a term.
    pub fn java_hash_code(&self) -> i32 {
        let font_bits = if self.font_scale.is_nan() {
            0x7fc0_0000_u32 as i32
        } else {
            self.font_scale.to_bits() as i32
        };
        let terms = [
            font_bits, self.mcc, self.mnc, self.locales.hash_code(),
            self.touchscreen, self.keyboard, self.keyboard_hidden,
            self.hard_keyboard_hidden, self.navigation, self.navigation_hidden,
            self.orientation, self.screen_layout, self.color_mode, self.ui_mode,
            self.screen_width_dp, self.screen_height_dp, self.smallest_screen_width_dp,
            self.density_dpi, self.assets_seq, self.font_weight_adjustment,
            self.grammatical_gender,
        ];
        terms.into_iter().fold(17_i32, |hash, term| {
            hash.wrapping_mul(31).wrapping_add(term)
        })
    }

    /// API-34 `dumpDebug(proto, fieldId)` with persisted=false and critical=false, as
    /// called by UsageStatsProtoV2. Preserve Java's *call order*, not field-number order.
    pub fn dump_debug(&self, output: &mut crate::native_proto_output::Output, field: u32)
        -> Result<(), ProtoWriteError> {
        output.message(field, |output| {
            output.float32(1, self.font_scale)?;
            output.uint32(2, self.mcc)?;
            output.uint32(3, self.mnc)?;
            let cached = crate::native_locale_list::cached_language_tags(&self.locales);
            let mut bytes = Vec::new();
            bytes.try_reserve_exact(cached.len()).map_err(|_| crate::native_proto_output::Error::Allocation)?;
            bytes.extend(cached.iter().map(|unit| *unit as u8));
            let locale_tags = unsafe { String::from_utf8_unchecked(bytes) };
            output.string(20, &locale_tags)?;
            output.uint32(5, self.screen_layout)?;
            output.uint32(6, self.color_mode)?;
            output.uint32(7, self.touchscreen)?;
            output.uint32(8, self.keyboard)?;
            output.uint32(9, self.keyboard_hidden)?;
            output.uint32(10, self.hard_keyboard_hidden)?;
            output.uint32(11, self.navigation)?;
            output.uint32(12, self.navigation_hidden)?;
            output.uint32(14, self.ui_mode)?;
            output.uint32(17, self.smallest_screen_width_dp)?;
            output.uint32(18, self.density_dpi)?;
            self.window.dump_debug(output, 19)?;
            output.uint32(21, self.font_weight_adjustment)?;
            output.uint32(13, self.orientation)?;
            output.uint32(15, self.screen_width_dp)?;
            output.uint32(16, self.screen_height_dp)?;
            output.uint32(22, self.grammatical_gender)
        })?;
        Ok(())
    }

    /// API-34 `readFromProto` mutates the existing Configuration as fields arrive.
    /// LOCALE_LIST parse/layout exceptions are logged and skipped by the original inner
    /// catch; allocation failure and the still-unpaired legacy Locale.Builder branch are not.
    pub fn read_from_proto(&mut self, input: &mut native_proto_input::Input<'_>, field: i32)
        -> Result<(), ProtoReadError> {
        let token = input.start(field)?;
        let parsed = (|| -> Result<(), ProtoReadError> {
            loop {
                match input.next_field()? {
                    -1 => return Ok(()),
                    1 => self.font_scale = input.read_float(1)?,
                    2 => self.mcc = input.read_int(2)?,
                    3 => self.mnc = input.read_int(3)?,
                    4 => return Err(ProtoReadError::LegacyLocale),
                    5 => self.screen_layout = input.read_int(5)?,
                    6 => self.color_mode = input.read_int(6)?,
                    7 => self.touchscreen = input.read_int(7)?,
                    8 => self.keyboard = input.read_int(8)?,
                    9 => self.keyboard_hidden = input.read_int(9)?,
                    10 => self.hard_keyboard_hidden = input.read_int(10)?,
                    11 => self.navigation = input.read_int(11)?,
                    12 => self.navigation_hidden = input.read_int(12)?,
                    13 => self.orientation = input.read_int(13)?,
                    14 => self.ui_mode = input.read_int(14)?,
                    15 => self.screen_width_dp = input.read_int(15)?,
                    16 => self.screen_height_dp = input.read_int(16)?,
                    17 => self.smallest_screen_width_dp = input.read_int(17)?,
                    18 => self.density_dpi = input.read_int(18)?,
                    19 => self.window.read_from_proto(input, 19)?,
                    20 => {
                        let result = input.read_string(20).map_err(ProtoReadError::Input)
                            .and_then(|tags| {
                                let locales = LocaleList::for_language_tags(Some(&tags))
                                    .map_err(ProtoReadError::Original)?;
                                self.set_locales(locales).map_err(ProtoReadError::LocaleLayout)
                            });
                        if let Err(cause) = result {
                            if let ProtoReadError::Original(original) = &cause {
                                if !native_throwable_sdk::is_exception(original) { return Err(cause); }
                                let readout = native_throwable_sdk::borrowed_readout(original)
                                    .ok_or_else(|| ProtoReadError::Original(original.clone()))?;
                                unsafe { crate::native_log_output::write_exception_utf16(
                                    crate::native_log_output::SYSTEM, 6,
                                    &"Configuration".to_utf16_vec(),
                                    &"error parsing locale list in configuration.".to_utf16_vec(),
                                    readout) }.map_err(|failure| ProtoReadError::Original(
                                        crate::native_log_output::LogPrintFailure::into_callback_failure(failure)))?;
                                continue;
                            }
                            if matches!(&cause, ProtoReadError::Input(
                                native_proto_input::Error::Allocation(_))) {
                                return Err(cause);
                            }
                            crate::native_log_output::error(crate::native_log_output::SYSTEM,
                                "Configuration", &format!(
                                    "error parsing locale list in configuration: {cause}"));
                        }
                    }
                    21 => self.font_weight_adjustment = input.read_int(21)?,
                    22 => self.grammatical_gender = input.read_int(22)?,
                    _ => {}
                }
            }
        })();
        input.end(token)?;
        parsed
    }

    /// Original setTo(delta, mask, windowMask), limited to WOC's already-sanitized
    /// CONTROLLABLE_CONFIGS and CONTROLLABLE_WINDOW_CONFIGS. Undefined values copy too.
    pub fn set_to_window_organizer_fields(&mut self, delta: &Self, mask: i32, window_mask: i32) {
        if mask & 0x2000 != 0 {
            self.screen_layout = (self.screen_layout & !0xc0) | (delta.screen_layout & 0xc0);
        }
        if mask & 0x400 != 0 {
            self.screen_width_dp = delta.screen_width_dp;
            self.screen_height_dp = delta.screen_height_dp;
        }
        if mask & 0x800 != 0 { self.smallest_screen_width_dp = delta.smallest_screen_width_dp; }
        if mask & 0x1000 != 0 { self.density_dpi = delta.density_dpi; }
        if mask & 0x2000_0000 != 0 {
            if window_mask & 1 != 0 { self.window.bounds = delta.window.bounds; }
            if window_mask & 2 != 0 { self.window.app_bounds = delta.window.app_bounds; }
        }
    }

    /// setToDefaults, as distinct from the unset Configuration constructor.
    pub fn defaults() -> Self { Self { font_scale: 1.0, ..Self::default() } }

    /// Configuration.equals as observed by ResourcesKey: API-34 compareTo deliberately omits
    /// userSetLocale, compatibility-only dimensions and seq. Do not use a derived equality
    /// over every stored field when selecting a shared ResourcesImpl.
    pub fn equals_for_resources_key(&self, other: &Self) -> bool {
        // Java compareTo uses < and > for fontScale, including their NaN behavior.
        self.font_scale.partial_cmp(&other.font_scale)
            .map_or(true, std::cmp::Ordering::is_eq)
            && self.mcc == other.mcc && self.mnc == other.mnc
            && self.locales == other.locales
            && self.grammatical_gender == other.grammatical_gender
            && self.touchscreen == other.touchscreen && self.keyboard == other.keyboard
            && self.keyboard_hidden == other.keyboard_hidden
            && self.hard_keyboard_hidden == other.hard_keyboard_hidden
            && self.navigation == other.navigation
            && self.navigation_hidden == other.navigation_hidden
            && self.orientation == other.orientation && self.color_mode == other.color_mode
            && self.screen_layout == other.screen_layout && self.ui_mode == other.ui_mode
            && self.screen_width_dp == other.screen_width_dp
            && self.screen_height_dp == other.screen_height_dp
            && self.smallest_screen_width_dp == other.smallest_screen_width_dp
            && self.density_dpi == other.density_dpi && self.assets_seq == other.assets_seq
            && self.window == other.window
            && self.font_weight_adjustment == other.font_weight_adjustment
    }

    /// API-34 `Configuration.equals(Configuration)`: its `compareTo == 0` comparison
    /// intentionally omits sequence, compatibility dimensions, and userSetLocale.
    /// WindowContext listeners compare the complete value at this original call site,
    /// not a Configuration.diff mask (which ignores undefined delta fields).
    pub fn equals_exact(&self, other: &Self) -> bool {
        self.equals_for_resources_key(other)
    }

    /// Stores the list and derives layout direction from its first original Locale.
    pub fn set_locales(&mut self, locales: LocaleList) -> Result<(), String> {
        self.locales = locales;
        self.locale_list_is_null = false;
        self.locale = self.locales.get(0);
        self.set_layout_direction()
    }

    /// Original fixUpLocaleList, without changing layout direction or defaults.
    /// A null mLocaleList remains an original NPE before it can be reconciled.
    pub fn fix_up_locale_list(&mut self)
        -> Result<(), native_handler_runtime::CallbackFailure> {
        if self.locale_list_is_null { return Err(native_throwable_sdk::null_pointer_failure()); }
        let needs_fix = match self.locale.as_ref() {
            None => !self.locales.is_empty(),
            Some(locale) => self.locales.get(0).as_ref() != Some(locale),
        };
        if needs_fix {
            self.locales = match self.locale.as_ref() {
                Some(locale) => crate::native_locale_list::singleton(locale)?,
                None => LocaleList::empty(),
            };
        }
        Ok(())
    }

    /// Original setLayoutDirection using this Configuration's independently stored locale.
    /// retrieveSettings calls this only after writing the real debug.force_rtl property.
    pub fn set_layout_direction(&mut self) -> Result<(), String> {
        let direction = if self.locale.is_none() {
            // TextUtils still observes debug.force_rtl for null/ROOT locales.
            crate::native_text_utils_layout_direction::layout_direction("", true)?
        } else {
            let locale = self.locale.as_ref().expect("non-null locale branch");
            crate::native_text_utils_layout_direction::layout_direction(&locale.language_tag()?, locale.is_root())?
        };
        self.screen_layout = (self.screen_layout & !0xc0) | ((direction + 1) << 6);
        Ok(())
    }

    /// Applies the original value-delta update; actual object/member readers use
    /// the same shared field algorithm without holding a storage loan across calls.
    pub fn update_from(&mut self,delta:&Self,is_system:bool)->Result<u32,String>{
        let fields=reference::ConfigurationValueFields::new(self);
        reference::update_from_fields_legacy(&fields,delta,is_system)
    }
    /// Same partial updates with the original owned failure retained.
    pub fn update_from_owned(&mut self,delta:&Self,is_system:bool)
        ->Result<u32,native_handler_runtime::CallbackFailure>{
        let fields=reference::ConfigurationValueFields::new(self);
        reference::update_from_fields_original(&fields,delta,is_system)
    }

}
