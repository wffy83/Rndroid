/* SPDX-License-Identifier: Apache-2.0 */
#pragma once
#include <stdint.h>
#include <stddef.h>
#include <memory>
#include <mutex>
#include "SkColorType.h"

class SkColorSpace;
namespace android { class Bitmap; }

// Original Bitmap JNI replacement language edge, not an APP transport or codec.
// A nonnull peer owns the same BitmapWrapper/Bitmap creation ref; failure 1 is
// the original final object/allocation OOM, whereas decode-null is {null,0};
// failure 2 is an invalid/closed native Asset language-boundary argument.
struct NativeBitmapResult { void* peer; int32_t failure; };
struct NativeBitmapInfo { int32_t width; int32_t height; bool immutable; };
struct NativeBitmapColorProfile {
    int32_t kind;
    float transform[9];
    double parameters[7];
};
NativeBitmapColorProfile native_bitmap_color_profile(SkColorSpace*, SkColorType);
// Selected new BitmapFactory.Options: all inputs retain the original defaults,
// except the selected inJustDecodeBounds and inPreferredConfig fields. The callback commits MIME,
// dimensions, Config and shared ColorSpace before pixel allocation, like doDecode.
// Return 1 is the MIME allocation failure (native early return); 2 is the
// ColorSpace pending failure (native decoding continues before it escapes).
struct NativeBitmapDefaultOptions {
    void* context;
    int32_t (*publish)(void*, int32_t, int32_t, const char*, int32_t, const NativeBitmapColorProfile*);
    bool onlyBounds;
    int32_t preferredConfig;
};
// The original InputStream virtual calls at the language edge. One temporary
// byte array remains with the Rust caller, not a second stream/fd owner.
struct NativeBitmapInputStream {
    void* context;
    int32_t (*read)(void*, void*, size_t);
    bool (*skip)(void*, int64_t, int64_t*);
};
static_assert(sizeof(NativeBitmapResult) == (sizeof(void*) == 8 ? 16 : 8));
static_assert(sizeof(NativeBitmapDefaultOptions) == (sizeof(void*) == 8 ? 24 : 16));
static_assert(sizeof(NativeBitmapInputStream) == (sizeof(void*) == 8 ? 24 : 12));
static_assert(sizeof(NativeBitmapColorProfile) == 96);
int32_t native_bitmap_common_color_space(SkColorSpace*, SkColorType);
NativeBitmapResult native_bitmap_peer_adopt(void* bitmap, void* peeker);
// Same HWUI internal BitmapWrapper -> Bitmap borrow for CanvasJNI. The Rust
// caller holds its Bitmap object/peer lock for the complete synchronous draw.
android::Bitmap* native_bitmap_peer_bitmap(void* peer);
std::shared_ptr<std::recursive_mutex> native_bitmap_peer_pixel_mutex(void* peer);
extern "C" NativeBitmapResult native_bitmap_decode_asset_default(
        void* asset, const NativeBitmapDefaultOptions* options);
extern "C" NativeBitmapResult native_bitmap_decode_fd_default(
        int descriptor, const NativeBitmapDefaultOptions* options);
extern "C" bool native_bitmap_is_seekable(int descriptor);
extern "C" NativeBitmapResult native_bitmap_decode_stream_default(
        const NativeBitmapInputStream*, const NativeBitmapDefaultOptions* options);
extern "C" void native_bitmap_peer_destroy(void* peer);
extern "C" void native_bitmap_peer_recycle(void* peer);
extern "C" NativeBitmapInfo native_bitmap_peer_info(void* peer);
extern "C" int32_t native_bitmap_peer_named_color_space(void* peer);
extern "C" NativeBitmapColorProfile native_bitmap_peer_color_profile(void* peer);
extern "C" NativeBitmapResult native_bitmap_peer_scale(void* peer, int32_t width, int32_t height, bool filter);
extern "C" void native_bitmap_peer_get_pixels(void* peer, int32_t* pixels);
extern "C" int32_t native_bitmap_default_density_value();
extern "C" int32_t native_bitmap_peer_row_bytes(void* peer);
extern "C" int32_t native_bitmap_peer_config(void* peer);
extern "C" bool native_bitmap_peer_is_premultiplied(void* peer);
extern "C" bool native_bitmap_peer_has_alpha(void* peer);
extern "C" void native_bitmap_peer_set_has_alpha(void* peer, bool hasAlpha, bool requestPremul);
extern "C" bool native_bitmap_peer_has_mipmap(void* peer);
extern "C" void native_bitmap_peer_set_has_mipmap(void* peer, bool value);
extern "C" NativeBitmapResult native_bitmap_decode_bytes_options(
        const void*, size_t, const NativeBitmapDefaultOptions*);
extern "C" NativeBitmapResult native_bitmap_peer_copy(void*, int32_t config, bool isMutable,
                                                      bool taskSnapshot);
extern "C" bool native_bitmap_peer_copy_pixels_from_buffer(void*, const void*, size_t);
extern "C" void native_bitmap_peer_set_premultiplied(void*, bool);
