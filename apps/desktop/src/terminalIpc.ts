// The two commands tauri-specta cannot type (`#[command(raw)]` in `src-tauri/src/sessions.rs`):
// a channel of raw bytes and a raw request body. Their wrappers are written here by hand; every
// type they use is a generated one.
import { Channel, invoke } from "@tauri-apps/api/core";
import type { CommandError, SessionStateItem } from "./bindings";
import { type Output, parseOutput } from "./terminalFeed";

/** A view of a session: its output (the batches and, once, the copy of the screen) goes to
 *  `onOutput`, its states to `onState`. */
export async function attachView(
  session: number,
  onOutput: (output: Output) => void,
  onState: (state: SessionStateItem) => void,
): Promise<{ readonly status: "ok"; readonly view: number } | { readonly status: "error"; readonly error: CommandError }> {
  const output = new Channel<ArrayBuffer | number[]>();
  output.onmessage = (message) => onOutput(parseOutput(message));
  const states = new Channel<SessionStateItem>();
  states.onmessage = onState;
  try {
    const view = await invoke<number>("attach_view", { session, output, states });
    return { status: "ok", view };
  } catch (error) {
    if (error instanceof Error) throw error;
    return { status: "error", error: error as CommandError };
  }
}

/** Bytes a terminal sent, as a raw body: the core decides whether they reach the program. */
export function terminalInput(session: number, view: number, bytes: Uint8Array): Promise<unknown> {
  return invoke("terminal_input", bytes, {
    headers: { "x-session": String(session), "x-view": String(view) },
  }).catch(() => undefined);
}
