// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.app.nativeactivitythread;

/** @hide Original ApplicationInfo constructor declarations, independent of Java class loading. */
parcelable NativeApplicationClassInfo {
    @nullable String className;
    String[] processNames;
    String[] processClassNames;
    @nullable String componentFactory;
}
