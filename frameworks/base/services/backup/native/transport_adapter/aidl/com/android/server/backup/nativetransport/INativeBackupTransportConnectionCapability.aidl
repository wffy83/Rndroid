// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

package com.android.server.backup.nativetransport;

/**
 * Opaque adapter-issued Binder capability for exactly one live TransportConnection lease.
 *
 * A transport must authorize a stateful request by this Binder identity together with the carrier
 * generation. A generation number alone is never authority, and a terminal carrier must not
 * create a new endpoint-side connection state.
 */
interface INativeBackupTransportConnectionCapability {}
