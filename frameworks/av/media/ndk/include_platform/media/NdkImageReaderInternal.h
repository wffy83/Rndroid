/*
 * Copyright (C) 2016 The Android Open Source Project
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

#pragma once

#include <media/NdkImage.h>
#include <media/NdkImageReader.h>

struct native_handle;

// Platform implementations used by the public Media NDK and by HWUI.
// Both clients create and release the same reader and image objects.
namespace android::media::ndk {

decltype(::AImage_delete) AImage_delete;
decltype(::AImage_deleteAsync) AImage_deleteAsync;
decltype(::AImage_getWidth) AImage_getWidth;
decltype(::AImage_getHeight) AImage_getHeight;
decltype(::AImage_getFormat) AImage_getFormat;
decltype(::AImage_getCropRect) AImage_getCropRect;
decltype(::AImage_getTimestamp) AImage_getTimestamp;
decltype(::AImage_getNumberOfPlanes) AImage_getNumberOfPlanes;
decltype(::AImage_getPlanePixelStride) AImage_getPlanePixelStride;
decltype(::AImage_getPlaneRowStride) AImage_getPlaneRowStride;
decltype(::AImage_getPlaneData) AImage_getPlaneData;
decltype(::AImage_getHardwareBuffer) AImage_getHardwareBuffer;
decltype(::AImage_getDataSpace) AImage_getDataSpace;
decltype(::AImageReader_new) AImageReader_new;
media_status_t AImageReader_getWindowNativeHandle(AImageReader* reader, native_handle** handle);
decltype(::AImageReader_newWithDataSpace) AImageReader_newWithDataSpace;
decltype(::AImageReader_newWithUsage) AImageReader_newWithUsage;
decltype(::AImageReader_delete) AImageReader_delete;
decltype(::AImageReader_getWindow) AImageReader_getWindow;
decltype(::AImageReader_getWidth) AImageReader_getWidth;
decltype(::AImageReader_getHeight) AImageReader_getHeight;
decltype(::AImageReader_getFormat) AImageReader_getFormat;
decltype(::AImageReader_getMaxImages) AImageReader_getMaxImages;
decltype(::AImageReader_acquireNextImage) AImageReader_acquireNextImage;
decltype(::AImageReader_acquireLatestImage) AImageReader_acquireLatestImage;
decltype(::AImageReader_acquireNextImageAsync) AImageReader_acquireNextImageAsync;
decltype(::AImageReader_acquireLatestImageAsync) AImageReader_acquireLatestImageAsync;
decltype(::AImageReader_setImageListener) AImageReader_setImageListener;
decltype(::AImageReader_setBufferRemovedListener) AImageReader_setBufferRemovedListener;

}  // namespace android::media::ndk
