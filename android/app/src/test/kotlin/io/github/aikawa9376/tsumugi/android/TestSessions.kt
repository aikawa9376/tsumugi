package io.github.aikawa9376.tsumugi.android

import io.github.aikawa9376.tsumugi.core.Prompt
import io.github.aikawa9376.tsumugi.core.SessionEntry

/** A listed session, which `parent` names by its id and `parentName` by what the list shows of it. */
internal fun testSession(
    id: String,
    state: String = "working",
    prompt: Prompt = Prompt.Message,
    wait: ULong? = null,
    parent: SessionEntry? = null,
    name: String = id,
) = SessionEntry(
    session = id,
    name = name,
    workspace = "test",
    agent = "Claude Code",
    agentKey = "claude",
    state = state,
    wait = wait,
    prompt = prompt,
    lastUser = null,
    lastAgent = null,
    parent = parent?.session,
    parentName = parent?.name,
)
