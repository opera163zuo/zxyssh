---
name: zxyssh
description: Use the zxySSH SSH service through its MCP endpoint for site listing, persistent terminal sessions, and server-managed sudo; pair an Agent with a one-time code, and administer the service with the native CLI.
---

# zxySSH

Connect to the zxySSH MCP endpoint over HTTP. Do not use Node.js, `gateway.mjs`, browser automation, raw `ssh`/`scp`, or credential extraction.

The service runs on a Linux host and owns the SSH connections. Credentials, private keys, passphrases, and sudo passwords stay on that host: an Agent sees terminal input and output, nothing else.

Resolve the native executable in this order: `zxyssh` from `PATH`, then `$HOME/.local/bin/zxyssh`. The executable administers the service; it no longer opens SSH sessions itself. If neither path exists, tell the user which lookup failed instead of substituting another client, because that bypasses the saved site configuration and the session model.

## Pair an Agent

An operator mints a single-use six-digit code, either in the desktop app (Settings → **Agent access and pairing**) or on the host:

```bash
zxyssh mcp pair-code
```

A correct code pairs immediately; nothing else is asked for:

```text
POST /pair {"name":"<agent name>","code":"<six digits>"}
     -> 200 {"token":"..."}
```

**Never ask the operator to type a pairing code or a bearer token into the chat, and never accept one that way.** Both are credentials; a transcript is a log like any other.

An Agent that cannot take a code through its own chat log opens the pairing itself and waits for a human:

```bash
zxyssh mcp pair --name <agent name> --no-code
```

That posts `POST /pair/request {"name"}`, which creates nothing, and waits for an operator to approve it — in the desktop under Settings → **Agent access and pairing**, or headless with `zxyssh mcp requests list` then `requests approve <id>`. The credential comes back to this client's own poll, so the operator never handles it. Use this only when command output is not exposed in a shared chat transcript; the CLI prints the credential once so it can be placed into the local Agent configuration.

An Agent that can only reach the HTTP endpoint does the same thing directly:

```text
POST /pair/request {"name":"Hermes"}
     -> 202 {"requestId":"...","status":"awaiting_consent","pollPath":"/pair/status"}
POST /pair/status {"requestId":"..."}
     -> 200 {"status":"awaiting_consent"}  (keep polling)
     -> 200 {"status":"delivered","agentId":"...","name":"Hermes","token":"vsh_…","tokenType":"Bearer"}
```

Write that token into the Agent's own configuration as it arrives; do not repeat it back into the conversation. `awaiting_consent` means a human has not decided yet — keep polling, do not re-request. An unanswered request expires after 900 seconds having issued nothing, `refused` means stop, and a second poll of the same `requestId` returns no credential.

`zxyssh mcp pair --name <name>` is the reference client for the code path: it reads the code from stdin, so the code never lands in arguments or shell history, and it prints the credential once. When run on the service host, it discovers the live listener address from zxySSH's local service status file; pass `--endpoint <url>` to pair from another machine or override that address.

A client that offers a `clientPublicKey` on either door gets the credential sealed to that key instead of in the clear:

```text
POST /pair {"name":"...","code":"...","clientPublicKey":"<base64url X25519>"}
     -> 202 {"requestId":"...","status":"awaiting_approval","pollPath":"/pair/status"}
POST /pair/status {"requestId":"..."}
     -> 200 {"status":"delivered","agentId":"...","name":"...","serverPublicKey":"...","sealedToken":"...","tokenType":"Bearer-sealed"}
```

The `202` and the `awaiting_approval` name are the sealed-delivery handshake, not a queue: the service seals the credential the moment the code is spent, and the first poll takes it away. The agreement is an ephemeral X25519 pair, so a listener on the same segment cannot read the token, and it is handed out exactly once. A keyless client still receives its credential in the clear.

The code expires after 300 seconds, five wrong guesses spend it, and a sealed request nobody polls expires after 900 seconds. Keep tokens out of prompts, logs, and files. `zxyssh mcp agents` lists paired Agents; `revoke`, `rename`, and `rotate` change credentials, and a revoked or rotated token stops working on the next request.

The listener defaults to `127.0.0.1:8765`. Reaching it over a LAN requires `ZXYSSH_MCP_BIND=<address>:<port>` with `ZXYSSH_MCP_ALLOW_LAN=true`, a concrete address, and at least one already-paired Agent; the service publishes what it bound to in `$XDG_DATA_HOME/zxyssh/mcp-lan-status.json`, which the desktop shows. This transport is plain HTTP for a trusted internal network: sealing protects the credential when a key is offered, while the pairing code itself still crosses the wire in the clear.

## Use the MCP tools

JSON-RPC 2.0 over `POST /mcp` with `Authorization: Bearer <token>`. `initialize`, `notifications/initialized`, `ping`, `tools/list`, and `tools/call` are supported; `/health` stays unauthenticated.

Paired Agents get exactly these tools:

