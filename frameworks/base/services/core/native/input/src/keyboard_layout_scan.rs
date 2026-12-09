// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! KeyboardLayoutManager's asynchronous package/XML visitor, before its PDS/cache update.
//! Package query, getText, Resources and LocaleList remain in their original shared owners.

#[allow(unused_imports)] // Some consumers are feature/test gated.
use native_utf16::EncodeUtf16 as _;
use native_framework::native_context_impl::NativeApplicationContext;
use native_framework::native_keyboard_layout::KeyboardLayout;
use native_framework::native_locale_list_client::LocaleList;
use native_framework::native_system_resources_client::{styleables, PackageResources, XmlResourceParser};
use std::collections::HashSet;

use super::TAG;
use native_framework::native_activity_thread_runtime::ActivityThreadStartupError;

/// The complete descriptor set produced by the original ordered receiver visitor. A label
/// failure occurs outside the Java per-receiver parse catch and therefore propagates; XML and
/// Resources failures are logged for that receiver before continuing to the next one.
pub(super) fn available_layouts(context: &NativeApplicationContext,
    current_package: Option<&str>) -> Result<HashSet<String>, native_framework::native_handler_runtime::CallbackFailure> {
    let mut available = HashSet::new();
    visit_all_layouts(context, current_package, |_, _, layout| {
        available.try_reserve(1).map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
        available.insert(layout.descriptor().to_owned());
        Ok(())
    })?;
    Ok(available)
}

/// Same receiver/XML visitor for layout selection and overlay resources. Invoke
/// the consumer at the original visit point, inside that receiver's parse catch.
pub(super) fn visit_all_layouts(context: &NativeApplicationContext, current_package: Option<&str>,
    visitor: impl FnMut(&PackageResources, i32, KeyboardLayout) -> Result<(), ActivityThreadStartupError>)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    visit_layouts(context, current_package, None, visitor)
}

/// Original descriptor parse and one getReceiverInfo, not a scan of unrelated packages.
pub(super) fn visit_layout(context: &NativeApplicationContext, current_package: Option<&str>, descriptor: &str,
    visitor: impl FnMut(&PackageResources, i32, KeyboardLayout) -> Result<(), ActivityThreadStartupError>)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    let mut parts = descriptor.splitn(3, '/');
    let package = parts.next().expect("split has one part");
    let Some(class) = parts.next().filter(|value| !value.is_empty()) else { return Ok(()); };
    let Some(name) = parts.next().filter(|value| !value.is_empty()) else { return Ok(()); };
    visit_layouts(context, current_package, Some((package, class, name)), visitor)
}

fn visit_layouts(context: &NativeApplicationContext, current_package: Option<&str>,
    selected: Option<(&str, &str, &str)>,
    mut visitor: impl FnMut(&PackageResources, i32, KeyboardLayout) -> Result<(), ActivityThreadStartupError>)
    -> Result<(), native_framework::native_handler_runtime::CallbackFailure> {
    (|| -> Result<_, native_framework::native_activity_thread_runtime::ActivityThreadStartupError> {
    let pm = context.package_manager().map_err(|error| error.to_string())?
        .ok_or_else(|| "Context.getPackageManager returned null".to_owned())?;
    let receivers = match selected {
        None => pm.query_system_keyboard_layout_receivers()
            .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?,
        Some((package, class, _)) => {
            let component = native_framework::native_intent::ComponentName::new(package, class);
            let receiver = pm.receiver_info(&component, 0x000c_0080)
                .map_err(native_framework::native_binder_death::failure::status_to_callback_failure)?;
            receiver.into_iter().map(|info| {
                let resource = info.metadata.iter().find(|entry|
                    entry.name == "android.hardware.input.metadata.KEYBOARD_LAYOUTS")
                    .filter(|entry| matches!(entry.kind, 2 | 4)).map_or(0, |entry| entry.bits as i32);
                native_framework::native_package_client::KeyboardLayoutReceiver {
                    packageName: info.packageName, className: info.className, priority: 0,
                    systemApp: info.applicationFlags & 1 != 0, hasMetaData: info.metadataPresent,
                    keyboardLayoutsResourceId: resource, labelResourceId: info.labelResourceId,
                    nonLocalizedLabel: info.nonLocalizedLabel, applicationResources: info.applicationResources,
                }
            }).collect()
        },
    };
    for receiver in receivers {
        // PackageInfoUtils.generateActivityInfo(GET_META_DATA) returns null for an empty
        // Bundle. KeyboardLayoutManager silently skips null before reading the key; only a
        // non-null Bundle missing this resource ID reaches its warning branch.
        if !receiver.hasMetaData { continue; }
        if receiver.keyboardLayoutsResourceId == 0 {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                &format!("Missing meta-data 'android.hardware.input.metadata.KEYBOARD_LAYOUTS' on receiver {}/{}",
                    receiver.packageName, receiver.className));
            continue;
        }

        // ActivityInfo.loadLabel(pm) is *outside* the following try/catch. Its conditional
        // pm.getText uses this same ApplicationInfo snapshot and converts its own caught
        // NameNotFound/RuntimeException to null before PackageItemInfo applies fallback.
        let collection = native_framework::native_package_item_info::load_label(
            &receiver.packageName, Some(&receiver.className),
            receiver.nonLocalizedLabel.as_deref(), receiver.labelResourceId,
            current_package, |id| {
                let id = u32::try_from(id).ok()?;
                pm.keyboard_receiver_resources(&receiver).ok()?
                    .string_classified(id).ok()
            })?;
        let priority = if receiver.systemApp { receiver.priority } else { 0 };

        let parsed = (|| -> Result<(), native_framework::native_activity_thread_runtime::ActivityThreadStartupError> {
            let resources = pm.keyboard_receiver_resources(&receiver)?;
            let mut parser = resources.xml(receiver.keyboardLayoutsResourceId as u32)?;
            let result = visit_package_xml(&mut parser, &resources,
                &receiver.packageName, &receiver.className, &collection, priority,
                selected.map(|(_, _, name)| name), &mut visitor);
            parser.close(); // try-with-resources, including parser-error and callback paths.
            result.map_err(Into::into)
        })();
        if let Err(error) = parsed {
            // The Java parse catch accepts Exception, not Error or an unclassified Native
            // owner failure. A missing producer readout remains an explicit boundary.
            let native_framework::native_activity_thread_runtime::ActivityThreadStartupError::Original(original) = &error
                else { return Err(error); };
            if !native_framework::native_throwable_sdk::is_exception(original) { return Err(error); }
            let readout = native_framework::native_throwable_sdk::borrowed_readout(original)
                .ok_or_else(|| ActivityThreadStartupError::Original(original.clone()))?;
            unsafe { native_framework::native_log_output::write_exception_utf16(
                native_framework::native_log_output::SYSTEM, 5,
                &TAG.to_utf16_vec(),
                &format!("Could not parse keyboard layout resource from receiver {}/{}",
                    receiver.packageName, receiver.className).to_utf16_vec(),
                readout) }.map_err(|failure| ActivityThreadStartupError::Original(
                    native_framework::native_log_output::LogPrintFailure::into_callback_failure(failure)))?;
        }
    }
    Ok(())
    })().map_err(native_framework::native_activity_thread_runtime::ActivityThreadStartupError::into_callback_failure)
}

