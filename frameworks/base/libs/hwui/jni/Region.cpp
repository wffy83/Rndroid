/*
 * Copyright (C) 2011 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */
// Modified for the Native Android port.

#include "SkRegion.h"
#include "SkPath.h"
#include "GraphicsJNI.h"
#include "../native/include/native_graphics_region_values.h"
#include "../native/include/native_graphics_region_iterator.h"

#ifdef __ANDROID__ // Layoutlib does not support parcel
#include <android/binder_parcel.h>
#include <android/binder_parcel_jni.h>
#include <android/binder_parcel_utils.h>
#endif

namespace android {

static jfieldID gRegion_nativeInstanceFieldID;

static inline jboolean boolTojboolean(bool value) {
    return value ? JNI_TRUE : JNI_FALSE;
}

static inline SkRegion* GetSkRegion(JNIEnv* env, jobject regionObject) {
    jlong regionHandle = env->GetLongField(regionObject, gRegion_nativeInstanceFieldID);
    SkRegion* region = reinterpret_cast<SkRegion*>(regionHandle);
    SkASSERT(region != NULL);
    return region;
}

// Native Framework clients share this exact HWUI SkRegion owner. Region's
// existing JNI constructor/destructor below call the same native operations;
// no second Skia/HWUI DSO or local WMS region representation is introduced.
extern "C" __attribute__((visibility("default"))) void* native_graphics_region_create() {
    return new SkRegion;
}

extern "C" __attribute__((visibility("default"))) void native_graphics_region_destroy(
        void* pointer) {
    SkRegion* region = static_cast<SkRegion*>(pointer);
    SkASSERT(region);
    delete region;
}

extern "C" __attribute__((visibility("default"))) void native_graphics_region_set_region(
        void* destination, const void* source) {
    SkRegion* dst = static_cast<SkRegion*>(destination);
    const SkRegion* src = static_cast<const SkRegion*>(source);
    SkASSERT(dst && src);
    *dst = *src;
}

extern "C" __attribute__((visibility("default"))) bool native_graphics_region_set_rect(
        void* destination, int32_t left, int32_t top, int32_t right, int32_t bottom) {
    SkRegion* dst = static_cast<SkRegion*>(destination);
    SkASSERT(dst);
    return dst->setRect({left, top, right, bottom});
}

static jlong Region_constructor(JNIEnv* env, jobject) {
    return reinterpret_cast<jlong>(native_graphics_region_create());
}

static void Region_destructor(JNIEnv* env, jobject, jlong regionHandle) {
    native_graphics_region_destroy(reinterpret_cast<void*>(regionHandle));
}

static void Region_setRegion(JNIEnv* env, jobject, jlong dstHandle, jlong srcHandle) {
    native_graphics_region_set_region(reinterpret_cast<void*>(dstHandle),
            reinterpret_cast<const void*>(srcHandle));
}

static jboolean Region_setRect(JNIEnv* env, jobject, jlong dstHandle, jint left, jint top, jint right, jint bottom) {
    return boolTojboolean(native_graphics_region_set_rect(reinterpret_cast<void*>(dstHandle),
            left, top, right, bottom));
}

static jboolean Region_setPath(JNIEnv* env, jobject, jlong dstHandle,
                               jlong pathHandle, jlong clipHandle) {
    SkRegion*       dst  = reinterpret_cast<SkRegion*>(dstHandle);
    const SkPath*   path = reinterpret_cast<SkPath*>(pathHandle);
    const SkRegion* clip = reinterpret_cast<SkRegion*>(clipHandle);
    SkASSERT(dst && path && clip);
    bool result = dst->setPath(*path, *clip);
    return boolTojboolean(result);

}

// ABI-INTEROP: Region_setPath
extern "C" __attribute__((visibility("default"))) bool native_graphics_region_set_path(void* destination,
        const void* path, const void* clip) {
    return static_cast<SkRegion*>(destination)->setPath(
            *static_cast<const SkPath*>(path), *static_cast<const SkRegion*>(clip));
}

// ABI-INTEROP: Region_getBounds
extern "C" __attribute__((visibility("default"))) bool native_graphics_region_get_bounds(const void* pointer, int32_t* output) {
    const SkRegion* region = static_cast<const SkRegion*>(pointer);
    const SkIRect& bounds = region->getBounds();
    output[0] = bounds.fLeft;
    output[1] = bounds.fTop;
    output[2] = bounds.fRight;
    output[3] = bounds.fBottom;
    return !region->isEmpty();
}

static jboolean Region_getBounds(JNIEnv* env, jobject, jlong regionHandle, jobject rectBounds) {
    SkRegion* region = reinterpret_cast<SkRegion*>(regionHandle);
    GraphicsJNI::irect_to_jrect(region->getBounds(), env, rectBounds);
    bool result = !region->isEmpty();
    return boolTojboolean(result);
}

static jboolean Region_getBoundaryPath(JNIEnv* env, jobject, jlong regionHandle, jlong pathHandle) {
    const SkRegion* region = reinterpret_cast<SkRegion*>(regionHandle);
    SkPath*   path = reinterpret_cast<SkPath*>(pathHandle);
    bool result = region->getBoundaryPath(path);
    return boolTojboolean(result);
}

static jboolean Region_op0(JNIEnv* env, jobject, jlong dstHandle, jint left, jint top, jint right, jint bottom, jint op) {
    SkRegion* dst = reinterpret_cast<SkRegion*>(dstHandle);
    bool result = dst->op({left, top, right, bottom}, (SkRegion::Op)op);
    return boolTojboolean(result);
}

static jboolean Region_op1(JNIEnv* env, jobject, jlong dstHandle, jobject rectObject, jlong regionHandle, jint op) {
    SkRegion* dst = reinterpret_cast<SkRegion*>(dstHandle);
    const SkRegion* region = reinterpret_cast<SkRegion*>(regionHandle);
    SkIRect    ir;
    GraphicsJNI::jrect_to_irect(env, rectObject, &ir);
    bool result = dst->op(ir, *region, (SkRegion::Op)op);
    return boolTojboolean(result);
}

static jboolean Region_op2(JNIEnv* env, jobject, jlong dstHandle, jlong region1Handle, jlong region2Handle, jint op) {
    SkRegion* dst = reinterpret_cast<SkRegion*>(dstHandle);
    const SkRegion* region1 = reinterpret_cast<SkRegion*>(region1Handle);
    const SkRegion* region2 = reinterpret_cast<SkRegion*>(region2Handle);
    bool result = dst->op(*region1, *region2, (SkRegion::Op)op);
    return boolTojboolean(result);
}

////////////////////////////////////  These are methods, not static

static jboolean Region_isEmpty(JNIEnv* env, jobject region) {
    bool result = native_graphics_region_is_empty(GetSkRegion(env, region));
    return boolTojboolean(result);
}

static jboolean Region_isRect(JNIEnv* env, jobject region) {
    bool result = GetSkRegion(env, region)->isRect();
    return boolTojboolean(result);
}

static jboolean Region_isComplex(JNIEnv* env, jobject region) {
    bool result = GetSkRegion(env, region)->isComplex();
    return boolTojboolean(result);
}

static jboolean Region_contains(JNIEnv* env, jobject region, jint x, jint y) {
    bool result = GetSkRegion(env, region)->contains(x, y);
    return boolTojboolean(result);
}

static jboolean Region_quickContains(JNIEnv* env, jobject region, jint left, jint top, jint right, jint bottom) {
    bool result = GetSkRegion(env, region)->quickContains({left, top, right, bottom});
    return boolTojboolean(result);
}

static jboolean Region_quickRejectIIII(JNIEnv* env, jobject region, jint left, jint top, jint right, jint bottom) {
    SkIRect ir;
    ir.setLTRB(left, top, right, bottom);
    bool result = GetSkRegion(env, region)->quickReject(ir);
    return boolTojboolean(result);
}

static jboolean Region_quickRejectRgn(JNIEnv* env, jobject region, jobject other) {
    bool result = GetSkRegion(env, region)->quickReject(*GetSkRegion(env, other));
    return boolTojboolean(result);
}

static void Region_translate(JNIEnv* env, jobject region, jint x, jint y, jobject dst) {
    SkRegion* rgn = GetSkRegion(env, region);
    if (dst)
        rgn->translate(x, y, GetSkRegion(env, dst));
    else
        rgn->translate(x, y);
}

// Scale the rectangle by given scale and set the reuslt to the dst.
static void scale_rect(SkIRect* dst, const SkIRect& src, float scale) {
   dst->fLeft = (int)::roundf(src.fLeft * scale);
   dst->fTop = (int)::roundf(src.fTop * scale);
   dst->fRight = (int)::roundf(src.fRight * scale);
   dst->fBottom = (int)::roundf(src.fBottom * scale);
}

// Scale the region by given scale and set the reuslt to the dst.
// dest and src can be the same region instance.
static void scale_rgn(SkRegion* dst, const SkRegion& src, float scale) {
   SkRegion tmp;
   SkRegion::Iterator iter(src);

   for (; !iter.done(); iter.next()) {
       SkIRect r;
       scale_rect(&r, iter.rect(), scale);
       tmp.op(r, SkRegion::kUnion_Op);
   }
   dst->swap(tmp);
}

static void Region_scale(JNIEnv* env, jobject region, jfloat scale, jobject dst) {
    SkRegion* rgn = GetSkRegion(env, region);
    if (dst)
        scale_rgn(GetSkRegion(env, dst), *rgn, scale);
    else
        scale_rgn(rgn, *rgn, scale);
}

// ABI-INTEROP: Region_op0
extern "C" bool native_graphics_region_op_rect(void* region, int32_t left, int32_t top,
        int32_t right, int32_t bottom, int32_t operation) {
    return static_cast<SkRegion*>(region)->op({left, top, right, bottom},
            static_cast<SkRegion::Op>(operation));
}
// ABI-INTEROP: Region_op2
extern "C" bool native_graphics_region_op_region(void* region, const void* other, int32_t operation) {
    auto* destination = static_cast<SkRegion*>(region);
    return destination->op(*destination, *static_cast<const SkRegion*>(other),
            static_cast<SkRegion::Op>(operation));
}
// ABI-INTEROP: Region_translate
extern "C" void native_graphics_region_translate(void* region, int32_t x, int32_t y) {
    static_cast<SkRegion*>(region)->translate(x, y);
}
// ABI-INTEROP: Region_scale
extern "C" void native_graphics_region_scale(void* region, float scale) {
    auto* destination = static_cast<SkRegion*>(region);
    scale_rgn(destination, *destination, scale);
}

// Rust replaces only the old JNI String construction; SkRegion's original
// malloc buffer and algorithm remain here.
// ABI-INTEROP: Region_toString
extern "C" __attribute__((visibility("default"))) char* native_graphics_region_to_string_buffer(void* region) {
    return static_cast<SkRegion*>(region)->toString();
}

static jstring Region_toString(JNIEnv* env, jobject clazz, jlong regionHandle) {
    SkRegion* region = reinterpret_cast<SkRegion*>(regionHandle);
    char* str = region->toString();
    if (str == NULL) {
        return NULL;
    }
    jstring result = env->NewStringUTF(str);
    free(str);
    return result;
}

////////////////////////////////////////////////////////////////////////////////////////////////////////////

// ABI-INTEROP: Region_createFromParcel
extern "C" void* native_graphics_region_create_from_parcel(const void* parcel)
{
#ifdef __ANDROID__ // Layoutlib does not support parcel
    if (parcel == nullptr) {
        return 0;
    }

    std::vector<int32_t> rects;

    const AParcel* p = static_cast<const AParcel*>(parcel);
    ndk::AParcel_readVector(p, &rects);

    if ((rects.size() % 4) != 0) {
        return 0;
    }

    SkRegion* region = new SkRegion;
    for (size_t x = 0; x + 4 <= rects.size(); x += 4) {
        region->op({rects[x], rects[x+1], rects[x+2], rects[x+3]}, SkRegion::kUnion_Op);
    }

    return region;
#else
    return 0;
#endif
}

// ABI-INTEROP: Region_writeToParcel
extern "C" bool native_graphics_region_write_to_parcel(const void* regionHandle, void* parcel)
{
#ifdef __ANDROID__ // Layoutlib does not support parcel
    const SkRegion* region = static_cast<const SkRegion*>(regionHandle);
    if (parcel == nullptr) {
        return JNI_FALSE;
    }

    std::vector<int32_t> rects;
    SkRegion::Iterator it(*region);
    while (!it.done()) {
        const SkIRect& r = it.rect();
        rects.push_back(r.fLeft);
        rects.push_back(r.fTop);
        rects.push_back(r.fRight);
        rects.push_back(r.fBottom);
        it.next();
    }

    AParcel* p = static_cast<AParcel*>(parcel);
    ndk::AParcel_writeVector(p, rects);

    return JNI_TRUE;
#else
    return JNI_FALSE;
#endif
}

static jlong Region_createFromParcel(JNIEnv* env, jobject clazz, jobject parcel)
{
#ifdef __ANDROID__ // Layoutlib does not support parcel
    if (parcel == nullptr) return 0;
    AParcel* p = AParcel_fromJavaParcel(env, parcel);
    void* region = native_graphics_region_create_from_parcel(p);
    AParcel_delete(p);
    return reinterpret_cast<jlong>(region);
#else
    return 0;
#endif
}

static jboolean Region_writeToParcel(JNIEnv* env, jobject clazz, jlong regionHandle, jobject parcel)
{
#ifdef __ANDROID__ // Layoutlib does not support parcel
    if (parcel == nullptr) return JNI_FALSE;
    AParcel* p = AParcel_fromJavaParcel(env, parcel);
    const bool written = native_graphics_region_write_to_parcel(
            reinterpret_cast<const void*>(regionHandle), p);
    AParcel_delete(p);
    return boolTojboolean(written);
#else
    return JNI_FALSE;
#endif
}

////////////////////////////////////////////////////////////////////////////////////////////////////////////

static jboolean Region_equals(JNIEnv* env, jobject clazz, jlong r1Handle, jlong r2Handle)
{
    const SkRegion *r1 = reinterpret_cast<SkRegion*>(r1Handle);
    const SkRegion *r2 = reinterpret_cast<SkRegion*>(r2Handle);
    return boolTojboolean(native_graphics_region_equals(r1, r2));
}

// ABI-INTEROP: Region_contains
extern "C" bool native_graphics_region_contains(const void* region, int32_t x, int32_t y) {
    return static_cast<const SkRegion*>(region)->contains(x, y);
}

// API: M:android.graphics.Region#isEmpty()
extern "C" bool native_graphics_region_is_empty(const void* region) {
    return static_cast<const SkRegion*>(region)->isEmpty();
}

// Region's actual public override of Object.equals, using the original SkRegion owner.
// API: M:java.lang.Object#equals(Object)
extern "C" bool native_graphics_region_equals(const void* region, const void* other) {
    return *static_cast<const SkRegion*>(region) == *static_cast<const SkRegion*>(other);
}

////////////////////////////////////////////////////////////////////////////////////////////////////////////

// The Native public RegionIterator entrypoints use this same original allocator.
struct RgnIterPair {
    SkRegion            fRgn;   // a copy of the caller's region
    SkRegion::Iterator  fIter;  // an iterator acting upon the copy (fRgn)

