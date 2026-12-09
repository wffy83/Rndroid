/*
 * Copyright (c) 2002, 2021, Oracle and/or its affiliates. All rights reserved.
 * DO NOT ALTER OR REMOVE COPYRIGHT NOTICES OR THIS FILE HEADER.
 *
 * This code is free software; you can redistribute it and/or modify it
 * under the terms of the GNU General Public License version 2 only, as
 * published by the Free Software Foundation.  Oracle designates this
 * particular file as subject to the "Classpath" exception as provided
 * by Oracle in the LICENSE file that accompanied this code.
 *
 * This code is distributed in the hope that it will be useful, but WITHOUT
 * ANY WARRANTY; without even the implied warranty of MERCHANTABILITY or
 * FITNESS FOR A PARTICULAR PURPOSE.  See the GNU General Public License
 * version 2 for more details (a copy is included in the LICENSE file that
 * accompanied this code).
 *
 * You should have received a copy of the GNU General Public License version
 * 2 along with this work; if not, write to the Free Software Foundation,
 * Inc., 51 Franklin St, Fifth Floor, Boston, MA 02110-1301 USA.
 *
 * Please contact Oracle, 500 Oracle Parkway, Redwood Shores, CA 94065 USA
 * or visit www.oracle.com if you need additional information or have any
 * questions.
 */
//! Character.toUpperCase's original ASCII gates and mature ICU peer; no character database.

#[cfg(not(native_framework_libcore))]
extern crate self as native_character_client;

