/* SPDX-License-Identifier: Apache-2.0 */
#pragma once
#include <cstdint>
#include <cstddef>
using NativeShaderError=void (*)(void*,const uint8_t*,size_t);

namespace android {
class Bitmap;
namespace uirenderer {
bool createBitmapShader(uintptr_t matrix, Bitmap* bitmap, int32_t x, int32_t y,
                        bool filter, bool direct, int32_t aniso, void** output);
}
}

extern "C" {
// ABI-INTEROP: LinearGradient_create
__attribute__((visibility("default"))) bool native_hwui_shader_linear(uintptr_t matrixValue, const float* bounds, const float* colors, size_t count, const float* positions, int32_t tile, void* space, void** output);
// ABI-INTEROP: RadialGradient_create
__attribute__((visibility("default"))) bool native_hwui_shader_radial(uintptr_t matrixValue, const float* bounds, const float* colors, size_t count, const float* positions, int32_t tile, void* space, void** output);
// ABI-INTEROP: SweepGradient_create
__attribute__((visibility("default"))) bool native_hwui_shader_sweep(uintptr_t matrixValue, const float* center, const float* colors, size_t count, const float* positions, void* space, void** output);
// ABI-INTEROP: RuntimeShader_createShaderBuilder
__attribute__((visibility("default"))) void* native_hwui_runtime_shader_create(const char* program, void* context, NativeShaderError receive);
// ABI-INTEROP: SkRuntimeShaderBuilder_delete
__attribute__((visibility("default"))) void native_hwui_runtime_shader_release(void* builder);
// ABI-INTEROP: RuntimeShader_create
__attribute__((visibility("default"))) void* native_hwui_runtime_shader_make(void* builder, uintptr_t matrix);
// ABI-INTEROP: UpdateFloatUniforms
__attribute__((visibility("default"))) void native_hwui_runtime_shader_float(void* value, const char* name, const float* values, size_t count, bool color, void* context, NativeShaderError receive);
// ABI-INTEROP: UpdateIntUniforms
__attribute__((visibility("default"))) void native_hwui_runtime_shader_int(void* value, const char* name, const int32_t* values, size_t count, void* context, NativeShaderError receive);
// ABI-INTEROP: RuntimeShader_updateShader
__attribute__((visibility("default"))) void native_hwui_runtime_shader_input(void* value, const char* name, void* shader, void* context, NativeShaderError receive);
// ABI-INTEROP: Shader_safeUnref
__attribute__((visibility("default"))) void native_hwui_shader_release(void* shader);
// ABI-INTEROP: createBitmapShaderHelper
__attribute__((visibility("default"))) bool native_hwui_shader_bitmap(uintptr_t matrix, void* bitmap,
    int32_t x, int32_t y, bool filter, bool direct, int32_t aniso, void** output);
// ABI-INTEROP: ComposeShader_create
__attribute__((visibility("default"))) void* native_hwui_shader_compose(uintptr_t matrix, void* a, void* b, int32_t mode);
}
