/* SPDX-License-Identifier: Apache-2.0 */
// Original ShaderJNI language wrappers. Same shared Skia/gainmap owner, no engine copy.
#include "include/native_hwui_shader.h"
#include "../jni/NativeBitmap.h"
#include "Gainmap.h"
#include "SkBitmap.h"
#include "SkImage.h"
#include "SkImagePriv.h"
#include "SkMatrix.h"
#include "SkShader.h"
#include "SkSamplingOptions.h"
#include "SkTileMode.h"
#include "SkBlendMode.h"
#include "SkGradientShader.h"
#include "SkColorSpace.h"
#include "SkRuntimeEffect.h"
#include "SkString.h"
#include <string>
#include "effects/GainmapRenderer.h"

// ABI-INTEROP: Shader_safeUnref
void native_hwui_shader_release(void* shader) { SkSafeUnref(static_cast<SkShader*>(shader)); }

bool android::uirenderer::createBitmapShader(uintptr_t matrixValue, Bitmap* bitmap, int32_t x,
        int32_t y, bool filter, bool direct, int32_t aniso, void** output) {
    const auto* matrix = reinterpret_cast<const SkMatrix*>(matrixValue);
    const SkSamplingOptions sampling = aniso > 0 ? SkSamplingOptions::Aniso(aniso)
        : SkSamplingOptions(filter ? SkFilterMode::kLinear : SkFilterMode::kNearest, SkMipmapMode::kNone);
    sk_sp<SkImage> image;
    if (bitmap) {
        image = bitmap->makeImage();
        if (!direct && bitmap->hasGainmap()) {
            sk_sp<SkShader> gainmap = android::uirenderer::MakeGainmapShader(image,
                bitmap->gainmap()->bitmap->makeImage(), bitmap->gainmap()->info,
                static_cast<SkTileMode>(x), static_cast<SkTileMode>(y), sampling);
            if (gainmap) {
                if (matrix) gainmap = gainmap->makeWithLocalMatrix(*matrix);
                *output = gainmap.release();
                return true;
            }
        }
    }
    if (!image) {
        SkBitmap bitmap;
        image = SkMakeImageFromRasterBitmap(bitmap, kNever_SkCopyPixelsMode);
    }
    auto shader = direct ? image->makeRawShader(static_cast<SkTileMode>(x), static_cast<SkTileMode>(y), sampling)
        : image->makeShader(static_cast<SkTileMode>(x), static_cast<SkTileMode>(y), sampling);
    if (!shader) return false; // original ThrowIAE_IfNull BEFORE local Matrix
    if (matrix) shader = shader->makeWithLocalMatrix(*matrix);
    *output = shader.release();
    return true;
}

// ABI-INTEROP: createBitmapShaderHelper
bool native_hwui_shader_bitmap(uintptr_t matrixValue, void* peer, int32_t x, int32_t y,
        bool filter, bool direct, int32_t aniso, void** output) {
    return android::uirenderer::createBitmapShader(matrixValue,
            peer ? native_bitmap_peer_bitmap(peer) : nullptr, x, y, filter, direct, aniso, output);
}

// ABI-INTEROP: ComposeShader_create
void* native_hwui_shader_compose(uintptr_t matrixValue, void* a, void* b, int32_t mode) {
    auto shader = SkShaders::Blend(static_cast<SkBlendMode>(mode),
        sk_ref_sp(static_cast<SkShader*>(a)), sk_ref_sp(static_cast<SkShader*>(b)));
    const auto* matrix = reinterpret_cast<const SkMatrix*>(matrixValue);
    return matrix ? shader->makeWithLocalMatrix(*matrix).release() : shader.release();
}

// ABI-INTEROP: LinearGradient_create
bool native_hwui_shader_linear(uintptr_t matrixValue, const float* bounds, const float* colors,
        size_t count, const float* positions, int32_t tile, void* space, void** output) {
    const SkPoint points[] {{bounds[0],bounds[1]},{bounds[2],bounds[3]}};
    auto shader=SkGradientShader::MakeLinear(points,reinterpret_cast<const SkColor4f*>(colors),
        sk_ref_sp(static_cast<SkColorSpace*>(space)),positions,count,static_cast<SkTileMode>(tile),
        SkGradientShader::kInterpolateColorsInPremul_Flag,nullptr);
    if (!shader) return false;
    if (matrixValue) shader=shader->makeWithLocalMatrix(*reinterpret_cast<const SkMatrix*>(matrixValue));
    *output=shader.release();
    return true;
}
// ABI-INTEROP: RadialGradient_create
bool native_hwui_shader_radial(uintptr_t matrixValue, const float* bounds, const float* colors,
        size_t count, const float* positions, int32_t tile, void* space, void** output) {
    auto shader=SkGradientShader::MakeTwoPointConical({bounds[0],bounds[1]},bounds[2],
        {bounds[3],bounds[4]},bounds[5],reinterpret_cast<const SkColor4f*>(colors),
        sk_ref_sp(static_cast<SkColorSpace*>(space)),positions,count,static_cast<SkTileMode>(tile),
        SkGradientShader::kInterpolateColorsInPremul_Flag,nullptr);
    if (!shader) return false;
    if (matrixValue) shader=shader->makeWithLocalMatrix(*reinterpret_cast<const SkMatrix*>(matrixValue));
    *output=shader.release();
    return true;
}
// ABI-INTEROP: SweepGradient_create
bool native_hwui_shader_sweep(uintptr_t matrixValue, const float* center, const float* colors,
        size_t count, const float* positions, void* space, void** output) {
    auto shader=SkGradientShader::MakeSweep(center[0],center[1],reinterpret_cast<const SkColor4f*>(colors),
        sk_ref_sp(static_cast<SkColorSpace*>(space)),positions,count,SkGradientShader::kInterpolateColorsInPremul_Flag,nullptr);
    if (!shader) return false;
    if (matrixValue) shader=shader->makeWithLocalMatrix(*reinterpret_cast<const SkMatrix*>(matrixValue));
    *output=shader.release();
    return true;
}

