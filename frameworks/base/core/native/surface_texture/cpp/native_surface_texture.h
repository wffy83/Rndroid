// SPDX-License-Identifier: Apache-2.0
#pragma once
#include <cstdint>
// Native owner weak-listener/three-sp carrier, not ASurfaceTexture/producer layout.
extern "C" void* native_surface_texture_create(bool,int32_t,bool,void*,void(*)(void*),void(*)(void*));
extern "C" void native_surface_texture_finalize(void*);
extern "C" void native_surface_texture_set_default_size(const void*,int32_t,int32_t);
extern "C" int32_t native_surface_texture_update(const void*);
extern "C" int32_t native_surface_texture_release_image(const void*);
extern "C" int32_t native_surface_texture_detach(const void*);
extern "C" int32_t native_surface_texture_attach(const void*,int32_t);
extern "C" void native_surface_texture_matrix(const void*,float*);
extern "C" int64_t native_surface_texture_timestamp(const void*);
extern "C" int32_t native_surface_texture_data_space(const void*);
extern "C" void native_surface_texture_abandon(const void*);
extern "C" bool native_surface_texture_is_abandoned(const void*);
extern "C" void* native_surface_texture_borrow_producer(const void*);
extern "C" void* native_surface_texture_acquire_ndk(const void*);