/// Original Character.isWhitespace(char) fast path. In particular Android 14's
/// Java gate includes U+180E; replacing this with ICU's property would differ.
pub fn is_whitespace_char(ch: u16) -> bool {
    let ch = u32::from(ch);
    if (0x1c..=0x20).contains(&ch) || (0x09..=0x0d).contains(&ch) { return true; }
    if ch < 0x1000 { return false; }
    if ch == 0x1680 || ch == 0x180e { return true; }
    if ch < 0x2000 || ch == 0x2007 || ch == 0x202f { return false; }
    ch <= 0x200a || ch == 0x2028 || ch == 0x2029 || ch == 0x205f || ch == 0x3000
}
extern "C" {
    fn native_character_upper(code_point: i32) -> i32;
    fn native_character_lower(code_point: i32) -> i32;
    fn native_character_is_lower(code_point: i32) -> bool;
    fn native_character_is_upper(code_point: i32) -> bool;
    fn native_character_is_title(code_point: i32) -> bool;
    fn native_character_digit(code_point: i32, radix: i32) -> i32;
    fn native_character_type(code_point: i32) -> i32;
    fn native_character_directionality(code_point: i32) -> i32;
}
/// Original char overload, without combining adjacent UTF-16 surrogate units.
pub fn lower_char(ch: u16) -> u16 { lower(i32::from(ch)) as u16 }
/// Original ASCII gates followed by the same mature ICU4C toLowerCaseImpl peer.
pub fn lower(code_point: i32) -> i32 {
    if (65..=90).contains(&code_point) { code_point + 32 }
    else if code_point < 128 { code_point }
    else { unsafe { native_character_lower(code_point) } }
}
/// Original Character.isLowerCase(int), using the original ICU character data.
pub fn is_lower(code_point: i32) -> bool { unsafe { native_character_is_lower(code_point) } }
/// Original Character.isUpperCase(int), not a General_Category approximation.
pub fn is_upper(code_point: i32) -> bool { unsafe { native_character_is_upper(code_point) } }
/// Original Character.isTitleCase(int), on the same ICU4C data as the JNI peer.
pub fn is_title(code_point: i32) -> bool { unsafe { native_character_is_title(code_point) } }
/// Original Java category mapping (the RI skips 17), on this platform's SAME
/// mature ICU4C character data. Invalid code points retain ICU's UNASSIGNED.
pub fn get_type(code_point:i32)->i32{
    let value=unsafe{native_character_type(code_point)};
    if value<=16{value}else{value+1}
}
/// Actual Android API entry point; the old Rust owner remains the CoreOj fold.
// API: M:java.lang.Character#getType(int)
#[no_mangle]
pub extern "C" fn native_character_sdk_get_type(code_point:i32)->i32{get_type(code_point)}
/// Original Character.isDigit(int), with Android's ASCII gate and ICU Nd category.
pub fn is_digit(code_point:i32)->bool{
    if (48..=57).contains(&code_point){true}
    else if code_point<128{false}
    else{unsafe{native_character_type(code_point)==9}}
}
/// Original Character.isLetter(int), sharing the original mature ICU data.
pub fn is_letter(code_point:i32)->bool{
    matches!(unsafe{native_character_type(code_point)},1..=5)
}
/// Stateless Android API projection into this same CoreOj/ICU owner.
// API: M:java.lang.Character#isDigit(int)
#[no_mangle]
pub extern "C" fn native_character_sdk_is_digit(code_point:i32)->bool{is_digit(code_point)}
/// Stateless Android API projection into this same CoreOj/ICU owner.
// API: M:java.lang.Character#isLetter(int)
#[no_mangle]
pub extern "C" fn native_character_sdk_is_letter(code_point:i32)->bool{is_letter(code_point)}
/// Stateless Android API projection into this same CoreOj/ICU owner.
// API: M:java.lang.Character#isLetterOrDigit(int)
#[no_mangle]
pub extern "C" fn native_character_sdk_is_letter_or_digit(code_point:i32)->bool{is_letter_or_digit(code_point)}
/// Original Character.getDirectionality: unassigned first, then the Java/ICU
/// directionality mapping. The shared ICU4C remains the character-data owner.
pub fn directionality(code_point: i32) -> i8 {
    const DIRECTIONS: [i8; 19] = [0, 1, 3, 4, 5, 6, 7, 10, 11, 12, 13, 14, 15, 2, 16, 17, 18, 8, 9];
    if unsafe { native_character_type(code_point) } == 0 { return -1; }
    let direction = unsafe { native_character_directionality(code_point) };
    if (0..DIRECTIONS.len() as i32).contains(&direction) { DIRECTIONS[direction as usize] }
    else { -1 }
}
/// Original Character.digit(char, radix): UTF-16 units are not combined into code points.
pub fn digit_char(ch: u16, radix: i32) -> i32 { digit(i32::from(ch), radix) }
/// Original Character.isDigit(char): one UTF-16 unit and the shared ICU Nd property,
/// not Rust's wider Unicode numeric predicate or a surrogate-pair interpretation.
pub fn is_digit_char(ch: u16) -> bool {
    if (48..=57).contains(&ch) { true }
    else if ch < 128 { false }
    else { unsafe { native_character_type(i32::from(ch)) == 9 } }
}
/// Original Character.isLetterOrDigit(int), using the same shared ICU general
/// categories as isLetterOrDigitImpl. The char caller passes one UTF-16 unit;
/// surrogate units are not combined or interpreted as replacement characters.
pub fn is_letter_or_digit(code_point: i32) -> bool {
    matches!(unsafe { native_character_type(code_point) }, 1..=5 | 9)
}
/// Android's radix/ASCII gates, followed by its existing ICU4C digitImpl owner.
pub fn digit(code_point: i32, radix: i32) -> i32 {
    if !(2..=36).contains(&radix) { return -1; }
    if code_point < 128 {
        let value = match code_point {
            48..=57 => code_point - 48,
            97..=122 => code_point - 97 + 10,
            65..=90 => code_point - 65 + 10,
            _ => -1,
        };
        if value < radix { value } else { -1 }
    } else { unsafe { native_character_digit(code_point, radix) } }
}
/// Original char overload truncates the result of the code-point overload back to char.
pub fn upper_char(ch: u16) -> u16 {
    upper(i32::from(ch)) as u16
}
/// Character.java preserves all other ASCII values (including negative int inputs).
pub fn upper(code_point: i32) -> i32 {
    if (97..=122).contains(&code_point) {
        code_point - 32
    } else if code_point < 128 {
        code_point
    } else {
        unsafe { native_character_upper(code_point) }
    }
}
