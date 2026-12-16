package io.github.aikawa9376.tsumugi.android

/*
 * What the Settings pages that manage the work machine (Skills, MCP servers) share. Each page asks the work
 * host through the phone's core, which holds every verdict; the pieces here only keep a page honest about
 * whether it may ask at all and about what a change came to.
 */

/**
 * Why a managing page offers nothing and sends nothing, or null when it may. [unsupported] is what the core
 * said of a work host that does not advertise the page's protocol version.
 */
internal fun manageUnavailable(machineName: String, connected: Boolean, unsupported: String?): String? = when {
    !connected -> "Offline — reconnect to $machineName to manage this."
    unsupported != null -> unsupported
    else -> null
}

/** One line of what a change came to; a failed one is drawn as an error. */
internal data class ManageLine(val text: String, val failed: Boolean = false)

/** What the last change came to, as the page says it. */
internal sealed interface ManageNotice {
    data class Done(val lines: List<ManageLine>) : ManageNotice

    data class Failed(val why: String) : ManageNotice

    /** The change may have reached the work machine: it is never said to be done, and the list is read again. */
    data class Unknown(val why: String) : ManageNotice
}

/** Said when the connection changed while a change was on its way. */
internal const val CONNECTION_CHANGED_DURING_CHANGE: String =
    "The connection changed before the work machine confirmed it. It may have been applied; the list is read again."

/** The controllers of the managing pages, handed down to Settings as one so that a page is added in one place. */
internal class ManageActions(
    val skills: SkillsController,
    val mcp: McpController,
)
