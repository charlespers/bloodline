# Connect coding tools

Run `bloodline setup agents` as yourself. It looks for programs on PATH and existing settings files.
Review the paths and entries, then press **y** and Enter. Enter alone changes nothing.
`--plan` only shows the changes. `--yes` accepts them. `--remove` undoes this setup.
Start a new chat or restart the tool. Approve bloodline in the tool if asked.
Try “Read this page with bloodline” with a URL. Cursor CLI: `agent mcp list-tools bloodline`.

This adds the current executable with argument `mcp`, never an approval or a login.
No panel, daemon operation, project edit or client command is needed to install it.
Close settings editors first. Setup checks again after the prompt and writes one file at a time.
It keeps private backups under the bloodline state folder in `copies/agents`.
Keep these local: like the settings, they may contain private values.
Use the same home and program location to remove. Later edits to other settings stay.
If you changed the entry, remove it yourself. A skipped file doesn't block the others.
Linked files and unsupported layouts need manual setup.

Linux user settings, with default paths relative to home:

| Tool and reference | File | Section |
| --- | --- | --- |
| [Claude Code](https://code.claude.com/docs/en/mcp) | .claude.json | mcpServers |
| [Codex](https://developers.openai.com/codex/mcp/) | .codex/config.toml | mcp_servers |
| [Cursor](https://cursor.com/docs/context/mcp) | .cursor/mcp.json | mcpServers |
| [OpenCode 2](https://opencode.ai/docs/mcp-servers/) | .config/opencode/opencode.json or existing .jsonc | mcp.servers |
| [Gemini CLI](https://geminicli.com/docs/tools/mcp-server/) | .gemini/settings.json | mcpServers |
| [Antigravity](https://antigravity.google/docs/mcp/?tab=cli) | .gemini/config/mcp_config.json | mcpServers |
| [Copilot CLI](https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-config-dir-reference) and VS Code | .copilot/mcp-config.json | mcpServers |
| [VS Code Local](https://code.visualstudio.com/docs/agents/reference/mcp-configuration) | existing .config/Code/User/mcp.json | servers |
| [Grok CLI](https://docs.grok.com/build/features/mcp-servers) | .grok/config.toml | mcp_servers |
| [Kimi](https://moonshotai.github.io/kimi-code/en/customization/mcp) | .kimi-code/mcp.json or older .kimi/mcp.json | mcpServers |
| [Mistral Vibe](https://docs.mistral.ai/vibe/code/cli/mcp-servers) | .vibe/config.toml | mcp_servers array |
| [Amp](https://ampcode.com/docs/customize/mcp) | .config/amp/settings.json | amp.mcpServers |
| [Zed](https://zed.dev/docs/ai/mcp) | .config/zed/settings.json | context_servers |
| [Windsurf](https://docs.devin.ai/windsurf/plugins/cascade/mcp) | .config/devin/mcp_config.json or older .codeium/windsurf/mcp_config.json | mcpServers |
| [Goose](https://goose-docs.ai/docs/getting-started/using-extensions/) | .config/goose/config.yaml | extensions |
| [Crush](https://github.com/charmbracelet/crush/blob/main/docs/configuration/index.md) | .config/crush/crush.json | mcp |
| [T3 Code](https://github.com/pingdotgg/t3code/blob/main/docs/user/tools.md) | .t3/userdata/settings.json | mcpServers |

## Which conversation?

An explicit `BLOODLINE_THREAD` wins. Otherwise the MCP call's `_meta.threadId` wins over inherited IDs.
Use one of these only for a single conversation. Don't set a fixed thread for a whole editor.
[Grok](https://docs.grok.com/build/features/hooks) can supply `GROK_SESSION_ID`.
Cursor supplies `CURSOR_CONVERSATION_ID` in agent shells. Its [hooks](https://docs.grok.com/build/agents-window/hooks)
have a conversation ID, but there is no reliable join from a hook to an anonymous stdio call.
If available, use `bloodline run` from that shell for steps that must stay in the same conversation.
With no ID the browser belongs to the connection. Multiple chats on one connection could share it.
Don't use a saved login on a shared connection. Reconnecting without an ID starts another session.

## What the agent sees

Review the short guidance with the server entries. The [shared skill](https://zed.dev/docs/ai/skills)
is `~/.agents/skills/bloodline/SKILL.md`. [Claude](https://code.claude.com/docs/en/skills),
[Copilot](https://docs.github.com/en/copilot/how-tos/copilot-cli/customize-copilot/add-skills) and
[Antigravity](https://antigravity.google/docs/customization-discovery/?tab=cli) get the same skill
under `~/.claude`, `~/.copilot` and `~/.gemini/config` respectively. T3 uses its providers' skills.
Codex can show only skill names, so setup appends a short rule to `~/.codex/AGENTS.md`
(or an existing `AGENTS.override.md`). A project or policy can override these instructions.
