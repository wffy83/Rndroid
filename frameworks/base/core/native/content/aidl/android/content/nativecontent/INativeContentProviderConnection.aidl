// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package android.content.nativecontent;

/**
 * Opaque AMS-created ContentProviderConnection. The Stub rejects Binder identities it did not
 * issue; this marker is never interchangeable with a caller-owned external token.
 */
interface INativeContentProviderConnection {}