// ABI-INTEROP: RuntimeShader_createShaderBuilder
void* native_hwui_runtime_shader_create(const char* program, void* context, NativeShaderError receive) {
    auto result=SkRuntimeEffect::MakeForShader(SkString(program),SkRuntimeEffect::Options{});
    if (!result.effect) {
        receive(context,reinterpret_cast<const uint8_t*>(result.errorText.c_str()),result.errorText.size());
        return nullptr;
    }
    return new SkRuntimeShaderBuilder(std::move(result.effect));
}
// ABI-INTEROP: SkRuntimeShaderBuilder_delete
void native_hwui_runtime_shader_release(void* builder) { delete static_cast<SkRuntimeShaderBuilder*>(builder); }
// ABI-INTEROP: RuntimeShader_create
void* native_hwui_runtime_shader_make(void* builder, uintptr_t matrix) {
    return static_cast<SkRuntimeShaderBuilder*>(builder)->makeShader(reinterpret_cast<const SkMatrix*>(matrix)).release();
}
// ABI-INTEROP: isIntUniformType
static bool integerUniform(SkRuntimeEffect::Uniform::Type type) {
    using Type=SkRuntimeEffect::Uniform::Type;
    switch (type) {
        case Type::kInt: case Type::kInt2: case Type::kInt3: case Type::kInt4: return true;
        default: return false;
    }
}
// ABI-INTEROP: ThrowIAEFmt
static void shaderError(void* context, NativeShaderError receive, const std::string& text) {
    receive(context,reinterpret_cast<const uint8_t*>(text.data()),text.size());
}
// ABI-INTEROP: UpdateFloatUniforms
void native_hwui_runtime_shader_float(void* value, const char* name, const float* values,
        size_t count, bool color, void* context, NativeShaderError receive) {
    auto uniform=static_cast<SkRuntimeShaderBuilder*>(value)->uniform(name);
    if (!uniform.fVar) {
        shaderError(context,receive,std::string("unable to find uniform named ")+name);
    } else if (color!=((uniform.fVar->flags&SkRuntimeEffect::Uniform::kColor_Flag)!=0)) {
        if (color) {
            SkString message;
            message.printf("attempting to set a color uniform using the non-color specific APIs: %s %x",name,uniform.fVar->flags);
            shaderError(context,receive,message.c_str());
        } else {
            shaderError(context,receive,std::string("attempting to set a non-color uniform using the setColorUniform APIs: ")+name);
        }
    } else if (integerUniform(uniform.fVar->type)) {
        shaderError(context,receive,std::string("attempting to set a int uniform using the setUniform APIs: ")+name);
    } else if (!uniform.set<float>(values,count)) {
        SkString message;
        message.printf("mismatch in byte size for uniform [expected: %zu actual: %zu]",uniform.fVar->sizeInBytes(),sizeof(float)*count);
        shaderError(context,receive,message.c_str());
    }
}
// ABI-INTEROP: UpdateIntUniforms
void native_hwui_runtime_shader_int(void* value, const char* name, const int32_t* values,
        size_t count, void* context, NativeShaderError receive) {
    auto uniform=static_cast<SkRuntimeShaderBuilder*>(value)->uniform(name);
    if (!uniform.fVar) {
        shaderError(context,receive,std::string("unable to find uniform named ")+name);
    } else if (!integerUniform(uniform.fVar->type)) {
        shaderError(context,receive,std::string("attempting to set a non-int uniform using the setIntUniform APIs: ")+name);
    } else if (!uniform.set<int>(values,count)) {
        SkString message;
        message.printf("mismatch in byte size for uniform [expected: %zu actual: %zu]",uniform.fVar->sizeInBytes(),sizeof(int)*count);
        shaderError(context,receive,message.c_str());
    }
}
// ABI-INTEROP: RuntimeShader_updateShader
void native_hwui_runtime_shader_input(void* value, const char* name, void* shader,
        void* context, NativeShaderError receive) {
    auto* builder=static_cast<SkRuntimeShaderBuilder*>(value);
    if (!builder->child(name).fChild) {
        shaderError(context,receive,std::string("unable to find shader named ")+name);
        return;
    }
    builder->child(name)=sk_ref_sp(static_cast<SkShader*>(shader));
}
