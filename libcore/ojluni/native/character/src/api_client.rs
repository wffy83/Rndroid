// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

//! Stateless Character API. The original CoreOj/ICU4C owns categorization.
/// Original code-point digit classification in the shared CoreOj owner.
pub fn is_digit(code_point:i32)->bool{
    extern "C"{fn native_character_sdk_is_digit(value:i32)->bool;}
    unsafe{native_character_sdk_is_digit(code_point)}
}
/// Original code-point letter classification in the shared CoreOj owner.
pub fn is_letter(code_point:i32)->bool{
    extern "C"{fn native_character_sdk_is_letter(value:i32)->bool;}
    unsafe{native_character_sdk_is_letter(code_point)}
}
/// Original letter-or-digit classification, not a copied ICU implementation.
pub fn is_letter_or_digit(code_point:i32)->bool{
    extern "C"{fn native_character_sdk_is_letter_or_digit(value:i32)->bool;}
    unsafe{native_character_sdk_is_letter_or_digit(code_point)}
}
/// Original Character.getType(int), including the Java category-number mapping.
pub fn get_type(code_point:i32)->i32{
    extern "C"{fn native_character_sdk_get_type(code_point:i32)->i32;}
    unsafe{native_character_sdk_get_type(code_point)}
}
