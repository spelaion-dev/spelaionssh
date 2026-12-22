// The questions a session asks this window while it connects (SSH-22, ADR-007), and what each
// dialog says. The core decides what is asked and which answer fits; the page only shows the
// question it was given and sends back what the person chose. Nothing here holds a secret: a
// secret is read from its field when the person answers and goes straight to the command.
import type { PromptEvent, PromptItem, QuestionItem } from "./bindings";

/** The questions waiting in this window, oldest first. The first one is on screen. */
export type PromptQueue = readonly PromptItem[];

export const NO_PROMPTS: PromptQueue = [];

/** The queue after an event of the core: a new question goes last; a withdrawn one leaves. */
export function withEvent(queue: PromptQueue, event: PromptEvent): PromptQueue {
  switch (event.event) {
    case "asked":
      return queue.some((prompt) => prompt.id === event.prompt.id) ? queue : [...queue, event.prompt];
    case "withdrawn":
      return withoutPrompt(queue, event.id);
    default: {
      const unknown: never = event;
      return unknown;
    }
  }
}

/** The queue once the person answered `id`, or it was withdrawn. */
export function withoutPrompt(queue: PromptQueue, id: number): PromptQueue {
  return queue.filter((prompt) => prompt.id !== id);
}

/** The questions a page that started again finds waiting, added to what it already shows. */
export function withPending(queue: PromptQueue, pending: readonly PromptItem[]): PromptQueue {
  const known = new Set(queue.map((prompt) => prompt.id));
  return [...queue, ...pending.filter((prompt) => !known.has(prompt.id))].sort((a, b) => a.id - b.id);
}

/**
 * Keeps a window on the questions the core asks it: every one it hears, and those already waiting
 * (a page that starts again still owes the core its answers), read once `listen` has registered,
 * since a question asked before that was told to nobody here. One withdrawn while that answer was
 * on its way is not put back by it.
 *
 * `read` gives `null` when the core refuses. `listen` resolves to what stops it. Returns what
 * stops following.
 */
export function followPrompts(
  listen: (heard: (event: PromptEvent) => void) => Promise<() => void>,
  read: () => Promise<readonly PromptItem[] | null>,
  update: (next: (queue: PromptQueue) => PromptQueue) => void,
): () => void {
  let live = true;
  const withdrawn = new Set<number>();
  const listening = listen((event) => {
    if (!live) return;
    if (event.event === "withdrawn") withdrawn.add(event.id);
    update((queue) => withEvent(queue, event));
  });
  void listening.then(async () => {
    if (!live) return;
    const pending = await read();
    if (live && pending !== null) update((queue) => withPending(queue, pending.filter((prompt) => !withdrawn.has(prompt.id))));
  });
  return () => {
    live = false;
    void listening.then((stop) => stop());
  };
}

/** A translation key and its values, in the `shell` namespace. */
export type Text = { readonly key: string; readonly values: Readonly<Record<string, string>> };

/** What a dialog takes: a yes (an unknown key, a second connection, a team folder's tool to run
 *  before connecting) or a secret, typed with or without showing it. */
export type Takes = { readonly kind: "accept" } | { readonly kind: "secret"; readonly shown: boolean };

/** Everything a question's dialog says. `detail` is shown as code (a fingerprint, a key file);
 *  `serverText` is what the server wrote, shown as it is. */
export type PromptTexts = {
  readonly title: Text;
  readonly body: Text;
  readonly detail: Text | null;
  readonly serverText: string | null;
  readonly field: Text | null;
  readonly retry: Text | null;
  readonly action: Text;
  readonly takes: Takes;
  /** A key's passphrase may keep the key unlocked until the app closes (checked by default):
   *  the label of that choice, or `null` where it is not offered. */
  readonly keep: Text | null;
  /** A key's passphrase may also be remembered in the system keychain (unticked; SSH-163):
   *  the label of that choice, or `null` where there is no keychain or it is not offered. */
  readonly remember: Text | null;
};

