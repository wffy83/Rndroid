// Copyright (C) 2016 and later: Unicode, Inc. and others.
// License & terms of use: http://www.unicode.org/copyright.html
//! ICUResourceBundle.getAliasedResource path parsing. Container/requested/parent
//! traversal remains in the same bundle owner; neither Reader nor ZoneMeta resolves it.

use std::collections::HashSet;

#[derive(Debug)]
pub(super) enum Error {
    CircularReference,
    /// Original String.substring(begin, end, length) failure, not MissingResource.
    Substring {
        begin: i32,
        end: i32,
        length: i32,
    },
    Allocation,
}

pub(super) struct Target {
    pub base_name: Vec<u16>,
    pub locale: Vec<u16>,
    /// None reuses the source node's key path; Some(empty) means zero keys and
    /// ultimately a missing resource. A trailing slash must not return the root.
    pub key_path: Option<Vec<u16>>,
    /// /LOCALE/ resolves from the original requested node's top container.
    pub requested: bool,
}

fn text(value: &str) -> Vec<u16> {
    value.encode_utf16().collect()
}
fn substring(input: &[u16], begin: i32, end: i32) -> Result<Vec<u16>, Error> {
    if begin < 0 || end > input.len() as i32 || end < begin {
        return Err(Error::Substring {
            begin,
            end,
            length: input.len() as i32,
        });
    }
    Ok(input[begin as usize..end as usize].to_vec())
}

pub(super) fn parse(
    path: &[u16],
    base_name: &[u16],
    icu_base: &[u16],
    visited: &mut HashSet<Vec<u16>>,
) -> Result<Target, Error> {
    if visited.contains(path) {
        return Err(Error::CircularReference);
    }
    visited.try_reserve(1).map_err(|_| Error::Allocation)?;
    // AOSP does not remove an entry after traversing it. Keep the same visited
    // set through all keys of this alias, not an independent set per segment.
    visited.insert(path.to_vec());
    let (mut bundle, locale, mut key_path) = if path.first() == Some(&47) {
        let i = path[1..]
            .iter()
            .position(|unit| *unit == 47)
            .map(|i| i as i32 + 1)
            .unwrap_or(-1);
        let j = path[(i + 1) as usize..]
            .iter()
            .position(|unit| *unit == 47)
            .map(|j| j as i32 + i + 1)
            .unwrap_or(-1);
        let bundle = substring(path, 1, i)?;
        if j < 0 {
            (bundle, substring(path, i + 1, path.len() as i32)?, None)
        } else {
            (
                bundle,
                substring(path, i + 1, j)?,
                Some(substring(path, j + 1, path.len() as i32)?),
            )
        }
    } else if let Some(i) = path.iter().position(|unit| *unit == 47) {
        (
            base_name.to_vec(),
            path[..i].to_vec(),
            Some(path[i + 1..].to_vec()),
        )
    } else {
        (base_name.to_vec(), path.to_vec(), None)
    };
    let icudata = text("ICUDATA");
    if path.first() == Some(&47) && bundle == icudata {
        bundle = icu_base.to_vec();
    } else if path.first() == Some(&47) && bundle.windows(icudata.len()).any(|part| part == icudata)
    {
        if let Some(i) = bundle.iter().position(|unit| *unit == 45) {
            let mut expanded = icu_base.to_vec();
            expanded.push(47);
            expanded.extend_from_slice(&bundle[i + 1..]);
            bundle = expanded;
        }
    }
    let requested = bundle == text("LOCALE");
    if requested {
        bundle = base_name.to_vec();
        key_path = Some(substring(path, 8, path.len() as i32)?);
    }
    Ok(Target {
        base_name: bundle,
        locale,
        key_path,
        requested,
    })
}

/// countPathKeys/getResPathKeys preserve leading, repeated and trailing separators.
pub(super) fn keys(path: &[u16]) -> Vec<Vec<u16>> {
    if path.is_empty() {
        Vec::new()
    } else {
        path.split(|unit| *unit == 47)
            .map(<[u16]>::to_vec)
            .collect()
    }
}
