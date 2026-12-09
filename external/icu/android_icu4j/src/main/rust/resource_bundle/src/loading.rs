// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! ICUResourceBundle.instantiateBundle for the selected ICU data organization.
//! The original caller supplies defaultID after querying ULocale.getDefault;
//! item aliases call getBundleInstance again, not this function with a stale
//! default snapshot. Locale parsing and reader acquisition stay with their owners.

use super::{
    lookup::{Error, Loader, Lookup},
    nodes::{self, Link},
};
use native_icu_resource_reader_abi as reader;
use std::{ffi::c_void, mem::MaybeUninit, ptr};

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum OpenType {
    LocaleDefaultRoot = 0,
    LocaleRoot = 1,
    LocaleOnly = 2,
    Direct = 3,
}
fn text(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}

fn cache_key(base: &[u16], locale: &[u16], default_id: Option<&[u16]>, open: OpenType) -> Vec<u16> {
    let mut key = base.to_vec();
    if key.last() != Some(&47) {
        key.push(47);
    }
    key.extend_from_slice(locale);
    key.extend(text(".res#"));
    key.push(48 + open as u16);
    if open == OpenType::LocaleDefaultRoot {
        key.push(35);
        key.extend_from_slice(default_id.expect("original default-open requires defaultID"));
    }
    key
}

fn starts_with_language(locale: &[u16], language: &[u16]) -> bool {
    locale.starts_with(language)
        && (locale.len() == language.len() || locale.get(language.len()) == Some(&95))
}

impl Lookup {
    /// createBundle/getBundle after Reader.getReader. The enclosing loader owns
    /// `opened` throughout, including its input/discard/pool cleanup and original
    /// ICUBinary error payload. Only a successfully constructed root takes the
    /// output Reader reference; the Open result itself is never destroyed here.
    pub unsafe fn create_from_reader(
        &mut self,
        opened: *mut c_void,
        base: &[u16],
        locale: &[u16],
        loader: &mut impl Loader,
    ) -> Result<Link, Error> {
        let mut view = MaybeUninit::uninit();
        reader::native_icu_resource_reader_open_view(opened, view.as_mut_ptr());
        let view = view.assume_init();
        if view.code != 0 {
            return Err(Error::ReaderOpen(opened));
        }
        if view.reader.is_null() {
            return Ok(ptr::null());
        }
        // Validate table metadata before transferring the Reader out of Open.
        // On an error Open remains its owner, so no reader can escape cleanup.
        let root = nodes::root(view.reader, base.to_vec(), locale.to_vec())?;
        let transferred = reader::native_icu_resource_reader_take(opened);
        assert_eq!(
            transferred, view.reader,
            "exclusive Reader Open ownership transfer"
        );
        let root = self.own(root);
        if let Some(alias) = (*root).view().find_string(&text("%%ALIAS"))? {
            let target = loader.get_bundle_instance(base, &alias)?;
            Ok(self.own(target))
        } else {
            Ok(root)
        }
    }

    /// ICU namespace base names are nonempty slash-separated paths. Java
    /// ResourceBundle/class-loader organizations are not admitted by this API.
    /// locale and default_id are the original getBaseName results, not tags.
    /// Returns a node borrowed from this operation's owned temporary references,
    /// or normal null when the original instantiateBundle returns null.
    pub unsafe fn instantiate(
        &mut self,
        base: &[u16],
        locale: &[u16],
        original: Option<&[u16]>,
        default_id: Option<&[u16]>,
        open: OpenType,
        loader: &mut impl Loader,
    ) -> Result<Link, Error> {
        debug_assert!(!base.is_empty() && !base.contains(&46));
        debug_assert!(!locale.contains(&64));
        debug_assert!(default_id.map_or(true, |value| !value.contains(&64)));
        let key = cache_key(base, locale, default_id, open);
        if let Some(cached) = nodes::cached(&key) {
            return Ok(self.own(cached));
        }

        // Original SoftCache calls Loader.load outside the publication lock.
        let root = text("root");
        let name = if locale.is_empty() {
            root.as_slice()
        } else {
            locale
        };
        let created = loader.create_bundle(base, name)?;
        let mut bundle = self.own(created);
        if open != OpenType::Direct && (bundle.is_null() || !(*bundle).view().no_fallback()) {
            if bundle.is_null() {
                let local_open = if open == OpenType::LocaleDefaultRoot && Some(name) == default_id
                {
                    OpenType::LocaleRoot
                } else {
                    open
                };
                let original_name = original.unwrap_or(name);
                // Parent selection receives the original open, NOT local_open.
                if let Some(parent) = loader.parent_locale(name, original_name, open)? {
                    bundle = self.instantiate(
                        base,
                        &parent,
                        Some(original_name),
                        default_id,
                        local_open,
                        loader,
                    )?;
                } else if local_open == OpenType::LocaleDefaultRoot
                    && !starts_with_language(default_id.unwrap(), name)
                {
                    bundle = self.instantiate(
                        base,
                        default_id.unwrap(),
                        None,
                        default_id,
                        local_open,
                        loader,
                    )?;
                } else if local_open != OpenType::LocaleOnly {
                    // This last root attempt is createBundle, not instantiate;
                    // it does not recursively construct another parent chain.
                    let created = loader.create_bundle(base, &root)?;
                    bundle = self.own(created);
                }
            } else {
                // %%ALIAS may have changed the actual locale and returned an
                // already shared node. Use that node's locale, as AOSP does.
                let name = (*bundle).whole.locale.clone();
                let explicit_parent = (*bundle).view().find_string(&text("%%Parent"))?;
                let parent = if let Some(parent_name) = explicit_parent {
                    self.instantiate(base, &parent_name, None, default_id, open, loader)?
                } else if let Some(i) = name.iter().rposition(|unit| *unit == 95) {
                    self.instantiate(base, &name[..i], None, default_id, open, loader)?
                } else if name != root {
                    self.instantiate(base, &root, None, default_id, open, loader)?
                } else {
                    ptr::null()
                };
                // ICUResourceBundle.equals compares baseName+localeID, not only
                // pointer identity. Never replace this with pointer inequality.
                if parent.is_null() || !(*bundle).equal_bundle(&*parent) {
                    let old_parent = nodes::set_parent(bundle, parent);
                    self.own(old_parent);
                }
            }
        }
        // Keep both candidate and racing winner pinned until explicit cleanup.
        let published = nodes::publish(key, bundle)?;
        Ok(self.own(published))
    }
}
