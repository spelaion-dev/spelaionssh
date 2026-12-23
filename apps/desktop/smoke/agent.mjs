// An agent, for the smoke test and the guide's pictures (SSH-276, SSH-217): `spelaionssh mcp`
// started as an MCP client starts it, over standard input and output, calling its tools.
import { spawn } from "node:child_process";

/** `spelaionssh mcp` (`cli`) as an MCP client starts it, with `env` (the person's folder its
 *  `SPELAION_USER_DIR`), once it said who it is (`client`, by default `smoke-agent 1`). `call`
 *  sends a tool call and gives its result when it comes (`timeout` ms at most), so a test can
 *  act in the app while a call waits; `close` ends the client's input and the program. */
export async function startAgent({ cli, env, client = { name: "smoke-agent", version: "1" } }) {
  const child = spawn(cli, ["mcp"], { env, stdio: ["pipe", "pipe", "inherit"], windowsHide: true });
  const answers = new Map();
  let buffer = "";
  const wakers = new Set();
  child.stdout.setEncoding("utf8");
  child.stdout.on("data", (chunk) => {
    buffer += chunk;
    for (let at = buffer.indexOf("\n"); at >= 0; at = buffer.indexOf("\n")) {
      const line = buffer.slice(0, at).trim();
      buffer = buffer.slice(at + 1);
      if (line === "") continue;
      const message = JSON.parse(line);
      if (message.id !== undefined) answers.set(message.id, message);
      for (const wake of wakers) wake();
    }
  });
  const exited = new Promise((done) => child.on("exit", done));
  const send = (message) => child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);
  const answer = async (id, timeout) => {
    const until = Date.now() + timeout;
    while (!answers.has(id)) {
      if (Date.now() > until) throw new Error(`spelaionssh mcp did not answer call ${id}`);
      await new Promise((done) => {
        wakers.add(done);
        setTimeout(done, 200);
      }).finally(() => wakers.clear());
    }
    const message = answers.get(id);
    if (message.error) throw new Error(`spelaionssh mcp refused call ${id}: ${JSON.stringify(message.error)}`);
    return message.result;
  };
  let next = 1;
  const close = async () => {
    child.stdin.end();
    await Promise.race([exited, new Promise((done) => setTimeout(done, 5000))]);
    child.kill();
  };
  try {
    const id = next++;
    send({ id, method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: client } });
    await answer(id, 30_000);
    send({ method: "notifications/initialized" });
  } catch (error) {
    await close();
    throw error;
  }
  return {
    /** The tool's result: `{ text, isError }`, its text parts joined. */
    call: async (name, args, timeout = 30_000) => {
      const id = next++;
      send({ id, method: "tools/call", params: { name, arguments: args } });
      const result = await answer(id, timeout);
      return { text: result.content.map((part) => part.text ?? "").join(""), isError: result.isError === true };
    },
    close,
  };
}

/** Proposes each batch of connections as an agent, one call after the other's answer, and
 *  returns each call's result. */
export async function proposeAsAnAgent(options, batches) {
  const agent = await startAgent(options);
  try {
    const results = [];
    for (const connections of batches) {
      const { text, isError } = await agent.call("propose_connections", { connections });
      if (isError) throw new Error(`the proposal was refused: ${text}`);
      results.push(JSON.parse(text));
    }
    return results;
  } finally {
    await agent.close();
  }
}
