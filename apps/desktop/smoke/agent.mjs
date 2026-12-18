// An agent, for the smoke test and the guide's pictures (SSH-276): `spelaionssh mcp` started as
// an MCP client starts it, over standard input and output, proposing connections.
import { spawn } from "node:child_process";

/** `spelaionssh mcp` (`cli`) as an MCP client starts it, with `env` (the person's folder its
 *  `SPELAION_USER_DIR`): it says who it is (`client`, by default `smoke-agent 1`), then proposes
 *  each batch of connections, one call after the other's answer, and returns each call's result. */
export async function proposeAsAnAgent({ cli, env, client = { name: "smoke-agent", version: "1" } }, batches) {
  const child = spawn(cli, ["mcp"], { env, stdio: ["pipe", "pipe", "inherit"] });
  const answers = new Map();
  let buffer = "";
  let wake = () => {};
  child.stdout.setEncoding("utf8");
  child.stdout.on("data", (chunk) => {
    buffer += chunk;
    for (let at = buffer.indexOf("\n"); at >= 0; at = buffer.indexOf("\n")) {
      const line = buffer.slice(0, at).trim();
      buffer = buffer.slice(at + 1);
      if (line === "") continue;
      const message = JSON.parse(line);
      if (message.id !== undefined) answers.set(message.id, message);
      wake();
    }
  });
  const exited = new Promise((done) => child.on("exit", done));
  const send = (message) => child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);
  const answer = async (id) => {
    const until = Date.now() + 30_000;
    while (!answers.has(id)) {
      if (Date.now() > until) throw new Error(`spelaionssh mcp did not answer call ${id}`);
      await new Promise((done) => {
        wake = done;
        setTimeout(done, 200);
      });
    }
    const message = answers.get(id);
    if (message.error) throw new Error(`spelaionssh mcp refused call ${id}: ${JSON.stringify(message.error)}`);
    return message.result;
  };
  try {
    send({ id: 1, method: "initialize", params: { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: client } });
    await answer(1);
    send({ method: "notifications/initialized" });
    const results = [];
    for (const [n, connections] of batches.entries()) {
      send({ id: n + 2, method: "tools/call", params: { name: "propose_connections", arguments: { connections } } });
      const result = await answer(n + 2);
      const text = result.content.map((part) => part.text ?? "").join("");
      if (result.isError) throw new Error(`the proposal was refused: ${text}`);
      results.push(JSON.parse(text));
    }
    return results;
  } finally {
    child.stdin.end();
    await Promise.race([exited, new Promise((done) => setTimeout(done, 5000))]);
    child.kill();
  }
}
