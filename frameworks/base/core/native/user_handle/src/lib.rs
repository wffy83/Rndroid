// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source references and their copyright notices:
// frameworks/base/core/java/android/os/UserHandle.java
//   Copyright (C) 2011 The Android Open Source Project

//! Stateless Android UserHandle value operations, shared by Framework consumers.

/// Original per-user UID range.
pub const PER_USER_RANGE: i32 = 100_000;
/// All users.
pub const USER_ALL: i32 = -1;
/// Current foreground user.
pub const USER_CURRENT: i32 = -2;
/// Current user, or this caller's user when cross-user access is unavailable.
pub const USER_CURRENT_OR_SELF: i32 = -3;
/// Undefined user sentinel.
pub const USER_NULL: i32 = -10_000;
/// Original deprecated owner identifier.
pub const USER_OWNER: i32 = 0;
/// System user.
pub const USER_SYSTEM: i32 = 0;
/// System user's serial number.
pub const USER_SERIAL_SYSTEM: i32 = 0;
/// Android enables multi-user UID composition.
pub const MU_ENABLED: bool = true;
/// First secondary-user identifier covered by the fixed cache.
pub const MIN_SECONDARY_USER_ID: i32 = 10;
/// Largest secondary-user identifier from the original int division.
pub const MAX_SECONDARY_USER_ID: i32 = i32::MAX / PER_USER_RANGE;
/// Invalid group identifier.
pub const ERR_GID: i32 = -1;
/// Original Process.ROOT_UID alias.
pub const AID_ROOT: i32 = 0;
/// Original Process.FIRST_APPLICATION_UID alias.
pub const AID_APP_START: i32 = 10_000;
/// Original Process.LAST_APPLICATION_UID alias.
pub const AID_APP_END: i32 = 19_999;
/// Original Process.FIRST_SHARED_APPLICATION_GID alias.
pub const AID_SHARED_GID_START: i32 = 50_000;
/// Original Process.FIRST_APPLICATION_CACHE_GID alias.
pub const AID_CACHE_GID_START: i32 = 20_000;
/// Original extra-cache bound, followed by random removal before insertion.
pub const MAX_EXTRA_USER_HANDLE_CACHE_SIZE: usize = 32;
const FIRST_APPLICATION_UID: u32 = 10_000;
const FIRST_APP_ZYGOTE_ISOLATED_UID: u32 = 90_000;
const LAST_APP_ZYGOTE_ISOLATED_UID: u32 = 98_999;
const FIRST_ISOLATED_UID: u32 = 99_000;
const LAST_ISOLATED_UID: u32 = 99_999;

/// Android 14 UserHandle.getUserId; signed Java division truncates toward zero.
pub fn get_user_id(uid: i32) -> i32 {
    uid / PER_USER_RANGE
}

/// Android 14 UserHandle.getAppId, including the signed remainder for INVALID_UID.
pub fn get_app_id(uid: i32) -> i32 {
    uid % PER_USER_RANGE
}

/// Android 14 UserHandle.getCacheAppGid, including -1 for non-application UIDs.
pub fn get_cache_app_gid(uid: i32) -> i32 {
    get_cache_app_gid_for_user(get_user_id(uid),get_app_id(uid))
}

/// Android 14 UserHandle.getUid (MU_ENABLED): preserve negative app IDs and Java int overflow.
pub fn get_uid(user_id: i32, app_id: i32) -> i32 {
    if app_id < 0 { app_id } else {
        user_id.wrapping_mul(PER_USER_RANGE).wrapping_add(get_app_id(app_id))
    }
}

/// Android 14 UserHandle.isCore excludes negative UIDs before testing the app ID.
pub fn is_core(uid: i32) -> bool {
    uid >= 0 && get_app_id(uid) < FIRST_APPLICATION_UID as i32
}

