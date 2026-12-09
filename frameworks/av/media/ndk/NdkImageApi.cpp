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

#include <media/NdkImageReaderInternal.h>

extern "C" {

EXPORT
void AImage_delete(AImage* image) { return android::media::ndk::AImage_delete(image); }

EXPORT
void AImage_deleteAsync(AImage* image, int releaseFenceFd) {
    return android::media::ndk::AImage_deleteAsync(image, releaseFenceFd);
}

EXPORT
media_status_t AImage_getWidth(const AImage* image, int32_t* width) {
    return android::media::ndk::AImage_getWidth(image, width);
}

EXPORT
media_status_t AImage_getHeight(const AImage* image, int32_t* height) {
    return android::media::ndk::AImage_getHeight(image, height);
}

EXPORT
media_status_t AImage_getFormat(const AImage* image, int32_t* format) {
    return android::media::ndk::AImage_getFormat(image, format);
}

EXPORT
media_status_t AImage_getCropRect(const AImage* image, AImageCropRect* rect) {
    return android::media::ndk::AImage_getCropRect(image, rect);
}

EXPORT
media_status_t AImage_getTimestamp(const AImage* image, int64_t* timestampNs) {
    return android::media::ndk::AImage_getTimestamp(image, timestampNs);
}

EXPORT
media_status_t AImage_getNumberOfPlanes(const AImage* image, int32_t* numPlanes) {
    return android::media::ndk::AImage_getNumberOfPlanes(image, numPlanes);
}

EXPORT
media_status_t AImage_getPlanePixelStride(const AImage* image, int planeIdx, int32_t* pixelStride) {
    return android::media::ndk::AImage_getPlanePixelStride(image, planeIdx, pixelStride);
}

EXPORT
media_status_t AImage_getPlaneRowStride(const AImage* image, int planeIdx, int32_t* rowStride) {
    return android::media::ndk::AImage_getPlaneRowStride(image, planeIdx, rowStride);
}

EXPORT
media_status_t AImage_getPlaneData(const AImage* image, int planeIdx, uint8_t** data,
                                   int* dataLength) {
    return android::media::ndk::AImage_getPlaneData(image, planeIdx, data, dataLength);
}

EXPORT
media_status_t AImage_getHardwareBuffer(const AImage* image, AHardwareBuffer** buffer) {
    return android::media::ndk::AImage_getHardwareBuffer(image, buffer);
}

EXPORT
media_status_t AImage_getDataSpace(const AImage* image, int32_t* dataSpace) {
    return android::media::ndk::AImage_getDataSpace(image, dataSpace);
}

EXPORT
media_status_t AImageReader_new(int32_t width, int32_t height, int32_t format, int32_t maxImages,
                                AImageReader** reader) {
    return android::media::ndk::AImageReader_new(width, height, format, maxImages, reader);
}

EXPORT
media_status_t AImageReader_getWindowNativeHandle(AImageReader* reader, native_handle** handle) {
    return android::media::ndk::AImageReader_getWindowNativeHandle(reader, handle);
}

EXPORT
media_status_t AImageReader_newWithDataSpace(int32_t width, int32_t height, uint64_t usage,
                                             int32_t maxImages, uint32_t hardwareBufferFormat,
                                             int32_t dataSpace, AImageReader** reader) {
    return android::media::ndk::AImageReader_newWithDataSpace(
        width, height, usage, maxImages, hardwareBufferFormat, dataSpace, reader);
}

EXPORT
media_status_t AImageReader_newWithUsage(int32_t width, int32_t height, int32_t format,
                                         uint64_t usage, int32_t maxImages, AImageReader** reader) {
    return android::media::ndk::AImageReader_newWithUsage(width, height, format, usage, maxImages,
                                                          reader);
}

EXPORT
void AImageReader_delete(AImageReader* reader) {
    return android::media::ndk::AImageReader_delete(reader);
}

EXPORT
media_status_t AImageReader_getWindow(AImageReader* reader, ANativeWindow** window) {
    return android::media::ndk::AImageReader_getWindow(reader, window);
}

EXPORT
media_status_t AImageReader_getWidth(const AImageReader* reader, int32_t* width) {
    return android::media::ndk::AImageReader_getWidth(reader, width);
}

EXPORT
media_status_t AImageReader_getHeight(const AImageReader* reader, int32_t* height) {
    return android::media::ndk::AImageReader_getHeight(reader, height);
}

EXPORT
media_status_t AImageReader_getFormat(const AImageReader* reader, int32_t* format) {
    return android::media::ndk::AImageReader_getFormat(reader, format);
}

EXPORT
media_status_t AImageReader_getMaxImages(const AImageReader* reader, int32_t* maxImages) {
    return android::media::ndk::AImageReader_getMaxImages(reader, maxImages);
}

EXPORT
media_status_t AImageReader_acquireNextImage(AImageReader* reader, AImage** image) {
    return android::media::ndk::AImageReader_acquireNextImage(reader, image);
}

EXPORT
media_status_t AImageReader_acquireLatestImage(AImageReader* reader, AImage** image) {
    return android::media::ndk::AImageReader_acquireLatestImage(reader, image);
}

EXPORT
media_status_t AImageReader_acquireNextImageAsync(AImageReader* reader, AImage** image,
                                                  int* acquireFenceFd) {
    return android::media::ndk::AImageReader_acquireNextImageAsync(reader, image, acquireFenceFd);
}

EXPORT
media_status_t AImageReader_acquireLatestImageAsync(AImageReader* reader, AImage** image,
                                                    int* acquireFenceFd) {
    return android::media::ndk::AImageReader_acquireLatestImageAsync(reader, image, acquireFenceFd);
}

EXPORT
media_status_t AImageReader_setImageListener(AImageReader* reader,
                                             AImageReader_ImageListener* listener) {
    return android::media::ndk::AImageReader_setImageListener(reader, listener);
}

EXPORT
media_status_t AImageReader_setBufferRemovedListener(AImageReader* reader,
                                                     AImageReader_BufferRemovedListener* listener) {
    return android::media::ndk::AImageReader_setBufferRemovedListener(reader, listener);
}

}  // extern "C"
