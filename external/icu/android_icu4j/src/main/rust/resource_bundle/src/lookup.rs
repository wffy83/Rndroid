// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! UResourceBundle.get, ICUResourceBundle.getAliasedResource and
//! findResourceWithFallback, private to the original resource-bundle owner.

use super::{
    alias,
    nodes::{self, Cleanup, Link, Node},
    values,
};
use std::{collections::HashSet, ffi::c_void};

#[derive(Debug)]
pub(super) enum Error {
    Value(values::Error),
    Alias(alias::Error),
    Missing {
        message: Vec<u16>,
        class_name: Vec<u16>,
        key: Option<Vec<u16>>,
    },
    /// Borrowed original Reader Open outcome. The enclosing loader result owns
    /// its data error/cleanup until transferred or drained; never caught as Missing.
    ReaderOpen(*mut c_void),
    /// Original ULocale result, owned by this operation's Outcome.
    ULocale(*mut c_void),
    /// Caller retains its sink failure. This is not an Android exception or a resource miss.
    SinkStopped,
}
impl From<values::Error> for Error {
    fn from(error: values::Error) -> Self {
        Self::Value(error)
    }
}
impl From<alias::Error> for Error {
    fn from(error: alias::Error) -> Self {
        Self::Alias(error)
    }
}

/// The bundle owner's loader only, not a consumer-supplied resolver or a new
/// Runtime service. The implementation must perform original default-open and
/// return an owned Node reference; callers never supply a captured fake default.
pub(super) trait Loader {
    /// Success is a non-null owned node; an absent bundle throws Missing.
    fn get_bundle_instance(&mut self, base_name: &[u16], locale: &[u16]) -> Result<Link, Error>;
    /// ICUResourceBundle.createBundle: normal null means a missing reader. This
    /// includes root-table validation and %%ALIAS, not item-alias traversal.
    fn create_bundle(&mut self, base_name: &[u16], locale: &[u16]) -> Result<Link, Error>;
    /// ICUResourceBundle.getParentLocaleID and its original ULocale/CLDR inputs.
    /// This is not a business-side fallback strategy; only the owner implements it.
    fn parent_locale(
        &mut self,
        name: &[u16],
        original: &[u16],
        open_type: super::loading::OpenType,
    ) -> Result<Option<Vec<u16>>, Error>;
}