// Keep the receiver/resource/selection inputs and original visitor explicit.
#[allow(clippy::too_many_arguments)]
fn visit_package_xml(parser: &mut XmlResourceParser, resources: &PackageResources,
    package: &str, class_name: &str, collection: &str, priority: i32,
    selected_name: Option<&str>,
    visitor: &mut impl FnMut(&PackageResources, i32, KeyboardLayout) -> Result<(), ActivityThreadStartupError>)
    -> Result<(), ActivityThreadStartupError> {
    // XmlUtils.beginDocument(parser, "keyboard-layouts") consumes through START_TAG and
    // rejects either EOF or the wrong first root. XmlUtils.nextElement thereafter scans
    // START_TAGs until END_DOCUMENT, including unknown nested elements.
    loop {
        let event = parser.next_event().map_err(|error| error.to_string())?;
        if event.event_type == 1 { return Err("No start tag found".into()); }
        if event.event_type != 2 { continue; }
        if event.name.as_deref() != Some("keyboard-layouts") {
            return Err(format!("Unexpected start tag: found {:?}, expected keyboard-layouts",
                event.name).into());
        }
        break;
    }
    loop {
        let event = parser.next_event().map_err(|error| error.to_string())?;
        if event.event_type == 1 { return Ok(()); }
        if event.event_type != 2 { continue; }
        let Some(name) = event.name else { return Err("XML start tag has no name".into()); };
        if name != "keyboard-layout" {
            native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                &format!("Skipping unrecognized element '{name}' in keyboard layout resource from receiver {package}/{class_name}"));
            continue;
        }

        let mut attributes = resources.obtain_attributes(parser, &styleables::KEYBOARDLAYOUT)?;
        let parsed = (|| -> Result<_, ActivityThreadStartupError> {
            let name = attributes.get_string(styleables::KEYBOARDLAYOUT_NAME)?;
            let label = attributes.get_string(styleables::KEYBOARDLAYOUT_LABEL)?;
            let keyboard_layout_res_id = attributes.get_resource_id(
                styleables::KEYBOARDLAYOUT_KEYBOARDLAYOUT, 0)?;
            let language_tags = attributes.get_string(
                styleables::KEYBOARDLAYOUT_KEYBOARDLOCALE)?;
            let locales = match language_tags.as_deref() {
                None | Some("") => LocaleList::empty(),
                Some(tags) => LocaleList::for_language_tags(Some(&tags.replace('|', ",")))?,
            };
            let layout_type = attributes.get_int(
                styleables::KEYBOARDLAYOUT_KEYBOARDLAYOUTTYPE, 0)?;
            let vendor_id = attributes.get_int(styleables::KEYBOARDLAYOUT_VENDORID, -1)?;
            let product_id = attributes.get_int(styleables::KEYBOARDLAYOUT_PRODUCTID, -1)?;
            if let (Some(name), Some(label), true) = (name, label, keyboard_layout_res_id != 0) {
                if selected_name.map_or(false, |selected| selected != name) { return Ok(()); }
                let layout = KeyboardLayout::new(
                    format!("{package}/{class_name}/{name}"), label, collection.to_owned(),
                    priority, locales, layout_type, vendor_id, product_id);
                visitor(resources, keyboard_layout_res_id, layout)?;
            } else {
                native_framework::native_log_output::warning(native_framework::native_log_output::SYSTEM, TAG,
                    &format!("Missing required 'name', 'label' or 'keyboardLayout' attributes in keyboard layout resource from receiver {package}/{class_name}"));
            }
            Ok(())
        })();
        // The original finally encloses the visitor too; it must not return the
        // array to its pool before nested resource reads or callback failures.
        attributes.recycle()?;
        parsed?;
    }
}
