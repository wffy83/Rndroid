// Copyright (C) 2014 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0
// Thin Rust/C++ replacements for the original graphics JNI argument edges.
#include "include/native_hwui_canvas_parameters.h"
#include <CanvasProperty.h>
#include <hwui/Paint.h>
#include <utils/RefBase.h>
#include "../jni/Picture.h"
#include <hwui/Canvas.h>
#include <DeferredLayerUpdater.h>
#include <android/surface_texture.h>
#include <SkMatrix.h>
#include <androidfw/ResourceTypes.h>
#include <SkBitmap.h>
#include <SkCanvas.h>
#include <SkLatticeIter.h>
#include <SkRect.h>
#include <SkRegion.h>
#include <NinePatchUtils.h>
#include "../jni/NativeBitmap.h"
#include <cstring>
#include <SkStream.h>
#include <Mesh.h>
#include <SkMesh.h>
#include <SkString.h>
#include <utility>
#include <string>
#include <vector>
#include <memory>
#include <algorithm>
#include <SkColorSpace.h>

// ABI-INTEROP: CanvasPropertyPrimitive
extern "C" void* native_hwui_canvas_property_create_float(float value) {
    auto* property = new android::uirenderer::CanvasPropertyPrimitive(value);
    property->incStrong(nullptr);
    return property;
}
// ABI-INTEROP: CanvasPropertyPaint
extern "C" void* native_hwui_canvas_property_create_paint(const void* nativePaint) {
    const auto* paint = static_cast<const android::Paint*>(nativePaint);
    auto* property = new android::uirenderer::CanvasPropertyPaint(*paint);
    property->incStrong(nullptr);
    return property;
}
// ABI-INTEROP: VirtualLightRefBase
extern "C" void native_hwui_canvas_property_release(void* property) {
    static_cast<android::VirtualLightRefBase*>(property)->decStrong(nullptr);
}

// ABI-INTEROP: android_graphics_Picture_newPicture
extern "C" void* native_hwui_picture_create(const void* source) {
    return new android::Picture(static_cast<const android::Picture*>(source));
}
// ABI-INTEROP: android_graphics_Picture_killPicture
extern "C" void native_hwui_picture_release(void* picture) { delete static_cast<android::Picture*>(picture); }
// ABI-INTEROP: android_graphics_Picture_beginRecording
extern "C" void* native_hwui_picture_begin_recording(void* picture, int32_t width, int32_t height) {
    return static_cast<android::Picture*>(picture)->beginRecording(width, height);
}
// ABI-INTEROP: android_graphics_Picture_endRecording
extern "C" void native_hwui_picture_end_recording(void* picture) { static_cast<android::Picture*>(picture)->endRecording(); }
// ABI-INTEROP: android_graphics_Picture_getWidth
extern "C" int32_t native_hwui_picture_width(const void* picture) { return static_cast<const android::Picture*>(picture)->width(); }
// ABI-INTEROP: android_graphics_Picture_getHeight
extern "C" int32_t native_hwui_picture_height(const void* picture) { return static_cast<const android::Picture*>(picture)->height(); }
// ABI-INTEROP: android_graphics_Picture_draw
extern "C" void native_hwui_picture_draw(void* picture, void* canvas) {
    static_cast<android::Picture*>(picture)->draw(static_cast<android::Canvas*>(canvas));
}

