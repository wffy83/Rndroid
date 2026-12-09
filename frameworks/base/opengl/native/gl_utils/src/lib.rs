// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0
// AOSP source reference: frameworks/base/opengl/java/android/opengl/GLUtils.java
// Copyright (C) 2006 The Android Open Source Project

//! android.opengl.GLUtils' original EGL error text helper. Same Framework
//! owner for native platform consumers; no GL engine, cache or APP copy.

/// Original GLUtils.getEGLErrorString, including signed-int hex fallback.
pub fn egl_error_string(error:i32)->String{
    match error{
        0x3000=>"EGL_SUCCESS",0x3001=>"EGL_NOT_INITIALIZED",0x3002=>"EGL_BAD_ACCESS",
        0x3003=>"EGL_BAD_ALLOC",0x3004=>"EGL_BAD_ATTRIBUTE",0x3005=>"EGL_BAD_CONFIG",
        0x3006=>"EGL_BAD_CONTEXT",0x3007=>"EGL_BAD_CURRENT_SURFACE",0x3008=>"EGL_BAD_DISPLAY",
        0x3009=>"EGL_BAD_MATCH",0x300a=>"EGL_BAD_NATIVE_PIXMAP",0x300b=>"EGL_BAD_NATIVE_WINDOW",
        0x300c=>"EGL_BAD_PARAMETER",0x300d=>"EGL_BAD_SURFACE",0x300e=>"EGL_CONTEXT_LOST",
        _=>return format!("0x{error:x}"),
    }.to_owned()
}
