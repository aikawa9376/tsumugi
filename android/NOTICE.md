# Third-party material in the Android app

## Agent icons

`app/src/main/res/drawable/ic_agent_*.xml` draw the marks of the agents the
app lists, as Android vector drawables. Their paths are copied from
[Orca](https://github.com/stablyai/orca) (MIT, Copyright (c) 2026 Lovecast
Inc.), which draws the same marks:

| Icon | Source in Orca |
| --- | --- |
| `ic_agent_claude` | `mobile/src/components/icons/AgentIcons.tsx`, `ClaudeIcon` |
| `ic_agent_codex` | `mobile/src/components/icons/AgentIcons.tsx`, `OpenAIIcon` |
| `ic_agent_opencode` | `src/renderer/src/components/agent/icons/agent-icon-glyphs.tsx`, `OpenCodeIcon` (from opencode.ai/favicon.svg) |
| `ic_agent_pi` | `src/renderer/src/components/agent/icons/agent-icon-glyphs.tsx`, `PiIcon` (from pi.dev/favicon.svg) |

Orca's MIT licence covers its own code. The marks are trademarks of Anthropic,
OpenAI, the OpenCode project and the Pi project, and are used here only to name
the agent a session runs. Cursor CLI and Antigravity are drawn by Orca as
raster favicons, which cannot be vector drawables, so the app shows their
initial instead, as it does for any agent without an icon.

The Orca licence text:

```
MIT License

Copyright (c) 2026 Lovecast Inc.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