namespace {
class NativePictureInput final : public SkStream {
public:
    NativePictureInput(void* data, int32_t (*read)(void*, uint8_t*, size_t), int64_t (*skip)(void*, int64_t))
            : data(data), reader(read), skipper(skip) {}
    size_t read(void* buffer, size_t size) override {
        if (!buffer) {
            if (!size) return 0;
            size_t skipped = 0;
            do {
                int64_t actual = skipper(data, size - skipped);
                if (actual < 0) end = true;
                size_t count = actual < 0 ? 0 : static_cast<size_t>(actual);
                if (!count) {uint8_t byte; count = doRead(&byte, 1); if (!count) {end = true; break;}}
                skipped += count;
            } while (skipped < size);
            return skipped;
        }
        return doRead(buffer, size);
    }
    bool isAtEnd() const override {return end;}
private:
    size_t doRead(void* buffer, size_t size) {
        size_t bytes = 0;
        do {
            size_t requested = std::min(size, size_t(16 * 1024));
            int32_t count = reader(data, static_cast<uint8_t*>(buffer), requested);
            if (count < 0) {end = true; break;}
            buffer = static_cast<uint8_t*>(buffer) + count; bytes += count; size -= count;
        } while (size != 0);
        return bytes;
    }
    void* data;
    int32_t (*reader)(void*, uint8_t*, size_t);
    int64_t (*skipper)(void*, int64_t);
    bool end = false;
};
class NativePictureOutput final : public SkWStream {
public:
    NativePictureOutput(void* data, bool (*write)(void*, const uint8_t*, size_t), void (*flush)(void*))
            : data(data), writer(write), flusher(flush) {}
    size_t bytesWritten() const override {return written;}
    bool write(const void* buffer, size_t size) override {
        while (size) {
            size_t requested = std::min(size, size_t(16 * 1024));
            if (!writer(data, static_cast<const uint8_t*>(buffer), requested)) return false;
            buffer = static_cast<const uint8_t*>(buffer) + requested;size -= requested;written += requested;
        }
        return true;
    }
    void flush() override {flusher(data);}
private:
    void* data;
    bool (*writer)(void*, const uint8_t*, size_t);
    void (*flusher)(void*);
    size_t written = 0;
};
}
// ABI-INTEROP: android_graphics_Picture_deserialize
extern "C" void* native_hwui_picture_read_stream(void* data,
        int32_t (*read)(void*, uint8_t*, size_t), int64_t (*skip)(void*, int64_t)) {
    NativePictureInput stream(data, read, skip);
    return android::Picture::CreateFromStream(&stream);
}
// ABI-INTEROP: android_graphics_Picture_serialize
extern "C" bool native_hwui_picture_write_stream(void* picture, void* data,
        bool (*write)(void*, const uint8_t*, size_t), void (*flush)(void*)) {
    NativePictureOutput stream(data, write, flush);
    static_cast<android::Picture*>(picture)->serialize(&stream);
    return true;
}

// ABI-INTEROP: VirtualLightRefBase
extern "C" void native_hwui_texture_layer_acquire(void* layer) {
    static_cast<android::uirenderer::DeferredLayerUpdater*>(layer)->incStrong(nullptr);
}
// ABI-INTEROP: VirtualLightRefBase
extern "C" void native_hwui_texture_layer_release(void* layer) {
    static_cast<android::uirenderer::DeferredLayerUpdater*>(layer)->decStrong(nullptr);
}
// ABI-INTEROP: TextureLayer_prepare
extern "C" bool native_hwui_texture_layer_prepare(void* raw, int32_t width, int32_t height, bool opaque) {
    auto* layer = static_cast<android::uirenderer::DeferredLayerUpdater*>(raw);
    bool changed = false;
    changed |= layer->setSize(width, height);
    changed |= layer->setBlend(!opaque);
    return changed;
}
// ABI-INTEROP: TextureLayer_setLayerPaint
extern "C" void native_hwui_texture_layer_set_paint(void* raw, const void* paint) {
    auto* layer = static_cast<android::uirenderer::DeferredLayerUpdater*>(raw);
    if (layer) layer->setPaint(static_cast<const android::Paint*>(paint));
}
// ABI-INTEROP: TextureLayer_setTransform
extern "C" void native_hwui_texture_layer_set_transform(void* layer, const void* matrix) {
    static_cast<android::uirenderer::DeferredLayerUpdater*>(layer)->setTransform(static_cast<const SkMatrix*>(matrix));
}
// ABI-INTEROP: TextureLayer_setSurfaceTexture
extern "C" void native_hwui_texture_layer_set_surface_texture(void* layer, void* surface) {
    // surface is an OWNED genuine ASurfaceTexture from its original factory.
    static_cast<android::uirenderer::DeferredLayerUpdater*>(layer)->setSurfaceTexture(
            android::uirenderer::AutoTextureRelease(static_cast<ASurfaceTexture*>(surface), &ASurfaceTexture_release));
}
// ABI-INTEROP: TextureLayer_updateSurfaceTexture
extern "C" void native_hwui_texture_layer_update_surface_texture(void* layer) {
    static_cast<android::uirenderer::DeferredLayerUpdater*>(layer)->updateTexImage();
}

