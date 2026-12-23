// NanoDock for OpenCode: surfaces OpenCode permission requests and questions in NanoIsland
// with full-duplex reply back into OpenCode. Adapted from ReUI (`MIT OR Apache-2.0`).
// nanodock-plugin: 1

const BRIDGE = "__NANODOCK_BRIDGE__";

const waiting = new Map();

function spawnBridge(payload, wait) {
  const proc = Bun.spawn([BRIDGE, "opencode"], {
    stdin: "pipe",
    stdout: wait ? "pipe" : "ignore",
    stderr: "ignore",
  });
  proc.stdin.write(JSON.stringify(payload));
  proc.stdin.end();
  return proc;
}

function sendFireAndForget(payload) {
  try {
    spawnBridge(payload, false);
  } catch {}
}

async function askIsland(id, payload) {
  try {
    const proc = spawnBridge(payload, true);
    waiting.set(id, proc);
    const out = await new Response(proc.stdout).text();
    if (waiting.get(id) !== proc) return null;
    waiting.delete(id);
    return out.trim() ? JSON.parse(out) : null;
  } catch {
    waiting.delete(id);
    return null;
  }
}

function settledInTerminal(id) {
  const proc = waiting.get(id);
  if (!proc) return;
  waiting.delete(id);
  try {
    proc.kill();
  } catch {}
}

function permissionReply(answer) {
  const d = answer?.hookSpecificOutput?.decision;
  if (d?.behavior === "allow") {
    return { reply: d.updatedPermissions?.length ? "always" : "once" };
  }
  if (d?.behavior === "deny") {
    return {
      reply: "reject",
      message: typeof d.message === "string" ? d.message : undefined,
    };
  }
  return null;
}

function questionAnswers(answer) {
  const a = answer?.hookSpecificOutput?.answers;
  return Array.isArray(a) &&
    a.every((q) => Array.isArray(q) && q.every((s) => typeof s === "string"))
    ? a
    : null;
}

function permissionInput(p) {
  const meta = p.metadata ?? {};
  const patterns = Array.isArray(p.patterns) ? p.patterns.join("\n") : "";
  return {
    ...meta,
    command: meta.command ?? patterns,
    filePath: meta.filePath ?? meta.filepath,
  };
}

export const NanoDockPlugin = async ({ client, directory, serverUrl }) => {
  const at = (sessionID, event, extra = {}) => ({
    session_id: sessionID,
    cwd: directory,
    hook_event_name: event,
    ...extra,
  });

  const http = typeof client?._client?.post === "function" ? client._client : null;
  const server =
    !http && serverUrl && String(serverUrl) !== "http://localhost:4096/"
      ? String(serverUrl)
      : null;

  async function post(url, path, body) {
    try {
      if (http) {
        return await http.post({
          url,
          path,
          body,
          headers: { "Content-Type": "application/json" },
        });
      }
      if (server) {
        const route = Object.entries(path).reduce(
          (u, [k, v]) => u.replace(`{${k}}`, encodeURIComponent(v)),
          url,
        );
        return await fetch(new URL(route, server), {
          method: "POST",
          headers: {
            "Content-Type": "application/json",
            "x-opencode-directory": encodeURIComponent(directory),
          },
          body: JSON.stringify(body),
        });
      }
    } catch {}
    return null;
  }

  async function onPermission(p) {
    const answer = await askIsland(
      p.id,
      at(p.sessionID, "PermissionRequest", {
        tool_name: p.permission,
        tool_input: permissionInput(p),
        ...(p.always?.length
          ? { permission_suggestions: [{ type: "opencode", patterns: p.always }] }
          : {}),
      }),
    );
    const reply = permissionReply(answer);
    if (!reply) return;
    try {
      if (reply.message && (http || server)) {
        const res = await post("/permission/{requestID}/reply", { requestID: p.id }, reply);
        if (res && !res.error && res.ok !== false) return;
      }
      await client.postSessionIdPermissionsPermissionId({
        path: { id: p.sessionID, permissionID: p.id },
        body: { response: reply.reply },
      });
    } catch {}
  }

  async function onQuestion(p) {
    const answerable = !!(http || server);
    const payload = at(p.sessionID, "Question", {
      request_id: p.id,
      questions: p.questions ?? [],
      answerable,
    });
    if (!answerable) return sendFireAndForget(payload);
    const answers = questionAnswers(await askIsland(p.id, payload));
    if (answers) {
      await post("/question/{requestID}/reply", { requestID: p.id }, { answers });
    }
  }

  return {
    "chat.message": async (input, output) => {
      const prompt = (output?.parts ?? [])
        .filter((p) => p.type === "text" && !p.synthetic)
        .map((p) => p.text)
        .join("\n");
      if (prompt) sendFireAndForget(at(input.sessionID, "UserPromptSubmit", { prompt }));
    },
    "tool.execute.before": async (input, output) => {
      sendFireAndForget(
        at(input.sessionID, "PreToolUse", {
          tool_name: input.tool,
          tool_input: output?.args ?? {},
          tool_use_id: input.callID,
        }),
      );
    },
    "tool.execute.after": async (input) => {
      sendFireAndForget(
        at(input.sessionID, "PostToolUse", {
          tool_name: input.tool,
          tool_use_id: input.callID,
        }),
      );
    },
    event: async ({ event }) => {
      const p = event?.properties ?? {};
      switch (event?.type) {
        case "permission.asked":
          void onPermission(p);
          break;
        case "question.asked":
          void onQuestion(p);
          break;
        case "permission.replied":
        case "question.replied":
        case "question.rejected":
          settledInTerminal(p.requestID);
          break;
        case "session.idle":
          sendFireAndForget(at(p.sessionID, "Stop"));
          break;
        case "session.error":
          sendFireAndForget(
            at(p.sessionID, "StopFailure", {
              error: p.error?.data?.message ?? p.error?.name ?? "",
            }),
          );
          break;
        case "session.deleted":
          sendFireAndForget(at(p.info?.id ?? p.sessionID, "SessionEnd"));
          break;
      }
    },
  };
};
