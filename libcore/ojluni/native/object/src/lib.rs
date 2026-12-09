// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Original java.lang.Object default toString, without VM class/heap machinery.
#![deny(warnings)]
#![deny(missing_docs)]

#[cfg(not(native_framework_libcore))]
extern crate self as native_java_lang_object;

#[cfg(target_os = "android")]
mod sdk_owner;

/// Original getClass().getName() + "@" + Integer.toHexString(hashCode()).
/// The concrete owner supplies its actual class and default whole-object hash;
/// subclasses with overrides must not call this as a replacement for their body.
/// Allocation failure is an original OOME fact, converted by the caller's existing
/// Throwable boundary. This formatting body needs no object/identity map or cached String.
pub fn default_to_string(class_name: &str, identity_hash_code: i32)
    -> Result<Vec<u16>, std::collections::TryReserveError> {
    let bits = identity_hash_code as u32;
    let digits = (8 - bits.leading_zeros() / 4).max(1);
    let mut output = Vec::new();
    output.try_reserve_exact(class_name.encode_utf16().count().saturating_add(1 + digits as usize))?;
    output.extend(class_name.encode_utf16());
    output.push(u16::from(b'@'));
    for position in (0..digits).rev() {
        let digit = ((bits >> (position * 4)) & 15) as u8;
        output.push(u16::from(if digit < 10 { b'0' + digit } else { b'a' + digit - 10 }));
    }
    Ok(output)
}

use std::sync::{Once,atomic::{AtomicI32,AtomicU32,Ordering}};
static HASH_INIT:Once=Once::new();
static HASH_SEED:AtomicU32=AtomicU32::new(0);
fn generate_identity_hash()->i32 {
    HASH_INIT.call_once(|| {
        extern "C" {fn time(out:*mut std::os::raw::c_long)->std::os::raw::c_long;}
        let now=unsafe{time(std::ptr::null_mut())} as u32;
        HASH_SEED.store(987654321u32.wrapping_add(now),Ordering::Relaxed);
    });
    loop {
        let old=HASH_SEED.load(Ordering::Relaxed);
        let next=old.wrapping_mul(1103515245).wrapping_add(12345);
        if HASH_SEED.compare_exchange_weak(old,next,Ordering::Relaxed,Ordering::Relaxed).is_ok()
            && old&0x0fff_ffff!=0{return (old&0x0fff_ffff) as i32;}
    }
}
/// Original Object identity hash, shared once by CoreOj. The caller supplies
/// the zero-initialized field of its actual object allocation, retained by all
/// aliases; only this function writes that slot. The hash is stable, nonzero,
/// low 28 bits and may collide. It is neither an equality token nor an address.
/// ART lockword/GC storage is removed; original lazy installation/CAS remains.
#[inline(never)]
pub fn identity_hash_code(slot:&AtomicI32)->i32 {
    let installed=slot.load(Ordering::Relaxed);
    if installed!=0{return installed;}
    let candidate=generate_identity_hash();
    match slot.compare_exchange(0,candidate,Ordering::Relaxed,Ordering::Relaxed){
        Ok(_)=>candidate,Err(installed)=>installed,
    }
}
