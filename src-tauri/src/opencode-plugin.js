// AfterGlow's connector for opencode. AfterGlow is a desktop app on this
// computer; this tells it when a session starts working, asks for a
// permission, finishes or fails, so its light and desk pet can show it.
//
// It sends three things to http://127.0.0.1:47811/hook/opencode, which only
// listens on this computer: the session's id, what happened, and the
// folder's path. Nothing else is read or sent, and it does nothing when
// AfterGlow isn't running.
//
// Written by AfterGlow (Settings → jobs → opencode → connect); disconnect
// there takes it away. For opencode 2, and opencode 1.18.29 or newer.

const ENDPOINT = "http://127.0.0.1:47811/hook/opencode";
/** Sessions in the middle of a turn (opencode 1 says "busy" more than once) */
const working = new Set();
/** Sessions of subagents: only the session you talk to counts */
const helpers = new Set();

function tell(session, event, dir) {
  if (!session || helpers.has(session)) return;
  try {
    const body = JSON.stringify({ session_id: session, event, cwd: dir || "" });
    fetch(ENDPOINT, { method: "POST", body, signal: AbortSignal.timeout(2000) }).catch(() => {});
  } catch {}
}

/** opencode 2: what happened is in event.data */
function heard2(event, dir) {
  const d = event?.data ?? {};
  const s = d.sessionID ?? d.info?.id;
  switch (event?.type) {
    case "session.created":
      if (d.parentID ?? d.info?.parentID) helpers.add(s);
      break;
    case "session.execution.started":
      tell(s, "start", dir);
      break;
    case "permission.asked":
      tell(s, "needs", dir);
      break;
    case "permission.replied":
      tell(s, "going", dir);
      break;
    case "session.execution.succeeded":
      tell(s, "done", dir);
      break;
    case "session.execution.failed":
      tell(s, "failed", dir);
      break;
    case "session.execution.interrupted":
      tell(s, "end", dir);
      break;
    case "session.deleted":
      tell(s, "end", dir);
      helpers.delete(s);
      break;
  }
}

/** opencode 1: what happened is in event.properties */
function heard1(event, dir) {
  const p = event?.properties ?? {};
  const s = p.sessionID ?? p.info?.id;
  switch (event?.type) {
    case "session.created":
      if (p.info?.parentID) helpers.add(s);
      break;
    case "session.status":
      if (p.status?.type === "busy" && !working.has(s)) {
        working.add(s);
        tell(s, "start", dir);
      }
      break;
    case "session.idle":
      if (working.delete(s)) tell(s, "done", dir);
      break;
    case "session.error":
      // (a turn you stopped yourself is no failure: it's just over)
      if (s && working.delete(s)) tell(s, p.error?.name === "MessageAbortedError" ? "end" : "failed", dir);
      break;
    case "permission.asked":
      tell(s, "needs", dir);
      break;
    case "permission.replied":
      tell(s, "going", dir);
      break;
    case "session.deleted":
      working.delete(s);
      tell(s, "end", dir);
      helpers.delete(s);
      break;
  }
}

export default {
  id: "afterglow",
  // opencode 2
  async setup(ctx) {
    const dir = ctx?.location?.directory;
    const stop = new AbortController();
    const types = ["session.created", "session.execution.started", "session.execution.succeeded", "session.execution.failed", "session.execution.interrupted", "permission.asked", "permission.replied", "session.deleted"];
    (async () => {
      try {
        for await (const event of ctx.event.subscribe({ types, signal: stop.signal })) {
          try {
            heard2(event, dir);
          } catch {}
        }
      } catch {}
    })();
    return () => stop.abort();
  },
  // opencode 1
  async server(input) {
    const dir = input?.directory;
    return {
      event: async ({ event }) => {
        try {
          heard1(event, dir);
        } catch {}
      },
    };
  },
};
