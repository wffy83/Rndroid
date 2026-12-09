// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: GPL-2.0-only WITH Classpath-exception-2.0
//! java.net.URI's raw value parsing/resolve/normalize used by handleExternalEntity.
//! No URL opening, host resolution, sockets, public URI class or provider layer.
#[cfg(native_core_oj_image)]
use crate::native_core_oj;
use native_handler_runtime::CallbackFailure;
struct Uri<'a> {
    scheme: Option<&'a [u16]>,
    authority: Option<&'a [u16]>,
    server: Option<Server<'a>>,
    path: &'a [u16],
    query: Option<&'a [u16]>,
    fragment: Option<&'a [u16]>,
    opaque: bool,
}
fn fail(input: &[u16], reason: &str, index: usize) -> CallbackFailure {
    native_throwable_sdk::uri_syntax_exception(
        Some(input),
        Some(&reason.encode_utf16().collect::<Vec<_>>()),
        index as i32,
    )
}
fn alpha(c: u16) -> bool {
    matches!(c, 65..=90 | 97..=122)
}
fn digit(c: u16) -> bool {
    matches!(c, 48..=57)
}
fn hex(c: u16) -> bool {
    digit(c) || matches!(c, 65..=70 | 97..=102)
}
fn visible(c: u16) -> bool {
    c > 159 && !matches!(c, 160 | 5760 | 8192..=8202 | 8232..=8233 | 8239 | 8287 | 12288)
}
fn check(
    input: &[u16],
    start: usize,
    end: usize,
    punctuation: &[u8],
    what: &str,
) -> Result<(), CallbackFailure> {
    let mut i = start;
    while i < end {
        let c = input[i];
        if alpha(c)
            || digit(c)
            || b"-_.!~*'()".iter().any(|&v| c == u16::from(v))
            || punctuation.iter().any(|&v| c == u16::from(v))
            || visible(c)
        {
            i += 1;
            continue;
        }
        if c == 37 {
            if i + 3 <= end && hex(input[i + 1]) && hex(input[i + 2]) {
                i += 3;
                continue;
            }
            return Err(fail(input, "Malformed escape pair", i));
        }
        return Err(fail(input, &format!("Illegal character in {what}"), i));
    }
    Ok(())
}
fn find(input: &[u16], start: usize, stops: &[u8]) -> usize {
    (start..input.len())
        .find(|&i| stops.iter().any(|&s| input[i] == u16::from(s)))
        .unwrap_or(input.len())
}
#[derive(Clone, Copy)]
struct Server<'a> {
    user_info: Option<&'a [u16]>,
    host: &'a [u16],
    port: i32,
}
fn scan(
    input: &[u16],
    start: usize,
    end: usize,
    punctuation: &[u8],
    escaped: bool,
    percent: bool,
) -> Result<usize, CallbackFailure> {
    let mut p = start;
    while p < end {
        let c = input[p];
        if alpha(c)
            || digit(c)
            || b"-_.!~*'()".iter().any(|&v| c == u16::from(v))
            || punctuation.iter().any(|&v| c == u16::from(v))
            || percent && c == 37
        {
            p += 1;
            continue;
        }
        if escaped {
            if c == 37 {
                if p + 3 <= end && hex(input[p + 1]) && hex(input[p + 2]) {
                    p += 3;
                    continue;
                }
                return Err(fail(input, "Malformed escape pair", p));
            }
            if visible(c) {
                p += 1;
                continue;
            }
        }
        break;
    }
    Ok(p)
}
fn parse_int(input: &[u16], start: usize, end: usize) -> Result<i32, CallbackFailure> {
    if let Some(value) = native_core_oj::native_decimal_parse::i32_from_utf16(&input[start..end]) {
        return Ok(value);
    }
    let mut message = Vec::new();
    message
        .try_reserve_exact(end - start + 22)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    message.extend("For input string: \"".encode_utf16());
    message.extend_from_slice(&input[start..end]);
    message.push(34);
    Err(native_throwable_sdk::number_format_message(Some(&message)))
}
fn digits(input: &[u16], start: usize, end: usize) -> usize {
    let mut p = start;
    while p < end && digit(input[p]) {
        p += 1;
    }
    p
}
fn scan_byte(input: &[u16], start: usize, end: usize) -> Result<usize, CallbackFailure> {
    let q = digits(input, start, end);
    if q <= start {
        return Ok(q);
    }
    Ok(if parse_int(input, start, q)? > 255 {
        start
    } else {
        q
    })
}
fn scan_ipv4(
    input: &[u16],
    start: usize,
    end: usize,
    strict: bool,
) -> Result<Option<usize>, CallbackFailure> {
    let mut m = start;
    while m < end && (digit(input[m]) || input[m] == 46) {
        m += 1;
    }
    if m <= start || strict && m != end {
        return Ok(None);
    }
    let mut p = start;
    for part in 0..4 {
        let q = scan_byte(input, p, m)?;
        if q <= p {
            return Err(fail(input, "Malformed IPv4 address", q));
        }
        p = q;
        if part == 3 {
            if q < m {
                return Err(fail(input, "Malformed IPv4 address", q));
            }
            return Ok(Some(q));
        }
        let q = if p < m && input[p] == 46 { p + 1 } else { p };
        if q <= p {
            return Err(fail(input, "Malformed IPv4 address", q));
        }
        p = q;
    }
    unreachable!("four original IPv4 octets")
}
fn take_ipv4(
    input: &[u16],
    start: usize,
    end: usize,
    expected: &str,
) -> Result<usize, CallbackFailure> {
    scan_ipv4(input, start, end, true)?
        .filter(|&p| p > start)
        .ok_or_else(|| fail(input, &format!("Expected {expected}"), start))
}
fn scan_hex_seq(
    input: &[u16],
    start: usize,
    end: usize,
    count: &mut i32,
) -> Result<Option<usize>, CallbackFailure> {
    let scan_hex = |mut p| {
        while p < end && hex(input[p]) {
            p += 1;
        }
        p
    };
    let mut p = start;
    let mut q = scan_hex(p);
    if q <= p || input.get(q) == Some(&46) {
        return Ok(None);
    }
    if q > p + 4 {
        return Err(fail(input, "IPv6 hexadecimal digit sequence too long", p));
    }
    *count += 2;
    p = q;
    while p < end {
        if input[p] != 58 || input.get(p + 1) == Some(&58) {
            break;
        }
        p += 1;
        q = scan_hex(p);
        if q <= p {
            return Err(fail(input, "Expected digits for an IPv6 address", p));
        }
        if input.get(q) == Some(&46) {
            p -= 1;
            break;
        }
        if q > p + 4 {
            return Err(fail(input, "IPv6 hexadecimal digit sequence too long", p));
        }
        *count += 2;
        p = q;
    }
    Ok(Some(p))
}
fn scan_hex_post(
    input: &[u16],
    start: usize,
    end: usize,
    count: &mut i32,
) -> Result<usize, CallbackFailure> {
    let mut p = start;
    if p == end {
        return Ok(p);
    }
    if let Some(q) = scan_hex_seq(input, p, end, count)? {
        p = q;
        if p < end && input[p] == 58 {
            p = take_ipv4(input, p + 1, end, "hex digits or IPv4 address")?;
            *count += 4;
        }
    } else {
        p = take_ipv4(input, p, end, "hex digits or IPv4 address")?;
        *count += 4;
    }
    Ok(p)
}
fn ipv6(input: &[u16], start: usize, end: usize) -> Result<(), CallbackFailure> {
    let mut p = start;
    let mut count = 0;
    let mut compressed = false;
    if let Some(q) = scan_hex_seq(input, p, end, &mut count)? {
        p = q;
        if p + 1 < end && input[p..p + 2] == [58, 58] {
            compressed = true;
            p = scan_hex_post(input, p + 2, end, &mut count)?;
        } else if p < end && input[p] == 58 {
            p = take_ipv4(input, p + 1, end, "IPv4 address")?;
            count += 4;
        }
    } else if p + 1 < end && input[p..p + 2] == [58, 58] {
        compressed = true;
        p = scan_hex_post(input, p + 2, end, &mut count)?;
    }
    if p < end {
        return Err(fail(input, "Malformed IPv6 address", start));
    }
    if count > 16 {
        return Err(fail(input, "IPv6 address too long", start));
    }
    if !compressed && count < 16 {
        return Err(fail(input, "IPv6 address too short", start));
    }
    if compressed && count == 16 {
        return Err(fail(input, "Malformed IPv6 address", start));
    }
    Ok(())
}
fn hostname(input: &[u16], start: usize, end: usize) -> Result<usize, CallbackFailure> {
    let mut p = start;
    let mut last = None;
    loop {
        let mut q = p;
        while q < end && (alpha(input[q]) || digit(input[q])) {
            q += 1;
        }
        if q <= p {
            break;
        }
        last = Some(p);
        p = q;
        while q < end && (alpha(input[q]) || digit(input[q]) || matches!(input[q], 45 | 95)) {
            q += 1;
        }
        if q > p {
            if input[q - 1] == 45 {
                return Err(fail(input, "Illegal character in hostname", q - 1));
            }
            p = q;
        }
        if p >= end || input[p] != 46 {
            break;
        }
        p += 1;
        if p == end {
            break;
        }
    }
    if p < end && input[p] != 58 {
        return Err(fail(input, "Illegal character in hostname", p));
    }
    let last = last.ok_or_else(|| fail(input, "Expected hostname", start))?;
    if last > start && !alpha(input[last]) {
        return Err(fail(input, "Illegal character in hostname", last));
    }
    Ok(p)
}
fn parse_server(input: &[u16], start: usize, end: usize) -> Result<Server<'_>, CallbackFailure> {
    let mut p = start;
    let mut user_info = None;
    if let Some(q) = (p..end).find(|&i| input[i] == 64) {
        check(input, p, q, b";:&=+$,", "user info")?;
        user_info = Some(&input[p..q]);
        p = q + 1;
    }
    let host_start = p;
    if input.get(p) == Some(&91) {
        p += 1;
        let q = (p..end).find(|&i| input[i] == 93).unwrap_or(end);
        if q <= p || q == end {
            return Err(fail(input, "Expected closing bracket for IPv6 address", q));
        }
        let r = (p..q).find(|&i| input[i] == 37).unwrap_or(q);
        if r > p {
            ipv6(input, p, r)?;
            if r + 1 == q {
                return Err(native_throwable_sdk::uri_syntax_exception(
                    Some(input),
                    Some(&"scope id expected".encode_utf16().collect::<Vec<_>>()),
                    -1,
                ));
            }
            for i in r.saturating_add(1)..q {
                if !(alpha(input[i]) || digit(input[i]) || matches!(input[i], 95 | 46)) {
                    return Err(fail(input, "Illegal character in scope id", i));
                }
            }
        } else {
            ipv6(input, p, q)?;
        }
        p = q + 1;
    } else {
        let ipv4 = match scan_ipv4(input, p, end, false) {
            Ok(result) => result.filter(|&q| q > p && (q == end || input[q] == 58)),
            Err(error)
                if native_throwable_sdk::has_catch_membership(
                    &error,
                    native_throwable_sdk::CatchMembership::UriSyntax,
                ) || native_throwable_sdk::has_catch_membership(
                    &error,
                    native_throwable_sdk::CatchMembership::NumberFormat,
                ) =>
            {
                None
            }
            Err(error) => return Err(error),
        };
        p = match ipv4 {
            Some(q) => q,
            None => hostname(input, p, end)?,
        };
    }
    let host = &input[host_start..p];
    let mut port = -1;
    if p < end && input[p] == 58 {
        p += 1;
        let q = end;
        if q > p {
            let digit_end = digits(input, p, q);
            if digit_end < q {
                return Err(fail(input, "Illegal character in port number", digit_end));
            }
            port = match parse_int(input, p, q) {
                Ok(port) => port,
                Err(error)
                    if native_throwable_sdk::has_catch_membership(
                        &error,
                        native_throwable_sdk::CatchMembership::NumberFormat,
                    ) =>
                {
                    return Err(fail(input, "Malformed port number", p))
                }
                Err(error) => return Err(error),
            };
            p = q;
        }
    }
    if p < end {
        return Err(fail(input, "Expected port number", p));
    }
    Ok(Server {
        user_info,
        host,
        port,
    })
}
fn authority(
    input: &[u16],
    start: usize,
    end: usize,
) -> Result<Option<Server<'_>>, CallbackFailure> {
    let percent = (start..end).find(|&i| input[i] == 93).unwrap_or(end) > start;
    let server_chars = scan(input, start, end, b";:&=+$,.:@[]", true, percent)? == end;
    let registry_chars = scan(input, start, end, b"$,;:@&=+", true, false)? == end;
    if registry_chars && !server_chars {
        return Ok(None);
    }
    if server_chars {
        match parse_server(input, start, end) {
            Ok(server) => return Ok(Some(server)),
            Err(error)
                if native_throwable_sdk::has_catch_membership(
                    &error,
                    native_throwable_sdk::CatchMembership::UriSyntax,
                ) =>
            {
                if registry_chars {
                    return Ok(None);
                }
                return Err(error);
            }
            Err(error) => return Err(error),
        }
    }
    if registry_chars {
        Ok(None)
    } else {
        Err(fail(input, "Illegal character in authority", start))
    }
}
fn parse(input: &[u16]) -> Result<Uri<'_>, CallbackFailure> {
    let mut p = 0;
    let mut scheme = None;
    let end_scheme = find(input, 0, b"/:?#");
    if input.get(end_scheme) == Some(&58) {
        if end_scheme == 0 {
            return Err(fail(input, "Expected scheme name", 0));
        }
        for i in 0..end_scheme {
            if !(alpha(input[i]) || i > 0 && (digit(input[i]) || matches!(input[i], 43 | 45 | 46)))
            {
                return Err(fail(input, "Illegal character in scheme name", i));
            }
        }
        scheme = Some(&input[..end_scheme]);
        p = end_scheme + 1;
        if input.get(p) != Some(&47) {
            let end = find(input, p, b"#");
            if end <= p {
                return Err(fail(input, "Expected scheme-specific part", p));
            }
            check(input, p, end, b";/?:@&=+$,[]", "opaque part")?;
            if end < input.len() {
                check(input, end + 1, input.len(), b";/?:@&=+$,[]", "fragment")?;
            }
            return Ok(Uri {
                scheme,
                authority: None,
                server: None,
                path: &input[p..end],
                query: None,
                fragment: (end < input.len()).then(|| &input[end + 1..]),
                opaque: true,
            });
        }
    }
    let mut auth = None;
    let mut server = None;
    if input.get(p..p + 2) == Some(&[47, 47]) {
        p += 2;
        let end = find(input, p, b"/?#");
        if end > p {
            server = authority(input, p, end)?;
            auth = Some(&input[p..end]);
            p = end;
        } else if end == input.len() {
            return Err(fail(input, "Expected authority", p));
        }
    }
    let end = find(input, p, b"?#");
    check(input, p, end, b":@&=+$,;/", "path")?;
    let path = &input[p..end];
    p = end;
    let mut query = None;
    if input.get(p) == Some(&63) {
        p += 1;
        let end = find(input, p, b"#");
        check(input, p, end, b";/?:@&=+$,[]", "query")?;
        query = Some(&input[p..end]);
        p = end;
    }
    let fragment = if input.get(p) == Some(&35) {
        p += 1;
        check(input, p, input.len(), b";/?:@&=+$,[]", "fragment")?;
        Some(&input[p..])
    } else {
        None
    };
    Ok(Uri {
        scheme,
        authority: auth,
        server,
        path,
        query,
        fragment,
        opaque: false,
    })
}
fn copy(value: &[u16]) -> Result<Vec<u16>, CallbackFailure> {
    let mut out = Vec::new();
    out.try_reserve_exact(value.len())
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    out.extend_from_slice(value);
    Ok(out)
}
fn normalize(path: &[u16]) -> Result<Vec<u16>, CallbackFailure> {
    let absolute = path.first() == Some(&47);
    let mut segments = Vec::<(usize, &[u16], bool)>::new();
    segments
        .try_reserve_exact(path.split(|&c| c == 47).filter(|v| !v.is_empty()).count())
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    let mut start = 0;
    let mut ordinal = 0;
    for end in 0..=path.len() {
        if end != path.len() && path[end] != 47 {
            continue;
        }
        let s = &path[start..end];
        if !s.is_empty() {
            if s == [46, 46] {
                segments.pop();
            } else if s != [46] {
                segments.push((ordinal, s, end < path.len()));
            }
            ordinal += 1;
        }
        start = end + 1;
    }
    let mut out = Vec::new();
    out.try_reserve_exact(
        path.len()
            .checked_add(2)
            .ok_or_else(native_throwable_sdk::out_of_memory_failure)?,
    )
    .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    if absolute {
        out.push(47);
    }
    if !absolute
        && segments
            .first()
            .map_or(false, |(ordinal, s, _)| *ordinal != 0 && s.contains(&58))
    {
        out.extend_from_slice(&[46, 47]);
    }
    for (index, (_, segment, slash)) in segments.iter().enumerate() {
        out.extend_from_slice(segment);
        if index + 1 < segments.len() || *slash {
            out.push(47);
        }
    }
    Ok(out)
}
pub(super) fn resolve(base: &[u16], child: &[u16]) -> Result<Vec<u16>, CallbackFailure> {
    let child_uri = parse(child)?;
    if child_uri.scheme.is_some() || child_uri.opaque {
        return copy(child);
    }
    let base_uri = parse(base)?;
    if base_uri.opaque {
        return copy(child);
    }
    if child_uri.authority.is_none()
        && child_uri.path.is_empty()
        && child_uri.query.is_none()
        && child_uri.fragment.is_some()
        && child_uri.fragment == base_uri.fragment
    {
        return copy(base);
    }
    let auth = child_uri.authority.or(base_uri.authority);
    let server = if child_uri.authority.is_some() {
        child_uri.server
    } else {
        base_uri.server
    };
    let mut path = copy(child_uri.path)?;
    let mut query = child_uri.query;
    if child_uri.authority.is_none() {
        if path.is_empty() {
            path = copy(base_uri.path)?;
            query = query.or(base_uri.query);
        } else if path.first() == Some(&47) {
            path = normalize(&path)?;
        } else {
            let end = base_uri
                .path
                .iter()
                .rposition(|&c| c == 47)
                .map_or(0, |p| p + 1);
            let mut joined = copy(&base_uri.path[..end])?;
            joined
                .try_reserve(path.len())
                .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
            joined.extend_from_slice(&path);
            path = normalize(&joined)?;
        }
    }
    let mut out = Vec::new();
    let capacity = base
        .len()
        .checked_add(child.len())
        .and_then(|v| v.checked_add(8))
        .ok_or_else(native_throwable_sdk::out_of_memory_failure)?;
    out.try_reserve_exact(capacity)
        .map_err(|_| native_throwable_sdk::out_of_memory_failure())?;
    if let Some(scheme) = base_uri.scheme {
        out.extend_from_slice(scheme);
        out.push(58);
    }
    if let Some(server) = server {
        out.extend_from_slice(&[47, 47]);
        if let Some(user_info) = server.user_info {
            out.extend_from_slice(user_info);
            out.push(64);
        }
        out.extend_from_slice(server.host);
        if server.port != -1 {
            out.push(58);
            out.extend(server.port.to_string().encode_utf16());
        }
    } else if let Some(auth) = auth {
        out.extend_from_slice(&[47, 47]);
        out.extend_from_slice(auth);
    }
    out.extend_from_slice(&path);
    if let Some(query) = query {
        out.push(63);
        out.extend_from_slice(query);
    }
    if let Some(fragment) = child_uri.fragment {
        out.push(35);
        out.extend_from_slice(fragment);
    }
    Ok(out)
}
