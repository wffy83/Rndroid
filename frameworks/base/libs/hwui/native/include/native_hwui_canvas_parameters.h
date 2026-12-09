// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#pragma once
#include <cstdint>
#include <cstddef>

// These already-declared language edges are called from the original Frame
// artifact. Keep only their declarations visible in shared libhwui; the
// original -fvisibility=hidden and version map still govern everything else.
#pragma GCC visibility push(default)

// Original CanvasProperty.cpp and VirtualRefBasePtr native-language edges.
extern "C" void* native_hwui_canvas_property_create_float(float value);
extern "C" void* native_hwui_canvas_property_create_paint(const void* paint);
extern "C" void native_hwui_canvas_property_release(void* property);

// Original parameter class language carriers, never an SDK/Rust owner bridge.
struct NativeMeshAttribute {int32_t kind;int32_t offset;const uint8_t* name;size_t length;};
struct NativeMeshVarying {int32_t kind;const uint8_t* name;size_t length;};
struct NativeMeshInput {
    void* specification;int32_t mode;const uint8_t* vertices;size_t vertices_length;
    int32_t vertex_count;int32_t vertex_offset;const uint8_t* indices;size_t indices_length;
    int32_t index_count;int32_t index_offset;bool indexed;float bounds[4];
};
static_assert(sizeof(NativeMeshAttribute)==(sizeof(void*)==8?24:16));
static_assert(sizeof(NativeMeshVarying)==(sizeof(void*)==8?24:12));
static_assert(sizeof(NativeMeshInput)==(sizeof(void*)==8?88:60));
static_assert(offsetof(NativeMeshInput,indexed)==(sizeof(void*)==8?64:40));
static_assert(offsetof(NativeMeshInput,bounds)==(sizeof(void*)==8?68:44));
using NativeMeshError = void (*)(void*, const uint8_t*, size_t);
extern "C" void* native_hwui_mesh_spec_create(const NativeMeshAttribute*,size_t,int32_t,
        const NativeMeshVarying*,size_t,const uint8_t*,size_t,const uint8_t*,size_t,
        void*,bool,int32_t,bool,void*,NativeMeshError);
extern "C" void native_hwui_mesh_spec_release(void*);
extern "C" size_t native_hwui_mesh_spec_stride(const void*);
extern "C" void* native_hwui_mesh_create(const NativeMeshInput*,void*,NativeMeshError);
extern "C" void native_hwui_mesh_release(void*);
extern "C" void native_hwui_mesh_float_uniform(void*,const uint8_t*,const float*,size_t,bool,void*,NativeMeshError);
extern "C" void native_hwui_mesh_int_uniform(void*,const uint8_t*,const int32_t*,size_t,void*,NativeMeshError);
extern "C" void* native_hwui_picture_create(const void*);
extern "C" void native_hwui_picture_release(void*);
extern "C" void* native_hwui_picture_begin_recording(void*,int32_t,int32_t);
extern "C" void native_hwui_picture_end_recording(void*);
extern "C" int32_t native_hwui_picture_width(const void*);
extern "C" int32_t native_hwui_picture_height(const void*);
extern "C" void native_hwui_picture_draw(void*,void*);
extern "C" void* native_hwui_picture_read_stream(void*,int32_t(*)(void*,uint8_t*,size_t),int64_t(*)(void*,int64_t));
extern "C" bool native_hwui_picture_write_stream(void*,void*,bool(*)(void*,const uint8_t*,size_t),void(*)(void*));
extern "C" void native_hwui_texture_layer_acquire(void*);
extern "C" void native_hwui_texture_layer_release(void*);
extern "C" bool native_hwui_texture_layer_prepare(void*,int32_t,int32_t,bool);
extern "C" void native_hwui_texture_layer_set_paint(void*,const void*);
extern "C" void native_hwui_texture_layer_set_transform(void*,const void*);
extern "C" void native_hwui_texture_layer_set_surface_texture(void*,void*);
extern "C" void native_hwui_texture_layer_update_surface_texture(void*);
extern "C" bool native_hwui_nine_patch_is_chunk(const uint8_t*,size_t);
extern "C" void* native_hwui_nine_patch_create(const uint8_t*,size_t);
extern "C" void native_hwui_nine_patch_release(void*);
extern "C" void* native_hwui_nine_patch_transparent_region(void*,void*,const int32_t*);
#pragma GCC visibility pop
