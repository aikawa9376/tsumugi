package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.Prompt
import io.github.aikawa9376.tsumugi.core.SessionEntry

/**
 * A listed session, which `parent` names by its id and `parentName` by what the list shows of it.
 * A task's leader has the session that holds its reports as `parent` and its requester's name as `requestedBy`.
 */
internal fun testSession(
    id: String,
    state: String = "working",
    prompt: Prompt = Prompt.Message,
    wait: ULong? = null,
    parent: SessionEntry? = null,
    name: String = id,
    requestedBy: String? = null,
    code: String? = null,
    cwd: String = "",
    profile: String = "",
    model: String? = null,
    bot: String? = null,
    agent: String = "Claude Code",
    agentKey: String = "claude",
    workspace: String = "test",
    offersReadiness: Boolean = true,
) = SessionEntry(
    session = id,
    name = name,
    workspace = workspace,
    agent = agent,
    agentKey = agentKey,
    state = state,
    workingSinceMs = null,
    autoNudgeNotice = null,
    canAutoNudge = false,
    autoNudge = null,
    wait = wait,
    prompt = prompt,
    lastUser = null,
    lastAgent = null,
    parent = parent?.session,
    parentName = parent?.name,
    requestedBy = requestedBy,
    code = code,
    cwd = cwd,
    offersReadiness = offersReadiness,
    profile = profile,
    model = model,
    effort = null,
    bot = bot,
    homeChat = null,
    projectId = null,
    projectName = null,
    projectArchived = false,
)
