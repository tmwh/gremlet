// The Gremlet permission gate for one oh-my-pi run (architecture section 3.8). The adapter writes
// this file into the run's directory at every launch and loads it with `-e`; oh-my-pi runs with
// `--approval-mode yolo`, so this hook is the only place a tool call is asked about.
//
// oh-my-pi runs subagents in the lead's process and loads this module once, so every session,
// the lead's and each subagent's, asks through the lead's RPC channel: a `select` whose title is
// the request as JSON. The worker answers "allow", or "deny:" and the text the agent reads.
// Anything else, no channel, or an error blocks the call.
//
// The run's credential is for one provider, which the gate announces with its version. oh-my-pi
// holds a login per provider and could move to a model of another one (a subagent's model, a
// task's model override, a fallback); before every provider request the gate compares the
// request's model with that provider, and on a mismatch reports a refusal and aborts the run
// before the request is sent.

const GATE = __GREMLET_GATE__;
const KEY = "gremlet-gate";
const REFUSAL_KEY = "gremlet-gate-refusal";

let channel = null;

const block = (reason) => ({ block: true, reason });

export default function (pi) {
  pi.on("session_start", async (_event, ctx) => {
    if (channel || !ctx.hasUI) return;
    channel = ctx.ui;
    channel.setStatus(KEY, JSON.stringify(GATE));
  });

  pi.on("before_provider_request", async (_event, ctx) => {
    const model = ctx.model;
    if (model?.provider === GATE.provider) return undefined;
    const refusal = {
      provider: model?.provider ?? null,
      model: model ? `${model.provider}/${model.id}` : null,
      expected: GATE.provider,
    };
    channel?.setStatus(REFUSAL_KEY, JSON.stringify(refusal));
    ctx.abort();
    throw new Error(
      `The Gremlet permission gate refused a request to ${refusal.provider}: this run's credential is for ${GATE.provider}.`,
    );
  });

  pi.on("tool_call", async (event, ctx) => {
    try {
      if (!channel) return block("The Gremlet permission gate has no channel to the worker.");
      const request = {
        gremlet_gate: GATE.gate,
        tool: event.toolName,
        tool_call_id: event.toolCallId,
        input: event.input ?? null,
        session: ctx.sessionManager?.getSessionFile?.() ?? null,
      };
      const answer = await channel.select(JSON.stringify(request), ["allow", "deny"], {
        signal: ctx.signal,
      });
      if (answer === "allow") return undefined;
      if (typeof answer === "string" && answer.startsWith("deny:")) return block(answer.slice(5));
      return block("The Gremlet permission gate received no answer.");
    } catch (error) {
      return block(`The Gremlet permission gate failed: ${error}`);
    }
  });
}