// ABI-INTEROP: SkNinePatchGlue::isNinePatchChunk
extern "C" bool native_hwui_nine_patch_is_chunk(const uint8_t* bytes, size_t size) {
    if (!bytes || size < sizeof(android::Res_png_9patch)) return false;
    return reinterpret_cast<const android::Res_png_9patch*>(bytes)->wasDeserialized != -1;
}
// ABI-INTEROP: SkNinePatchGlue::validateNinePatchChunk
extern "C" void* native_hwui_nine_patch_create(const uint8_t* bytes, size_t size) {
    if (!bytes || size < sizeof(android::Res_png_9patch)) return nullptr;
    // Native byte borrow must also contain the actual declared arrays before
    // mature lattice code can dereference them. No offsets/data are fabricated.
    if (size < reinterpret_cast<const android::Res_png_9patch*>(bytes)->serializedSize()) return nullptr;
    auto* storage = new int8_t[size];
    memcpy(storage, bytes, size);
    return android::Res_png_9patch::deserialize(storage);
}
// ABI-INTEROP: SkNinePatchGlue::finalize
extern "C" void native_hwui_nine_patch_release(void* chunk) { delete[] static_cast<int8_t*>(chunk); }
// ABI-INTEROP: SkNinePatchGlue::getTransparentRegion
extern "C" void* native_hwui_nine_patch_transparent_region(void* peer, void* raw, const int32_t* bounds) {
    auto* chunk = static_cast<android::Res_png_9patch*>(raw);
    SkBitmap bitmap; native_bitmap_peer_bitmap(peer)->getSkBitmap(&bitmap);
    // Original bitmap native dereference precedes nullable dstRect fields. Rust
    // propagates the original dst NPE after this native call, not a null Region success.
    if (!bounds) return nullptr;
    SkRect dst = SkRect::MakeLTRB(bounds[0], bounds[1], bounds[2], bounds[3]);
    SkCanvas::Lattice lattice;
    SkIRect src = SkIRect::MakeWH(bitmap.width(), bitmap.height());
    lattice.fBounds = &src;
    android::NinePatchUtils::SetLatticeDivs(&lattice, *chunk, bitmap.width(), bitmap.height());
    lattice.fRectTypes = nullptr; lattice.fColors = nullptr;
    SkRegion* region = nullptr;
    if (SkLatticeIter::Valid(bitmap.width(), bitmap.height(), lattice)) {
        SkLatticeIter iter(lattice, dst);
        if (iter.numRectsToDraw() == chunk->numColors) {
            SkRect dummy, iterDst; int index = 0;
            while (iter.next(&dummy, &iterDst)) {
                if (0 == chunk->getColors()[index++] && !iterDst.isEmpty()) {
                    if (!region) region = new SkRegion();
                    region->op(iterDst.round(), SkRegion::kUnion_Op);
                }
            }
        }
    }
    return region;
}

