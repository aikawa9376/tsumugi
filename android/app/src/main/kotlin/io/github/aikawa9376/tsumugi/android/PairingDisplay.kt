package io.github.aikawa9376.tsumugi.android

/** Discovery names can be displayed; manually entered destinations cannot. */
internal fun pairingTarget(discoveredName: String?): String = discoveredName ?: "the work machine"

/** Tailcat addresses may contain a secret, including while they are being entered. */
internal fun isPrivateAddress(address: String): Boolean = address.trimStart().startsWith("tc")

internal fun pairingFailure(address: String, why: String): String =
    if (isPrivateAddress(address)) "Cannot reach the work machine through Tailcat" else why