    explicit RgnIterPair(const SkRegion& rgn) : fRgn(rgn) {
        // have our iterator reference our copy (fRgn), so we know it will be
        // unchanged for the lifetime of the iterator
        fIter.reset(fRgn);
    }
};

// API: C:android.graphics.RegionIterator#<init>(android.graphics.Region)
extern "C" __attribute__((visibility("default"))) void* native_graphics_region_iterator_create(
        const void* borrowed_region) {
    const auto* region = static_cast<const SkRegion*>(borrowed_region);
    SkASSERT(region);
    return new RgnIterPair(*region);
}

// API: C:android.graphics.RegionIterator#<init>(android.graphics.Region)
extern "C" __attribute__((visibility("default"))) void native_graphics_region_iterator_destroy(
        void* owned_iterator) {
    auto* pair = static_cast<RgnIterPair*>(owned_iterator);
    SkASSERT(pair);
    delete pair;
}

// API: M:android.graphics.RegionIterator#next(android.graphics.Rect)
extern "C" __attribute__((visibility("default"))) bool native_graphics_region_iterator_next(
        void* iterator, int32_t* out_rect4) {
    auto* pair = static_cast<RgnIterPair*>(iterator);
    SkASSERT(pair && out_rect4);
    if (pair->fIter.done()) return false;
    const auto& rect = pair->fIter.rect();
    out_rect4[0] = rect.fLeft;
    out_rect4[1] = rect.fTop;
    out_rect4[2] = rect.fRight;
    out_rect4[3] = rect.fBottom;
    pair->fIter.next();
    return true;
}

static jlong RegionIter_constructor(JNIEnv* env, jobject, jlong regionHandle)
{
    const SkRegion* region = reinterpret_cast<SkRegion*>(regionHandle);
    SkASSERT(region);
    return reinterpret_cast<jlong>(native_graphics_region_iterator_create(region));
}

static void RegionIter_destructor(JNIEnv* env, jobject, jlong pairHandle)
{
    RgnIterPair* pair = reinterpret_cast<RgnIterPair*>(pairHandle);
    SkASSERT(pair);
    native_graphics_region_iterator_destroy(pair);
}

static jboolean RegionIter_next(JNIEnv* env, jobject, jlong pairHandle, jobject rectObject)
{
    RgnIterPair* pair = reinterpret_cast<RgnIterPair*>(pairHandle);
    // the caller has checked that rectObject is not nul
    SkASSERT(pair);
    SkASSERT(rectObject);

    int32_t rect[4];
    if (native_graphics_region_iterator_next(pair, rect)) {
        GraphicsJNI::irect_to_jrect(SkIRect::MakeLTRB(rect[0], rect[1], rect[2], rect[3]),
                                    env, rectObject);
        return JNI_TRUE;
    }
    return JNI_FALSE;
}

////////////////////////////////////////////////////////////////////////////////////////////////////////////

static const JNINativeMethod gRegionIterMethods[] = {
    { "nativeConstructor",  "(J)J",                         (void*)RegionIter_constructor   },
    { "nativeDestructor",   "(J)V",                         (void*)RegionIter_destructor    },
    { "nativeNext",         "(JLandroid/graphics/Rect;)Z",  (void*)RegionIter_next          }
};

static const JNINativeMethod gRegionMethods[] = {
    // these are static methods
    { "nativeConstructor",      "()J",                              (void*)Region_constructor       },
    { "nativeDestructor",       "(J)V",                             (void*)Region_destructor        },
    { "nativeSetRegion",        "(JJ)V",                            (void*)Region_setRegion         },
    { "nativeSetRect",          "(JIIII)Z",                         (void*)Region_setRect           },
    { "nativeSetPath",          "(JJJ)Z",                           (void*)Region_setPath           },
    { "nativeGetBounds",        "(JLandroid/graphics/Rect;)Z",      (void*)Region_getBounds         },
    { "nativeGetBoundaryPath",  "(JJ)Z",                            (void*)Region_getBoundaryPath   },
    { "nativeOp",               "(JIIIII)Z",                        (void*)Region_op0               },
    { "nativeOp",               "(JLandroid/graphics/Rect;JI)Z",    (void*)Region_op1               },
    { "nativeOp",               "(JJJI)Z",                          (void*)Region_op2               },
    // these are methods that take the java region object
    { "isEmpty",                "()Z",                              (void*)Region_isEmpty           },
    { "isRect",                 "()Z",                              (void*)Region_isRect            },
    { "isComplex",              "()Z",                              (void*)Region_isComplex         },
    { "contains",               "(II)Z",                            (void*)Region_contains          },
    { "quickContains",          "(IIII)Z",                          (void*)Region_quickContains     },
    { "quickReject",            "(IIII)Z",                          (void*)Region_quickRejectIIII   },
    { "quickReject",            "(Landroid/graphics/Region;)Z",     (void*)Region_quickRejectRgn    },
    { "scale",                  "(FLandroid/graphics/Region;)V",    (void*)Region_scale             },
    { "translate",              "(IILandroid/graphics/Region;)V",   (void*)Region_translate         },
    { "nativeToString",         "(J)Ljava/lang/String;",            (void*)Region_toString          },
    // parceling methods
    { "nativeCreateFromParcel", "(Landroid/os/Parcel;)J",           (void*)Region_createFromParcel  },
    { "nativeWriteToParcel",    "(JLandroid/os/Parcel;)Z",          (void*)Region_writeToParcel     },
    { "nativeEquals",           "(JJ)Z",                            (void*)Region_equals            },
};

int register_android_graphics_Region(JNIEnv* env)
{
    jclass clazz = FindClassOrDie(env, "android/graphics/Region");

    gRegion_nativeInstanceFieldID = GetFieldIDOrDie(env, clazz, "mNativeRegion", "J");

    RegisterMethodsOrDie(env, "android/graphics/Region", gRegionMethods, NELEM(gRegionMethods));
    return RegisterMethodsOrDie(env, "android/graphics/RegionIterator", gRegionIterMethods,
                                NELEM(gRegionIterMethods));
}

} // namespace android
