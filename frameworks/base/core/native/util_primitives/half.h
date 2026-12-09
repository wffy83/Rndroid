// SPDX-License-Identifier: Apache-2.0
#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
// Binary16 is carried by its raw bits; constructors/valueOf/halfValue fold into this value.
typedef uint16_t NativeHalf;
uint16_t native_half_sdk_from_bits(uint16_t value);
uint16_t native_half_sdk_from_float(float value);
uint16_t native_half_sdk_from_double(double value);
int8_t native_half_sdk_byte_value(uint16_t value);
int16_t native_half_sdk_short_value(uint16_t value);
int32_t native_half_sdk_int_value(uint16_t value);
int64_t native_half_sdk_long_value(uint16_t value);
double native_half_sdk_double_value(uint16_t value);
float native_half_sdk_to_float(uint16_t value);
uint16_t native_half_sdk_half_to_short_bits(uint16_t value);
int32_t native_half_sdk_half_to_int_bits(uint16_t value);
int32_t native_half_sdk_half_to_raw_int_bits(uint16_t value);
uint16_t native_half_sdk_int_bits_to_half(int32_t value);
uint16_t native_half_sdk_abs(uint16_t value);
uint16_t native_half_sdk_round(uint16_t value);
uint16_t native_half_sdk_ceil(uint16_t value);
uint16_t native_half_sdk_floor(uint16_t value);
uint16_t native_half_sdk_trunc(uint16_t value);
int32_t native_half_sdk_get_sign(uint16_t value);
int32_t native_half_sdk_get_exponent(uint16_t value);
int32_t native_half_sdk_get_significand(uint16_t value);
bool native_half_sdk_is_nan(uint16_t value);
bool native_half_sdk_is_infinite(uint16_t value);
bool native_half_sdk_is_normalized(uint16_t value);
uint16_t native_half_sdk_copy_sign(NativeHalf x, NativeHalf y);
uint16_t native_half_sdk_min(NativeHalf x, NativeHalf y);
uint16_t native_half_sdk_max(NativeHalf x, NativeHalf y);
bool native_half_sdk_less(NativeHalf x, NativeHalf y);
bool native_half_sdk_less_equals(NativeHalf x, NativeHalf y);
bool native_half_sdk_greater(NativeHalf x, NativeHalf y);
bool native_half_sdk_greater_equals(NativeHalf x, NativeHalf y);
bool native_half_sdk_equals(NativeHalf x, NativeHalf y);
int32_t native_half_sdk_compare(NativeHalf x, NativeHalf y);
bool native_half_sdk_value_equals(NativeHalf x, NativeHalf y, bool is_half);
void *native_half_sdk_compare_to(NativeHalf x, NativeHalf y, bool present, int32_t *output);
void *native_half_sdk_parse(const uint16_t *input, size_t length, bool present, NativeHalf *output);
// Non-null errors use the existing CallbackFailure SDK ownership contract.
// Text APIs report required UTF-16 length; copy occurs only when capacity is sufficient.
void *native_half_sdk_to_string(NativeHalf value, uint16_t *output, size_t capacity, size_t *written);
void native_half_sdk_to_hex_string(NativeHalf value, uint16_t *output, size_t capacity, size_t *written);
#define NATIVE_HALF_SIZE 16
#define NATIVE_HALF_EPSILON 0x1400
#define NATIVE_HALF_MAX_EXPONENT 15
#define NATIVE_HALF_MIN_EXPONENT (-14)
#define NATIVE_HALF_LOWEST_VALUE 0xfbff
#define NATIVE_HALF_MAX_VALUE 0x7bff
#define NATIVE_HALF_MIN_NORMAL 0x0400
#define NATIVE_HALF_MIN_VALUE 0x0001
#define NATIVE_HALF_NAN 0x7e00
#define NATIVE_HALF_NEGATIVE_INFINITY 0xfc00
#define NATIVE_HALF_NEGATIVE_ZERO 0x8000
#define NATIVE_HALF_POSITIVE_INFINITY 0x7c00
#define NATIVE_HALF_POSITIVE_ZERO 0x0000
#ifdef __cplusplus
}
#endif
