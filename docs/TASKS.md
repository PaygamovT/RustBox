# Tasks and notes, shared with your AI agent

Add the **Tasks** and **Agent note** widgets to a page in the editor.

- Tap a row to tick it. Ticking every subtask ticks the task.
- Tap **+** to add a task (further lines become subtasks).
- Long press to edit; save an empty text to delete.
- Swipe up or down to scroll.

The list lives on the PC (`tasks.json` in the data directory) and can also be edited in the
browser at <http://127.0.0.1:8765/tasks>.

On a new day finished tasks leave the list, unfinished ones stay and daily ones come back
unticked. A daily task is made on the PC page or by the agent.

## MCP

`rustbox-agent mcp` is an MCP server on stdin/stdout. It talks to the running agent on the same
computer. Tools: `list_tasks`, `add_task`, `complete_task`, `update_task`, `delete_task`,
`set_note`.

Claude Code:

```
claude mcp add --scope user rustbox -- /path/to/rustbox-agent mcp
```

Codex:

```
codex mcp add rustbox -- /path/to/rustbox-agent mcp
```

Claude Desktop (`claude_desktop_config.json`):

```json
{ "mcpServers": { "rustbox": { "command": "/path/to/rustbox-agent", "args": ["mcp"] } } }
```

## MCP over HTTP (claude.ai, phone app)

For an AI app that is not on this computer. The agent then serves `POST /mcp` on
`127.0.0.1:8768` (`--mcp-port`): tasks and the note only, every request with a key.

1. Make the key and restart the agent: `rustbox-agent mcp-key`
2. Publish **only port 8768** through an HTTPS tunnel. Never publish the other ports: the editor
   port has no password and controls the computer. With Cloudflare Tunnel:

   ```
   cloudflared tunnel login
   cloudflared tunnel create rustbox
   cloudflared tunnel route dns rustbox mcp.example.com
   cloudflared tunnel run --url http://127.0.0.1:8768 rustbox
   ```

3. In Claude add a custom connector with the URL `https://mcp.example.com/mcp` and the request
   header `Authorization: Bearer <key>`.

To change the key delete `mcp-key.txt` in the data directory, run `mcp-key` again and restart.
