// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! PackageItemInfo's process-wide safe-label policy. Not PackageManagerService state.
//! ApplicationPackageManager uses this policy for its original label query.
#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use std::sync::atomic::{AtomicBool, Ordering};

// Original volatile sForceSafeLabels: initially false, and forceSafeLabels only sets true.
static FORCE_SAFE_LABELS: AtomicBool = AtomicBool::new(false);

/// Original PackageItemInfo.forceSafeLabels(), with no resource lookup or permission check.
pub fn force_safe_labels() {
    FORCE_SAFE_LABELS.store(true, Ordering::SeqCst);
}

/// PermissionController's existing SDK entry to the original policy owner.
#[no_mangle]
pub extern "C" fn native_package_item_info_force_safe_labels() {
    force_safe_labels();
}

/// Shared policy read for the conditional ApplicationPackageManager label path.
pub(crate) fn safe_labels_forced() -> bool {
    FORCE_SAFE_LABELS.load(Ordering::SeqCst)
}

fn trim_to_size(label: &str) -> String {
    // TextUtils.trimToSize(1000) counts UTF-16 units and backs off if the boundary
    // would divide a surrogate pair. Binder strings here are valid Unicode strings.
    let mut end = 0;
    let mut units = 0;
    for (index, character) in label.char_indices() {
        if units + character.len_utf16() > 1000 { break; }
        units += character.len_utf16();
        end = index + character.len_utf8();
    }
    label[..end].to_owned()
}

/// Finishes ComponentInfo's already loaded plain label after loadLabel's original policy
/// guard. The caller evaluates that guard before invoking the derived loadUnsafeLabel,
/// whose ApplicationInfo fallback is distinct from PackageItemInfo's resource order.
/// The policy remains the single process field above; this helper stores no second flag.
pub(crate) fn finish_component_label(label: &[u16], safe: bool) -> Result<Vec<u16>, String> {
    if safe {
        let text = String::from_utf16(label)
            .map_err(|_| "PackageItemInfo safe label unpaired UTF-16 String".to_owned())?;
        return crate::native_text_utils_safe_label::make_safe_plain_label(&text)
            .map(|text| text.to_utf16_vec());
    }
    let mut end = label.len().min(1000);
    if end < label.len() && end > 0 && (0xd800..=0xdbff).contains(&label[end - 1])
        && (0xdc00..=0xdfff).contains(&label[end]) { end -= 1; }
    Ok(label[..end].to_vec())
}

/// Original PackageItemInfo.loadLabel. The same PackageManager performs the conditional getText.
pub fn load_label(
    package: &str, name: Option<&str>, nonlocalized: Option<&str>, label_res: i32,
    current_package: Option<&str>, mut get_text: impl FnMut(i32) -> Option<String>,
) -> Result<String, String> {
    let resource_text = if nonlocalized.is_none() && label_res != 0 {
        get_text(label_res)
    } else {
        None
    };
    let unsafe_label = nonlocalized.or(resource_text.as_deref().map(str::trim))
        .or(name).unwrap_or(package);
    if safe_labels_forced() && current_package != Some(package) {
        crate::native_text_utils_safe_label::make_safe_plain_label(unsafe_label)
    } else {
        Ok(trim_to_size(unsafe_label))
    }
}