fn text(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
fn class_name(node: &Node) -> Vec<u16> {
    let suffix = match node.view().kind() {
        0 => "ResourceString",
        1 => "ResourceBinary",
        2 => "ResourceTable",
        7 => "ResourceInt",
        8 => "ResourceArray",
        14 => "ResourceIntVector",
        _ => unreachable!("unresolved alias/unknown type is never a constructed Node"),
    };
    text(&format!("android.icu.impl.ICUResourceBundleImpl${suffix}"))
}

// Reader.getFullName for the ICU resource organization selected by this owner.
// Dotted Java bundle/class-loader organization is not silently translated here.
fn full_name(node: &Node) -> Vec<u16> {
    let mut name = node.whole.base_name.clone();
    if !name.is_empty() && name.last() != Some(&47) {
        name.push(47);
    }
    name.extend_from_slice(&node.whole.locale);
    name.extend(text(".res"));
    name
}
fn missing_key(node: &Node, key: &[u16]) -> Error {
    let mut message = text("Can't find resource for bundle ");
    message.extend(full_name(node));
    message.extend(text(", key "));
    message.extend_from_slice(key);
    Error::Missing {
        message,
        class_name: class_name(node),
        key: Some(key.to_vec()),
    }
}
fn missing_index(node: &Node) -> Error {
    let mut message = text("Can't find resource for bundle ");
    message.extend(class_name(node));
    message.extend(text(", key "));
    if unsafe { nodes::container(node as *const Node) }.is_null() {
        message.extend(text("null"));
    } else {
        message.extend_from_slice(&node.key);
    }
    let key = if unsafe { nodes::container(node as *const Node) }.is_null() {
        None
    } else {
        Some(node.key.clone())
    };
    Error::Missing {
        message,
        class_name: class_name(node),
        key,
    }
}

/// One original resource operation's temporary references. Its result owner
/// takes the selected output then explicitly drains this cleanup on both
/// success and failure, before destroying the result. No fallible Drop.
#[must_use]
#[derive(Default)]
pub(super) struct Lookup {
    pub cleanup: Cleanup,
}
impl Lookup {
    /// Transfers one already-owned result reference, without retaining a second
    /// copy or discarding the operation's other temporary/candidate references.
    /// Only pass a result returned by this Lookup; null is normal bundle absence.
    pub fn take_result(&mut self, node: Link) -> Link {
        if node.is_null() {
            return node;
        }
        let index = self
            .cleanup
            .nodes
            .iter()
            .rposition(|held| *held == node)
            .expect("result is pinned by its original bundle operation");
        self.cleanup.nodes.swap_remove(index)
    }

    pub(super) fn own(&mut self, node: Link) -> Link {
        if !node.is_null() {
            self.cleanup.nodes.push(node);
        }
        node
    }
    unsafe fn parent(&mut self, node: Link) -> Link {
        self.own(nodes::parent(node))
    }

    /// Public UResourceBundle.get(String): requested stays the original node,
    /// each fallback attempt starts with aliasesVisited=null, and a total miss
    /// reports the original receiver. This deliberately is NOT path fallback.
    pub unsafe fn get_key(
        &mut self,
        original: Link,
        key: &[u16],
        loader: &mut impl Loader,
    ) -> Result<Link, Error> {
        self.find_top(original, key, loader)?
            .ok_or_else(|| missing_key(&*original, key))
    }
    pub unsafe fn find_top(
        &mut self,
        original: Link,
        key: &[u16],
        loader: &mut impl Loader,
    ) -> Result<Option<Link>, Error> {
        let mut base = original;
        while !base.is_null() {
            if let Some(found) =
                self.handle_key(base, key, &mut HashSet::new(), original, loader)?
            {
                return Ok(Some(found));
            }
            base = self.parent(base);
        }
        Ok(None)
    }

    pub unsafe fn at_key(
        &mut self,
        base: Link,
        key: &[u16],
        loader: &mut impl Loader,
    ) -> Result<Option<Link>, Error> {
        if (*base).view().kind() != 2 {
            return Ok(None);
        }
        self.handle_key(base, key, &mut HashSet::new(), base, loader)
    }
    pub unsafe fn at_index(
        &mut self,
        base: Link,
        index: i32,
        loader: &mut impl Loader,
    ) -> Result<Option<Link>, Error> {
        match (*base).view().child_index(index)? {
            Some(child) => self
                .create_child(base, child, &mut HashSet::new(), base, loader)
                .map(Some),
            None => Ok(None),
        }
    }

    /// ICUResourceBundle.get(key, aliasesVisited, requested): preserve the same
    /// visited set and requested through parent recursion. Unlike public get,
    /// the deepest failing receiver creates the MissingResourceException.
    unsafe fn alias_key(
        &mut self,
        mut base: Link,
        key: &[u16],
        visited: &mut HashSet<Vec<u16>>,
        requested: Link,
        loader: &mut impl Loader,
    ) -> Result<Link, Error> {
        loop {
            if let Some(found) = self.handle_key(base, key, visited, requested, loader)? {
                return Ok(found);
            }
            let parent = self.parent(base);
            if parent.is_null() {
                return Err(missing_key(&*base, key));
            }
            base = parent;
        }
    }

    pub unsafe fn get_index(
        &mut self,
        mut base: Link,
        index: i32,
        loader: &mut impl Loader,
    ) -> Result<Link, Error> {
        loop {
            // Original parent.get(index) resets requested to that parent.
            if let Some(child) = (*base).view().child_index(index)? {
                return self.create_child(base, child, &mut HashSet::new(), base, loader);
            }
            let parent = self.parent(base);
            if parent.is_null() {
                return Err(missing_index(&*base));
            }
            base = parent;
        }
    }

    unsafe fn handle_key(
        &mut self,
        base: Link,
        key: &[u16],
        visited: &mut HashSet<Vec<u16>>,
        requested: Link,
        loader: &mut impl Loader,
    ) -> Result<Option<Link>, Error> {
        match (*base).view().child_key(key)? {
            Some(child) => self
                .create_child(base, child, visited, requested, loader)
                .map(Some),
            None => Ok(None),
        }
    }

    unsafe fn create_child(
        &mut self,
        base: Link,
        child: values::Child<'_>,
        visited: &mut HashSet<Vec<u16>>,
        requested: Link,
        loader: &mut impl Loader,
    ) -> Result<Link, Error> {
        if child.view.kind() != 3 {
            return Ok(self.own(nodes::child(base, child.key, child.view.word())?));
        }
        self.resolve_alias(base, child, None, visited, requested, loader)
    }

    unsafe fn resolve_alias(
        &mut self,
        base: Link,
        child: values::Child<'_>,
        traversed_keys: Option<&[Vec<u16>]>,
        visited: &mut HashSet<Vec<u16>>,
        requested: Link,
        loader: &mut impl Loader,
    ) -> Result<Link, Error> {
        let rpath = child.view.alias()?;
        let mut base_key_path = nodes::path(base);
        base_key_path.push(child.key);
        let target = alias::parse(
            &rpath,
            &(*base).whole.base_name,
            &text("android/icu/impl/data/icudt72b"),
            visited,
        )?;
        let found = if target.requested {
            let mut bundle = requested;
            while !nodes::container(bundle).is_null() {
                bundle = nodes::container(bundle);
            }
            // Original /LOCALE route starts a new findResourceWithFallback request;
            // it does not reuse the enclosing alias's visited map or source path.
            self.find_path(bundle, target.key_path.as_ref().unwrap(), loader)?
        } else {
            let bundle = loader.get_bundle_instance(&target.base_name, &target.locale)?;
            let bundle = self.own(bundle);
            let keys = target.key_path.as_ref().map_or_else(
                || traversed_keys.unwrap_or(&base_key_path).to_vec(),
                |path| alias::keys(path),
            );
            if keys.is_empty() {
                None
            } else {
                let mut sub = bundle;
                for key in keys {
                    sub = self.alias_key(sub, &key, visited, requested, loader)?;
                }
                Some(sub)
            }
        };
        found.ok_or_else(|| Error::Missing {
            message: target.locale,
            class_name: (*base).whole.base_name.clone(),
            key: Some(base_key_path.last().unwrap().clone()),
        })
        // Return the target's actual node/container/key, never the alias location.
    }

    /// findResourceWithFallback(String,...,requested=null), including the path
    /// rewrite after an alias changed bundle/locale or nesting depth.
    pub unsafe fn find_path(
        &mut self,
        base: Link,
        path: &[u16],
        loader: &mut impl Loader,
    ) -> Result<Option<Link>, Error> {
        if path.is_empty() {
            return Ok(None);
        }
        let requested = base;
        let mut keys = nodes::path(base);
        let depth = keys.len();
        keys.extend(alias::keys(path));
        self.find_keys(base, keys, depth, requested, loader)
    }

    unsafe fn find_keys(
        &mut self,
        mut base: Link,
        mut keys: Vec<Vec<u16>>,
        mut depth: usize,
        requested: Link,
        loader: &mut impl Loader,
    ) -> Result<Option<Link>, Error> {
        loop {
            loop {
                let child =
                    self.handle_key(base, &keys[depth], &mut HashSet::new(), requested, loader)?;
                match child {
                    Some(child) => {
                        depth += 1;
                        if depth == keys.len() {
                            return Ok(Some(child));
                        }
                        base = child;
                    }
                    None => break,
                }
            }
            let next = self.parent(base);
            if next.is_null() {
                return Ok(None);
            }
            let mut redirected = nodes::path(base);
            redirected.extend_from_slice(&keys[depth..]);
            keys = redirected;
            base = next;
            depth = 0;
        }
    }

    pub unsafe fn all_items(
        &mut self,
        original: Link,
        path: &[u16],
        context: *mut c_void,
        sink: native_icu_resource_bundle_abi::Sink,
        loader: &mut impl Loader,
    ) -> Result<Link, Error> {
        let mut current = if path.is_empty() {
            original
        } else {
            self.find_path(original, path, loader)?
                .ok_or_else(|| Self::missing_path(&*original, path, false))?
        };
        loop {
            let key = &(*current).key;
            let no_fallback = self.parent(current).is_null();
            if !sink(
                context,
                key.as_ptr(),
                key.len(),
                (*current).reader_value(),
                no_fallback,
            ) {
                return Err(Error::SinkStopped);
            }
            let parent = self.parent(current);
            if parent.is_null() {
                break;
            }
            let keys = nodes::path(current);
            current = if keys.is_empty() {
                parent
            } else {
                // Keep actual alias target path segments and the original requested bundle.
                match self.find_keys(parent, keys, 0, original, loader)? {
                    Some(found) => found,
                    None => break,
                }
            };
        }
        // Every temporary stays in Lookup.cleanup; enumeration has no output node.
        Ok(std::ptr::null())
    }

    fn missing_path(original: &Node, path: &[u16], marker: bool) -> Error {
        let message = if marker {
            text("Encountered NO_INHERITANCE_MARKER")
        } else {
            let mut message = text("Can't find resource for bundle ");
            message.extend(class_name(original));
            message.extend(text(&format!(", key {}", original.view().kind())));
            message
        };
        Error::Missing {
            message,
            class_name: path.to_vec(),
            key: if unsafe { nodes::container(original) }.is_null() {
                None
            } else {
                Some(original.key.clone())
            },
        }
    }

    pub unsafe fn get_path(
        &mut self,
        original: Link,
        path: &[u16],
        loader: &mut impl Loader,
    ) -> Result<Link, Error> {
        let found = self
            .find_path(original, path, loader)?
            .ok_or_else(|| Self::missing_path(&*original, path, false))?;
        if (*found).view().kind() == 0 && (*found).string()? == [0x2205; 3] {
            return Err(Self::missing_path(&*original, path, true));
        }
        Ok(found)
    }

    /// Original optimized findStringWithFallback: traverse raw reader resources,
    /// constructing nodes only for aliases. Keep the requested bundle through redirects.
    pub unsafe fn find_string_path(
        &mut self,
        mut base: Link,
        path: &[u16],
        loader: &mut impl Loader,
    ) -> Result<Option<Vec<u16>>, Error> {
        if path.is_empty() || !matches!((*base).view().kind(), 2 | 8) {
            return Ok(None);
        }
        let requested = base;
        let mut keys = nodes::path(base);
        let mut base_depth = keys.len();
        let mut depth = base_depth;
        keys.extend(alias::keys(path));
        let mut resource: Option<values::View<'_>> = None;
        loop {
            loop {
                let container = resource.unwrap_or_else(|| (*base).view());
                if !matches!(container.kind(), 2 | 8) {
                    resource = None;
                    break;
                }
                let child = match container.path_child(&keys[depth])? {
                    Some(child) => child,
                    None => {
                        resource = None;
                        break;
                    }
                };
                depth += 1;
                resource = Some(child.view);
                let sub = if child.view.kind() == 3 {
                    keys[..base_depth].clone_from_slice(&nodes::path(base));
                    Some(self.resolve_alias(
                        base,
                        child,
                        Some(&keys[..depth]),
                        &mut HashSet::new(),
                        requested,
                        loader,
                    )?)
                } else {
                    None
                };
                if depth == keys.len() {
                    return match sub {
                        Some(node) => (*node).string().map(Some).map_err(Error::from),
                        None => resource.unwrap().string().map(Some).map_err(Error::from),
                    };
                }
                if let Some(sub) = sub {
                    base = sub;
                    resource = None;
                    base_depth = nodes::path(base).len();
                    if depth != base_depth {
                        let mut redirected = vec![Vec::new(); base_depth];
                        redirected.extend_from_slice(&keys[depth..]);
                        keys = redirected;
                        depth = base_depth;
                    }
                }
            }
            let next = self.parent(base);
            if next.is_null() {
                return Ok(None);
            }
            keys[..base_depth].clone_from_slice(&nodes::path(base));
            base = next;
            depth = 0;
            base_depth = 0;
        }
    }

    pub unsafe fn string_path(
        &mut self,
        original: Link,
        path: &[u16],
        required: bool,
        loader: &mut impl Loader,
    ) -> Result<Option<Vec<u16>>, Error> {
        let value = self.find_string_path(original, path, loader)?;
        if required {
            let value = value
                .as_ref()
                .ok_or_else(|| Self::missing_path(&*original, path, false))?;
            if value.as_slice() == [0x2205; 3] {
                return Err(Self::missing_path(&*original, path, true));
            }
        }
        Ok(value)
    }
}
