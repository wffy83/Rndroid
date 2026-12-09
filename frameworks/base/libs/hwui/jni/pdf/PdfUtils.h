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

#ifndef PDF_UTILS_H_
#define PDF_UTILS_H_

#include "jni.h"

#include <public/fpdfview.h>
#include <public/fpdf_edit.h>
#include <public/fpdf_save.h>
#include <public/fpdf_transformpage.h>

namespace android {

struct PdfiumFunctions {
    explicit PdfiumFunctions(void* library);

    decltype(&::FPDFBitmap_CreateEx) FPDFBitmap_CreateEx;
    decltype(&::FPDFPage_Delete) FPDFPage_Delete;
    decltype(&::FPDFPage_GetCropBox) FPDFPage_GetCropBox;
    decltype(&::FPDFPage_GetMediaBox) FPDFPage_GetMediaBox;
    decltype(&::FPDFPage_SetCropBox) FPDFPage_SetCropBox;
    decltype(&::FPDFPage_SetMediaBox) FPDFPage_SetMediaBox;
    decltype(&::FPDFPage_TransFormWithClip) FPDFPage_TransFormWithClip;
    decltype(&::FPDF_CloseDocument) FPDF_CloseDocument;
    decltype(&::FPDF_ClosePage) FPDF_ClosePage;
    decltype(&::FPDF_DestroyLibrary) FPDF_DestroyLibrary;
    decltype(&::FPDF_GetLastError) FPDF_GetLastError;
    decltype(&::FPDF_GetPageCount) FPDF_GetPageCount;
    decltype(&::FPDF_GetPageHeight) FPDF_GetPageHeight;
    decltype(&::FPDF_GetPageSizeByIndex) FPDF_GetPageSizeByIndex;
    decltype(&::FPDF_InitLibrary) FPDF_InitLibrary;
    decltype(&::FPDF_LoadCustomDocument) FPDF_LoadCustomDocument;
    decltype(&::FPDF_LoadPage) FPDF_LoadPage;
    decltype(&::FPDF_RenderPageBitmapWithMatrix) FPDF_RenderPageBitmapWithMatrix;
    decltype(&::FPDF_SaveAsCopy) FPDF_SaveAsCopy;
    decltype(&::FPDF_VIEWERREF_GetPrintScaling) FPDF_VIEWERREF_GetPrintScaling;
};

const PdfiumFunctions& pdfium();

int getBlock(void* param, unsigned long position, unsigned char* outBuffer,
        unsigned long size);

jlong nativeOpen(JNIEnv* env, jclass thiz, jint fd, jlong size);
void nativeClose(JNIEnv* env, jclass thiz, jlong documentPtr);

jint nativeGetPageCount(JNIEnv* env, jclass thiz, jlong documentPtr);
jboolean nativeScaleForPrinting(JNIEnv* env, jclass thiz, jlong documentPtr);

};

#endif /* PDF_UTILS_H_ */