// ABI-INTEROP: SkMeshSpecification::Make
extern "C" void* native_hwui_mesh_spec_create(const NativeMeshAttribute* attrs, size_t attrCount,
        int32_t stride, const NativeMeshVarying* vars, size_t varCount,
        const uint8_t* vert, size_t vertLength, const uint8_t* frag, size_t fragLength,
        void* colorSpace, bool colorPresent, int32_t alpha, bool alphaPresent,
        void* error, NativeMeshError receive) {
    std::vector<SkMeshSpecification::Attribute> attributes;
    attributes.reserve(attrCount);
    for (size_t i = 0; i < attrCount; ++i) attributes.push_back({
            SkMeshSpecification::Attribute::Type(attrs[i].kind),
            static_cast<size_t>(attrs[i].offset), SkString(reinterpret_cast<const char*>(attrs[i].name), attrs[i].length)});
    std::vector<SkMeshSpecification::Varying> varyings;
    varyings.reserve(varCount);
    for (size_t i = 0; i < varCount; ++i) varyings.push_back({
            SkMeshSpecification::Varying::Type(vars[i].kind), SkString(reinterpret_cast<const char*>(vars[i].name), vars[i].length)});
    SkString vertex(reinterpret_cast<const char*>(vert), vertLength);
    SkString fragment(reinterpret_cast<const char*>(frag), fragLength);
    // Original getNativeColorSpace takes sk_ref_sp of the same actual RGB peer.
    auto make = [&]() {
        if (alphaPresent) return SkMeshSpecification::Make(attributes, stride, varyings,
                vertex, fragment, sk_ref_sp(static_cast<SkColorSpace*>(colorSpace)), SkAlphaType(alpha));
        if (colorPresent) return SkMeshSpecification::Make(attributes, stride, varyings,
                vertex, fragment, sk_ref_sp(static_cast<SkColorSpace*>(colorSpace)));
        return SkMeshSpecification::Make(attributes, stride, varyings, vertex, fragment);
    };
    auto result = make();
    if (!result.specification) receive(error, reinterpret_cast<const uint8_t*>(result.error.c_str()), result.error.size());
    return result.specification.release();
}
// ABI-INTEROP: MeshSpecification_safeUnref
extern "C" void native_hwui_mesh_spec_release(void* specification) {SkSafeUnref(static_cast<SkMeshSpecification*>(specification));}
// ABI-INTEROP: SkMeshSpecification
extern "C" size_t native_hwui_mesh_spec_stride(const void* specification) {return static_cast<const SkMeshSpecification*>(specification)->stride();}
// ABI-INTEROP: make, makeIndexed
extern "C" void* native_hwui_mesh_create(const NativeMeshInput* input, void* error, NativeMeshError receive) {
    auto specification = sk_ref_sp(static_cast<SkMeshSpecification*>(input->specification));
    std::vector<uint8_t> vertices(input->vertices, input->vertices + input->vertices_length);
    auto builder = std::make_unique<MeshUniformBuilder>(specification);
    SkRect bounds = SkRect::MakeLTRB(input->bounds[0],input->bounds[1],input->bounds[2],input->bounds[3]);
    std::unique_ptr<Mesh> mesh;
    if (input->indexed) {
        std::vector<uint8_t> indices(input->indices, input->indices + input->indices_length);
        mesh = std::make_unique<Mesh>(specification, input->mode, std::move(vertices), input->vertex_count,
                input->vertex_offset, std::move(indices), input->index_count, input->index_offset,
                std::move(builder), bounds);
    } else mesh = std::make_unique<Mesh>(specification, input->mode, std::move(vertices), input->vertex_count,
                input->vertex_offset, std::move(builder), bounds);
    auto [valid, message] = mesh->validate();
    if (!valid) {receive(error, reinterpret_cast<const uint8_t*>(message.c_str()), message.size()); return nullptr;}
    // Unpublished failed constructor frees its same original allocation and copied
    // storage; a successful construction transfers the original finalizer once.
    return mesh.release();
}
// ABI-INTEROP: MeshWrapper_destroy
extern "C" void native_hwui_mesh_release(void* mesh) {delete static_cast<Mesh*>(mesh);}
namespace {
bool isIntUniformType(SkRuntimeEffect::Uniform::Type type) {
    switch (type) {
        case SkRuntimeEffect::Uniform::Type::kFloat:
        case SkRuntimeEffect::Uniform::Type::kFloat2:
        case SkRuntimeEffect::Uniform::Type::kFloat3:
        case SkRuntimeEffect::Uniform::Type::kFloat4:
        case SkRuntimeEffect::Uniform::Type::kFloat2x2:
        case SkRuntimeEffect::Uniform::Type::kFloat3x3:
        case SkRuntimeEffect::Uniform::Type::kFloat4x4: return false;
        case SkRuntimeEffect::Uniform::Type::kInt:
        case SkRuntimeEffect::Uniform::Type::kInt2:
        case SkRuntimeEffect::Uniform::Type::kInt3:
        case SkRuntimeEffect::Uniform::Type::kInt4: return true;
    }
    LOG_ALWAYS_FATAL("Unknown mature mesh uniform type");
}
}
// ABI-INTEROP: nativeUpdateFloatUniforms
extern "C" void native_hwui_mesh_float_uniform(void* raw, const uint8_t* nameBytes, const float* values,
        size_t count, bool color, void* error, NativeMeshError receive) {
    auto* mesh = static_cast<Mesh*>(raw);
    const char* name = reinterpret_cast<const char*>(nameBytes);
    auto uniform = mesh->uniformBuilder()->uniform(name);
    SkString message;
    if (!uniform.fVar) message = SkStringPrintf("unable to find uniform named %s", name);
    else if (color != ((uniform.fVar->flags & SkRuntimeEffect::Uniform::kColor_Flag) != 0)) {
        if (color) message = SkStringPrintf("attempting to set a color uniform using the non-color specific APIs: %s %x", name, uniform.fVar->flags);
        else message = SkStringPrintf("attempting to set a non-color uniform using the setColorUniform APIs: %s", name);
    } else if (isIntUniformType(uniform.fVar->type)) message = SkStringPrintf("attempting to set a int uniform using the setUniform APIs: %s", name);
    else if (!uniform.set<float>(values, count)) message = SkStringPrintf("mismatch in byte size for uniform [expected: %zu actual: %zu]", uniform.fVar->sizeInBytes(), sizeof(float) * count);
    if (!message.isEmpty()) receive(error, reinterpret_cast<const uint8_t*>(message.c_str()), message.size());
    mesh->markDirty();
}
// ABI-INTEROP: nativeUpdateIntUniforms
extern "C" void native_hwui_mesh_int_uniform(void* raw, const uint8_t* nameBytes, const int32_t* values,
        size_t count, void* error, NativeMeshError receive) {
    auto* mesh = static_cast<Mesh*>(raw);
    const char* name = reinterpret_cast<const char*>(nameBytes);
    auto uniform = mesh->uniformBuilder()->uniform(name);
    SkString message;
    if (!uniform.fVar) message = SkStringPrintf("unable to find uniform named %s", name);
    else if (!isIntUniformType(uniform.fVar->type)) message = SkStringPrintf("attempting to set a non-int uniform using the setIntUniform APIs: %s", name);
    else if (!uniform.set<int32_t>(values, count)) message = SkStringPrintf("mismatch in byte size for uniform [expected: %zu actual: %zu]", uniform.fVar->sizeInBytes(), sizeof(float) * count);
    if (!message.isEmpty()) receive(error, reinterpret_cast<const uint8_t*>(message.c_str()), message.size());
    mesh->markDirty();
}