function text(key: string, values: Record<string, string> = {}): Text {
  return { key: `prompts.${key}`, values };
}

/** Hops are counted from 1 for the person (docs/ui-guidelines.md, "Errors"). */
function hop(index: number): string {
  return String(index + 1);
}

export function promptTexts(connection: string, question: QuestionItem): PromptTexts {
  switch (question.kind) {
    case "unknownHost":
      return {
        title: text("unknownHost.title"),
        body: text("unknownHost.body", {
          connection,
          host: question.host,
          port: String(question.port),
          hop: hop(question.hop),
        }),
        // A post-quantum hybrid key says so beside its type (ADR-029); the core decides which.
        detail: text(question.postQuantum ? "unknownHost.fingerprintPostQuantum" : "unknownHost.fingerprint", {
          algorithm: question.algorithm,
          fingerprint: question.fingerprint,
        }),
        serverText: null,
        field: null,
        retry: null,
        action: text("unknownHost.accept"),
        takes: { kind: "accept" },
        keep: null,
        remember: null,
      };
    case "keyPassphrase":
      return {
        title: text("keyPassphrase.title"),
        body: text("keyPassphrase.body", { connection, hop: hop(question.hop) }),
        detail: text("keyPassphrase.file", { file: question.keyFile }),
        serverText: null,
        field: text("keyPassphrase.field"),
        retry: question.retry ? text("keyPassphrase.retry") : null,
        action: text("keyPassphrase.unlock"),
        takes: { kind: "secret", shown: false },
        keep: question.canKeep ? text("keyPassphrase.keep") : null,
        remember: question.canKeep && question.canRemember ? text("keyPassphrase.remember") : null,
      };
    case "password":
      return {
        title: text("password.title"),
        body: text("password.body", { connection, user: question.user, host: question.host, hop: hop(question.hop) }),
        detail: null,
        serverText: null,
        field: text("password.field"),
        retry: null,
        action: text("password.logIn"),
        takes: { kind: "secret", shown: false },
        keep: null,
        remember: question.canRemember ? text("password.remember") : null,
      };
    case "proxyPassword":
      return {
        title: text("proxyPassword.title"),
        body: text("proxyPassword.body", { connection, user: question.user, host: question.host }),
        detail: null,
        serverText: null,
        field: text("password.field"),
        retry: null,
        action: text("proxyPassword.connect"),
        takes: { kind: "secret", shown: false },
        keep: null,
        remember: null,
      };
    case "challenge": {
      const written = [question.instructions, question.prompt].filter((part) => part.trim() !== "").join("\n");
      return {
        title: text("challenge.title"),
        body: text("challenge.body", { connection, host: question.host, hop: hop(question.hop) }),
        detail: null,
        serverText: written === "" ? null : written,
        field: text("challenge.field"),
        retry: null,
        action: text("challenge.answer"),
        takes: { kind: "secret", shown: question.echo },
        keep: null,
        remember: null,
      };
    }
    case "anotherConnection":
      return {
        title: text("anotherConnection.title"),
        body: text("anotherConnection.body", {
          connection,
          user: question.user,
          host: question.host,
          port: String(question.port),
          limit: String(question.limit),
        }),
        detail: null,
        serverText: null,
        field: null,
        retry: null,
        action: text("anotherConnection.open"),
        takes: { kind: "accept" },
        keep: null,
        remember: null,
      };
    case "toolBeforeConnecting":
      return {
        title: text("toolBeforeConnecting.title", { tool: question.tool }),
        body: text("toolBeforeConnecting.body", { connection, tool: question.tool, folder: question.folder }),
        detail: text("toolBeforeConnecting.program", { program: question.program }),
        serverText: null,
        field: null,
        retry: null,
        action: text("toolBeforeConnecting.allow"),
        takes: { kind: "accept" },
        keep: null,
        remember: null,
      };
    default: {
      const unknown: never = question;
      return unknown;
    }
  }
}