/// Original isSameUser, including signed Java division for negative UIDs.
pub fn is_same_user(first: i32, second: i32) -> bool {
    get_user_id(first) == get_user_id(second)
}
/// Original isSameApp, comparing the signed app-id remainder.
pub fn is_same_app(first: i32, second: i32) -> bool {
    get_app_id(first) == get_app_id(second)
}
/// Original isApp rejects nonpositive UIDs before the application-id range.
pub fn is_app(uid: i32) -> bool {
    uid > 0 && (AID_APP_START..=AID_APP_END).contains(&get_app_id(uid))
}
/// Original getUserGid, using Process.SHARED_USER_GID.
pub fn get_user_gid(user_id: i32) -> i32 { get_uid(user_id, 9997) }
/// Original getSharedAppGid(uid), stripping the user before classification.
pub fn get_shared_app_gid(uid: i32) -> i32 {
    get_shared_app_gid_for_user(get_user_id(uid), get_app_id(uid))
}
/// Original two-argument getSharedAppGid intentionally ignores userId.
pub fn get_shared_app_gid_for_user(_user_id: i32, app_id: i32) -> i32 {
    if (AID_APP_START..=AID_APP_END).contains(&app_id) {
        app_id - AID_APP_START + AID_SHARED_GID_START
    } else if (AID_ROOT..=AID_APP_START).contains(&app_id) { app_id }
    else { ERR_GID }
}
/// Original getAppIdFromSharedAppGid, including negative signed remainders.
pub fn get_app_id_from_shared_app_gid(gid: i32) -> i32 {
    let app_id = get_app_id(gid).wrapping_add(AID_APP_START).wrapping_sub(AID_SHARED_GID_START);
    if !(0..AID_SHARED_GID_START).contains(&app_id) { ERR_GID } else { app_id }
}
/// Original isSharedAppGid delegates to that same inverse mapping.
pub fn is_shared_app_gid(uid: i32) -> bool { get_app_id_from_shared_app_gid(uid) != ERR_GID }
/// Original two-argument getCacheAppGid.
pub fn get_cache_app_gid_for_user(user_id: i32, app_id: i32) -> i32 {
    if (AID_APP_START..=AID_APP_END).contains(&app_id) {
        get_uid(user_id, app_id - AID_APP_START + AID_CACHE_GID_START)
    } else { ERR_GID }
}

/// Original append/print overloads, kept distinct at each original call site.
/// This has no writer, buffering, monitor or formatting state of its own.
pub trait UidFormatter{
    /// Original output failure, including an actual overriding receiver's CF.
    type Error;
    /// Original append(int) or print(int), not a single-character write.
    fn integer(&mut self,value:i32)->Result<(),Self::Error>;
    /// Original append(char) or print(char).
    fn character(&mut self,value:u16)->Result<(),Self::Error>;
    /// Original static UTF-16 String literal argument.
    fn text(&mut self,value:&[u16])->Result<(),Self::Error>;
}
/// Original formatUid control flow for BOTH Java overloads. Android callers
/// supply Process.isIsolated through the original UserHandle positive check.
pub fn format_uid_into<F:UidFormatter>(out:&mut F,uid:i32,is_isolated:impl Fn(i32)->bool)->Result<(),F::Error>{
    if uid < FIRST_APPLICATION_UID as i32 {
        return out.integer(uid);
    }
    out.character(117)?;
    out.integer(get_user_id(uid))?;
    let app_id=get_app_id(uid);
    if is_isolated(app_id){
        if app_id>FIRST_ISOLATED_UID as i32{
            out.character(105)?;
            out.integer(app_id-FIRST_ISOLATED_UID as i32)
        } else {
            out.text(&[97,105])?;
            out.integer(app_id-FIRST_APP_ZYGOTE_ISOLATED_UID as i32)
        }
    }else if app_id>=FIRST_APPLICATION_UID as i32{
        out.character(97)?;
        out.integer(app_id-FIRST_APPLICATION_UID as i32)
    } else {
        out.character(115)?;
        out.integer(app_id)
    }
}
/// Existing Native UTF-8 value facade. Original Java StringBuilder/PrintWriter
/// receiver APIs use the same control flow with their real per-call operations.
pub fn format_uid(uid: i32) -> String {
    struct Output(String);
    impl UidFormatter for Output{
        type Error=std::fmt::Error;
        fn integer(&mut self,value:i32)->Result<(),Self::Error>{
            use std::fmt::Write;write!(&mut self.0,"{value}")
        }
        fn character(&mut self,value:u16)->Result<(),Self::Error>{self.0.push(char::from(value as u8));Ok(())}
        fn text(&mut self,value:&[u16])->Result<(),Self::Error>{
            for &unit in value{self.character(unit)?;}Ok(())
        }
    }
    let mut out=Output(String::new());
    format_uid_into(&mut out,uid,|app_id|{
        (FIRST_ISOLATED_UID..=LAST_ISOLATED_UID).contains(&(app_id as u32))
        ||(FIRST_APP_ZYGOTE_ISOLATED_UID..=LAST_APP_ZYGOTE_ISOLATED_UID).contains(&(app_id as u32))
    }).expect("String formatter's literal and primitive writes do not fail");
    out.0
}
