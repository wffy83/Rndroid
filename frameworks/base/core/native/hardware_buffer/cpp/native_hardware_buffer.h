// SPDX-License-Identifier: Apache-2.0
#pragma once
#include <cstdint>
#include <android/binder_parcel.h>
// Native language edges at the original GraphicBufferWrapper owner, not an APP ABI.
extern "C" void* native_hardware_buffer_create(int32_t,int32_t,int32_t,int32_t,uint64_t);
extern "C" bool native_hardware_buffer_is_supported(int32_t,int32_t,int32_t,int32_t,uint64_t);
extern "C" void* native_hardware_buffer_from_graphic_buffer(void*);
extern "C" void* native_hardware_buffer_from_ahardware_buffer(void*);
extern "C" void native_hardware_buffer_release(void*);
extern "C" int32_t native_hardware_buffer_width(const void*);
extern "C" int32_t native_hardware_buffer_height(const void*);
extern "C" int32_t native_hardware_buffer_layers(const void*);
extern "C" int32_t native_hardware_buffer_format(const void*);
extern "C" uint64_t native_hardware_buffer_usage(const void*);
extern "C" uint64_t native_hardware_buffer_id(const void*);
extern "C" void* native_hardware_buffer_borrow_ahardware_buffer(const void*);
extern "C" void native_hardware_buffer_write(const void*,AParcel*);
extern "C" void* native_hardware_buffer_read(const AParcel*);
