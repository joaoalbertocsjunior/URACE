# URACE Integration Guide

How to wire an external agent (Claude app, CI bot, dashboard) to URACE via the MCP bridge.

---

## 1. MCP bridge setup

### Enable and configure

The `mcp` Cargo feature is enabled by default. Configure the bind address and port in `~/.urace/config.yaml` (or JSON):

```yaml
mcp:
  enabled: true
  port: 7399
  bind_addr: "127.0.0.1"
```

Or via CLI:

```sh
urace config set mcp.enabled true
urace config set mcp.port 7399
```

### Start the daemon

```sh
urace run --safe
```

The MCP server starts on `http://127.0.0.1:7399` and accepts JSON-RPC 2.0 requests on the standard MCP endpoints (`tools/list`, `tools/call`).

### Verify

```sh
curl -s http://127.0.0.1:7399/health
# → {"status":"ok"}
```

---

## 2. Authority delegation — granting `financial_operations` to an external agent

URACE's §62z invariant requires explicit delegation before any financial operation (UCR spend, work-task posting, settlement). Without delegation, `post_work_task` calls return `DENIED`.

### How scopes map to tools

See [MCP_TOOLS.md](MCP_TOOLS.md) for the full table. The key delegation for autonomous agents is `financial_operations`:

```yaml
# ~/.urace/config.yaml
authority:
  autonomy: Full
  delegations:
    - scope: financial_operations
      grantee: "external-agent"
      expires_at: "2027-01-01T00:00:00Z"
```

Without `financial_operations` delegation:
- `post_work_task` → `DENIED`
- `execute_task`, `github_create_pr` → allowed under `Full` autonomy

### Outcomes

| Outcome | Meaning |
|---------|---------|
| `AUTONOMOUSLY_AUTHORIZED` | Proceed — authority confirmed |
| `DENIED` | Blocked — delegation missing or scope not covered |
| `REQUIRES_AUTHORITATIVE_DECISION` | Human confirmation needed |
| `UNRESOLVED` | Treat as `DENIED` |

---

## 3. Claude API integration example

Python snippet calling `post_work_task` and `execute_task` via the URACE MCP bridge:

```python
import anthropic
import httpx

URACE_MCP = "http://127.0.0.1:7399"

def call_urace_tool(name: str, arguments: dict) -> dict:
    resp = httpx.post(
        f"{URACE_MCP}/",
        json={
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": {"name": name, "arguments": arguments},
        },
        timeout=10,
    )
    resp.raise_for_status()
    return resp.json().get("result", {})

# List available tools
tools_resp = httpx.get(f"{URACE_MCP}/tools/list").json()
urace_tools = tools_resp.get("tools", [])

client = anthropic.Anthropic()

# Use Claude to decide what work to post
response = client.messages.create(
    model="claude-sonnet-4-6",
    max_tokens=1024,
    tools=urace_tools,  # pass URACE tools to Claude
    messages=[{"role": "user", "content": "Post a task to improve test coverage."}],
)

# Execute any tool calls Claude decides to make
for block in response.content:
    if block.type == "tool_use":
        result = call_urace_tool(block.name, block.input)
        print(f"Tool {block.name} result: {result}")
```

### Delegation prerequisite

Before running the snippet, ensure `financial_operations` delegation is configured (see section 2). Without it, `post_work_task` will return `{"outcome": "DENIED"}` and the task will not be posted.

### Error handling

```python
result = call_urace_tool("post_work_task", {"task_id": "t-001"})
if result.get("outcome") == "DENIED":
    print("Authority denied — check financial_operations delegation in config")
elif result.get("outcome") == "AUTONOMOUSLY_AUTHORIZED":
    print(f"Task posted: {result}")
```