| Tool | Arguments | Result |
| --- | --- | --- |
| `server_list` | none | Saved sites as `{id, name}` pairs |
| `session_create` | `server_name` (required) | A new session the Agent owns |
| `session_send_input` | `session_id`, `data`, optional `keys`, `append_enter` | Bytes delivered to that PTY |
| `session_sudo` | `session_id`, `command` | Output of any non-interactive command run as root when the site has a saved sudo password |
| `session_read` | `session_id`, optional `max_bytes` (up to 65536) | Trailing terminal output |
| `session_resize` | `session_id`, `cols`, `rows` | Updated PTY size |
| `session_kill` | `session_id` | That session terminated |
| `sftp_ls` | `session_id`, optional `path`, `show_hidden` | Remote directory listing |
| `sftp_read` | `session_id`, `path`, optional `max_bytes` (default 1 MiB) | Remote text file content |
| `sftp_write` | `session_id`, `path`, `content` | Text written on the target host |
| `sftp_put_bytes` | `session_id`, `path`, `data_base64`, `sha256`, optional `mode` | Bytes written on the target, verified by read-back |
| `sftp_get_bytes` | `session_id`, `path`, optional `offset`, `length` | Base64 of a byte range, with its SHA-256 and the file size |

Call `tools/list` instead of reciting this table when a live schema is needed; the schema is authoritative. Every SFTP tool is bound to a session this Agent created, so another Agent's session is refused. Any other tool name, including arbitrary `exec`, remote `rg`, site CRUD, and `sftp_upload` / `sftp_download` / directory transfer, is not offered to a paired Agent and is rejected when requested: those transfer tools read and write paths on the **service host's own disk**, so handing them to a remote Agent would expose host files such as private keys. To move a file's contents, use text with `sftp_read` / `sftp_write`, or bytes with `sftp_get_bytes` / `sftp_put_bytes`. The byte tools carry base64 inside the request and check it against a SHA-256 you declare; `sftp_put_bytes` writes a temporary file and renames only after the target's copy hashes correctly, so a mismatch leaves the real path untouched. They never name a path on the service host.

## Workflow

1. `server_list`, then choose a site by the name the person configured. Never guess a host, port, or username.
2. `session_create` with `server_name`. Each paired Agent receives its own new session; reusing another Agent's session is refused.
3. `session_send_input` to type, `session_read` to observe. Read again rather than assuming a command finished: input being accepted only proves bytes were sent.
4. Answer an interactive prompt with literal text or a named key from `keys` (`enter`, `tab`, `escape`, `backspace`, `ctrl-c`, `ctrl-d`, `ctrl-z`, `up`, `down`, `left`, `right`). Use `ctrl-c` to interrupt instead of opening a second connection.
5. `session_kill` when finished. Batch termination is not available to an Agent.

Host-key trust is checked by the service before authentication, including the real destination behind a jump host. An unexpected or changed fingerprint fails the connection; do not retry it into an approval. If a site needs trust established without a desktop, an operator runs `zxyssh mcp hostkey probe <server>` and then trusts the shown key.

## Privileged commands

`session_sudo` runs any non-interactive command as root when a person has saved a sudo password for that site. Saving the password grants every paired Agent that can access the site unrestricted sudo there; the service decrypts and injects the password over SSH, and the Agent never receives or supplies it.

- Use `session_sudo` for privileged commands; the ordinary terminal input tool does not perform this server-managed password injection.
- A missing credential or an interactive password change is refused rather than escalated.
- Never ask for the sudo password, and never put any secret in `data`. Passwords and keys are not commands to log.

## Human and Agent collaboration

The desktop shows Agent operations in its activity history, and an Agent session appears as its own tab without stealing the person's active tab. Shared interactive input and independent inspection are both visible; a person's terminal remains theirs.

Before anything destructive, read the current state first, then state what will change. Overwrites, recursive transfers, and service restarts need the person's explicit approval. Do not claim success from a submission alone; report the site, session, exit status, and relevant output.

## Plugin references

`references/` documents the built-in plugin actions that ship with the repository. They describe remote inspection capabilities, and they grant nothing: no permission, no installation, no elevation, no confirmation. These actions are not exposed to a paired Agent in this version, so do not guess an action name or parameter in order to reach them.

| Built-in plugin | Reference |
| --- | --- |
| Server performance | [server-performance](references/server-performance.md) |
| Docker containers | [docker-containers](references/docker-containers.md) |
| Kubernetes pods | [kubernetes-pods](references/kubernetes-pods.md) |
| Database inspector | [database-inspector](references/database-inspector.md) |
| Redis inspector | [redis-inspector](references/redis-inspector.md) |
| Process explorer | [process-explorer](references/process-explorer.md) |
| System logs | [system-logs](references/system-logs.md) |
| Network inspector | [network-inspector](references/network-inspector.md) |
| Disk usage | [disk-usage](references/disk-usage.md) |
| Git workspace | [git-workspace](references/git-workspace.md) |
| Cron scheduler | [cron-scheduler](references/cron-scheduler.md) |
| Systemd services | [systemd-services](references/systemd-services.md) |

## Operational rules

- Inspect before mutating. Read the current file, service, or directory state before editing, deleting, restarting, or overwriting.
- Keep secrets on the host. Do not request private-key text or passwords; saved site profiles already provide authentication.
- One session per Agent per task. Prefer continuing an owned session over repeatedly creating new ones.
- Treat an owned session as live work. Another person may be looking at it, so do not send input that assumes they are away.
- A connection lives only while its owning process lives. Upgrade the desktop and the service together, and save ongoing work before restarting either.
