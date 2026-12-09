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
// Modified for the Native Android port.

#include "PdfUtils.h"

#include "jni.h"
#include <dlfcn.h>
#include <nativehelper/JNIHelp.h>

#undef LOG_TAG
#define LOG_TAG "PdfUtils"
#include <utils/Log.h>

namespace android {

template <typename Function>
static Function bindPdfiumSymbol(void* library, const char* name) {
    auto address = dlsym(library, name);
    LOG_ALWAYS_FATAL_IF(address == nullptr, "Could not resolve %s from libpdfium: %s", name,
                        dlerror());
    return reinterpret_cast<Function>(address);
}

#define BIND_PDFIUM_FUNCTION(name) name(bindPdfiumSymbol<decltype(name)>(library, #name))
PdfiumFunctions::PdfiumFunctions(void* library)
      : BIND_PDFIUM_FUNCTION(FPDFBitmap_CreateEx),
        BIND_PDFIUM_FUNCTION(FPDFPage_Delete),
        BIND_PDFIUM_FUNCTION(FPDFPage_GetCropBox),
        BIND_PDFIUM_FUNCTION(FPDFPage_GetMediaBox),
        BIND_PDFIUM_FUNCTION(FPDFPage_SetCropBox),
        BIND_PDFIUM_FUNCTION(FPDFPage_SetMediaBox),
        BIND_PDFIUM_FUNCTION(FPDFPage_TransFormWithClip),
        BIND_PDFIUM_FUNCTION(FPDF_CloseDocument),
        BIND_PDFIUM_FUNCTION(FPDF_ClosePage),
        BIND_PDFIUM_FUNCTION(FPDF_DestroyLibrary),
        BIND_PDFIUM_FUNCTION(FPDF_GetLastError),
        BIND_PDFIUM_FUNCTION(FPDF_GetPageCount),
        BIND_PDFIUM_FUNCTION(FPDF_GetPageHeight),
        BIND_PDFIUM_FUNCTION(FPDF_GetPageSizeByIndex),
        BIND_PDFIUM_FUNCTION(FPDF_InitLibrary),
        BIND_PDFIUM_FUNCTION(FPDF_LoadCustomDocument),
        BIND_PDFIUM_FUNCTION(FPDF_LoadPage),
        BIND_PDFIUM_FUNCTION(FPDF_RenderPageBitmapWithMatrix),
        BIND_PDFIUM_FUNCTION(FPDF_SaveAsCopy),
        BIND_PDFIUM_FUNCTION(FPDF_VIEWERREF_GetPrintScaling) {}
#undef BIND_PDFIUM_FUNCTION

const PdfiumFunctions& pdfium() {
    static const PdfiumFunctions functions = [] {
        // The existing Pdfium init/destroy counter still owns the PDF engine's state.
        auto library = dlopen("libpdfium.so", RTLD_NOW | RTLD_LOCAL);
        LOG_ALWAYS_FATAL_IF(library == nullptr, "Could not load libpdfium: %s", dlerror());
        return PdfiumFunctions(library);
    }();
    return functions;
}

static int sUnmatchedPdfiumInitRequestCount = 0;

int getBlock(void* param, unsigned long position, unsigned char* outBuffer,
        unsigned long size) {
    const int fd = reinterpret_cast<intptr_t>(param);
    const int readCount = pread(fd, outBuffer, size, position);
    if (readCount < 0) {
        ALOGE("Cannot read from file descriptor. Error:%d", errno);
        return 0;
    }
    return 1;
}

// Check if the last pdfium command failed and if so, forward the error to java via an exception. If
// this function returns true an exception is pending.
bool forwardPdfiumError(JNIEnv* env) {
    long error = pdfium().FPDF_GetLastError();
    switch (error) {
        case FPDF_ERR_SUCCESS:
            return false;
        case FPDF_ERR_FILE:
            jniThrowException(env, "java/io/IOException", "file not found or cannot be opened");
            break;
        case FPDF_ERR_FORMAT:
            jniThrowException(env, "java/io/IOException", "file not in PDF format or corrupted");
            break;
        case FPDF_ERR_PASSWORD:
            jniThrowException(env, "java/lang/SecurityException",
                    "password required or incorrect password");
            break;
        case FPDF_ERR_SECURITY:
            jniThrowException(env, "java/lang/SecurityException", "unsupported security scheme");
            break;
        case FPDF_ERR_PAGE:
            jniThrowException(env, "java/io/IOException", "page not found or content error");
            break;
#ifdef PDF_ENABLE_XFA
        case FPDF_ERR_XFALOAD:
            jniThrowException(env, "java/lang/Exception", "load XFA error");
            break;
        case FPDF_ERR_XFALAYOUT:
            jniThrowException(env, "java/lang/Exception", "layout XFA error");
            break;
#endif  // PDF_ENABLE_XFA
        case FPDF_ERR_UNKNOWN:
        default:
            jniThrowExceptionFmt(env, "java/lang/Exception", "unknown error %d", error);
    }

    return true;
}

static void initializeLibraryIfNeeded(JNIEnv* env) {
    if (sUnmatchedPdfiumInitRequestCount == 0) {
        pdfium().FPDF_InitLibrary();
    }

    sUnmatchedPdfiumInitRequestCount++;
}

static void destroyLibraryIfNeeded(JNIEnv* env, bool handleError) {
    if (sUnmatchedPdfiumInitRequestCount == 1) {
        pdfium().FPDF_DestroyLibrary();
    }

    sUnmatchedPdfiumInitRequestCount--;
}

jlong nativeOpen(JNIEnv* env, jclass thiz, jint fd, jlong size) {
    initializeLibraryIfNeeded(env);

    FPDF_FILEACCESS loader;
    loader.m_FileLen = size;
    loader.m_Param = reinterpret_cast<void*>(intptr_t(fd));
    loader.m_GetBlock = &getBlock;

    FPDF_DOCUMENT document = pdfium().FPDF_LoadCustomDocument(&loader, NULL);
    if (!document) {
        forwardPdfiumError(env);
        destroyLibraryIfNeeded(env, false);
        return -1;
    }

    return reinterpret_cast<jlong>(document);
}

void nativeClose(JNIEnv* env, jclass thiz, jlong documentPtr) {
    FPDF_DOCUMENT document = reinterpret_cast<FPDF_DOCUMENT>(documentPtr);
    pdfium().FPDF_CloseDocument(document);

    destroyLibraryIfNeeded(env, true);
}

jint nativeGetPageCount(JNIEnv* env, jclass thiz, jlong documentPtr) {
    FPDF_DOCUMENT document = reinterpret_cast<FPDF_DOCUMENT>(documentPtr);

    return pdfium().FPDF_GetPageCount(document);
}

jboolean nativeScaleForPrinting(JNIEnv* env, jclass thiz, jlong documentPtr) {
    FPDF_DOCUMENT document = reinterpret_cast<FPDF_DOCUMENT>(documentPtr);
    FPDF_BOOL printScaling = pdfium().FPDF_VIEWERREF_GetPrintScaling(document);

    return printScaling ? JNI_TRUE : JNI_FALSE;
}

};
