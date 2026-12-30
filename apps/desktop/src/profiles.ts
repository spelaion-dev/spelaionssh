// The network profile editor's logic that needs no window (SSH-36, ROUTE-4): the form of a
// profile, what it saves, and the first field to change. A profile is SpelaionDB's file: the
// configuration writes it and says what is wrong with it; nothing here decides what it may say,
// only what the person typed.
import type {
  AuthMethodItem,
  BeforeFields,
  HopFields_Deserialize,
  ProfileFields_Deserialize,
  ProfileFields_Serialize,
  ProxyKindItem,
} from "./bindings";
import { type AuthStep, authStepsOf } from "./connections.ts";

export type HopForm = {
  readonly host: string;
  readonly port: string;
  readonly user: string;
  /** Every method, the ones on tried in this order. A hop needs at least one. */
  readonly auth: readonly AuthStep[];
  readonly identityFile: string;
  readonly password: string;
  /** The first hop's external command (`%h`, `%p`). */
  readonly command: string;
};

export type ProxyForm = {
  readonly kind: ProxyKindItem;
  readonly host: string;
  readonly port: string;
  readonly user: string;
  readonly password: string;
};

/** The program that runs before the route opens (ADR-046). */
export type BeforeForm = {
  readonly program: string;
  /** One argument per line. */
  readonly args: string;
  readonly timeout: string;
};

export type ProfileForm = {
  readonly name: string;
  readonly connectTimeout: string;
  readonly keepaliveInterval: string;
  readonly keepaliveCount: string;
  /** `null`: nothing runs before the route opens. */
  readonly before: BeforeForm | null;
  /** `null`: the route starts at its first hop. */
  readonly proxy: ProxyForm | null;
  readonly hops: readonly HopForm[];
};

/** A new hop: the SSH agent, as SpelaionDB's file reads a hop that says no method. */
export const NEW_HOP: HopForm = {
  host: "",
  port: "",
  user: "",
  auth: authStepsOf(["agent"]),
  identityFile: "",
  password: "",
  command: "",
};

export const NEW_PROXY: ProxyForm = { kind: "socks5", host: "", port: "", user: "", password: "" };

export const NEW_BEFORE: BeforeForm = { program: "", args: "", timeout: "" };

export const EMPTY_PROFILE: ProfileForm = {
  name: "",
  connectTimeout: "",
  keepaliveInterval: "",
  keepaliveCount: "",
  before: null,
  proxy: null,
  hops: [NEW_HOP],
};

/** The port a proxy of `kind` usually listens on. */
export function defaultProxyPort(kind: ProxyKindItem): number {
  switch (kind) {
    case "socks5":
    case "socks4":
      return 1080;
    case "http":
      return 8080;
    default: {
      const unknown: never = kind;
      return unknown;
    }
  }
}

/** Whether a proxy of `kind` takes a password: SOCKS4 has only a user id. */
export function proxyHasPassword(kind: ProxyKindItem): boolean {
  switch (kind) {
    case "socks5":
    case "http":
      return true;
    case "socks4":
      return false;
    default: {
      const unknown: never = kind;
      return unknown;
    }
  }
}

const number = (value: number | null) => (value === null ? "" : String(value));

/** Arguments as lines, and back: an empty line is an empty argument, so that a file that has one
 *  is saved as it was. The end of the last line is not a line more. */
function linesOf(args: readonly string[]): string {
  return args.join("\n") + (args.at(-1) === "" ? "\n" : "");
}
function argsOf(lines: string): string[] {
  const args = lines.split(/\r?\n/);
  if (args.at(-1) === "") args.pop();
  return args;
}

/** The form for profile `name` as its file says it. */
export function profileFormOf(name: string, fields: ProfileFields_Serialize): ProfileForm {
  return {
    name,
    connectTimeout: number(fields.connectTimeout),
    keepaliveInterval: number(fields.keepaliveInterval),
    keepaliveCount: number(fields.keepaliveCount),
    before:
      fields.before === null
        ? null
        : { program: fields.before.program, args: linesOf(fields.before.args), timeout: number(fields.before.timeout) },
    proxy:
      fields.proxy === null
        ? null
        : {
            kind: fields.proxy.kind,
            host: fields.proxy.host,
            port: String(fields.proxy.port),
            user: fields.proxy.user ?? "",
            password: fields.proxy.password ?? "",
          },
    hops: fields.hops.map((hop) => ({
      host: hop.host,
      port: number(hop.port),
      user: hop.user,
      auth: authStepsOf(hop.auth),
      identityFile: hop.identityFile ?? "",
      password: hop.password ?? "",
      command: hop.command ?? "",
    })),
  };
}

/** A field to change before saving: the profile's own, its program's, the proxy's, or one hop's
 *  (from 0). */
export type ProfileProblem =
  | { readonly field: "name" | "connectTimeout" | "keepaliveInterval" | "keepaliveCount" }
  | { readonly field: "beforeProgram" | "beforeTimeout" }
  | { readonly field: "proxyHost" | "proxyPort" }
  | { readonly field: "hops" }
  | { readonly field: "hopHost" | "hopPort" | "hopUser" | "hopAuth"; readonly hop: number };

/** A profile's name: its path under `tunnels/`, folders separated by `/`. */
const PROFILE_NAME = /^[A-Za-z0-9._-]+(\/[A-Za-z0-9._-]+)*$/;

function wholeNumber(value: string, min: number, max: number): number | null {
  const trimmed = value.trim();
  if (trimmed === "") return null;
  if (!/^\d+$/.test(trimmed)) return Number.NaN;
  const parsed = Number(trimmed);
  return parsed >= min && parsed <= max ? parsed : Number.NaN;
}

function said(value: string): string | null {
  const trimmed = value.trim();
  return trimmed === "" ? null : trimmed;
}

/** What the form saves, with its name, or the first field to change. A route needs a program to
 *  run first, a proxy or a hop; the configuration checks the rest as SpelaionDB does. */
export function profileFieldsOf(
  form: ProfileForm,
): { readonly ok: { readonly name: string; readonly fields: ProfileFields_Deserialize } } | { readonly problem: ProfileProblem } {
  const name = form.name.trim();
  if (!PROFILE_NAME.test(name) || name.split("/").some((part) => part === "." || part === "..")) {
    return { problem: { field: "name" } };
  }
  const limits = [
    ["connectTimeout", 1, 600],
    ["keepaliveInterval", 0, 86400],
    ["keepaliveCount", 0, 1000],
  ] as const;
  const numbers: Partial<Record<(typeof limits)[number][0], number | null>> = {};
  for (const [field, min, max] of limits) {
    const value = wholeNumber(form[field], min, max);
    if (Number.isNaN(value)) return { problem: { field } };
    numbers[field] = value;
  }
  let before: BeforeFields | null = null;
  if (form.before !== null) {
    if (form.before.program.trim() === "") return { problem: { field: "beforeProgram" } };
    const timeout = wholeNumber(form.before.timeout, 1, 600);
    if (Number.isNaN(timeout)) return { problem: { field: "beforeTimeout" } };
    before = { program: form.before.program.trim(), args: argsOf(form.before.args), timeout };
  }
  let proxy: ProfileFields_Deserialize["proxy"] = null;
  if (form.proxy !== null) {
    if (form.proxy.host.trim() === "") return { problem: { field: "proxyHost" } };
    const port = form.proxy.port.trim() === "" ? defaultProxyPort(form.proxy.kind) : wholeNumber(form.proxy.port, 1, 65535);
    if (port === null || Number.isNaN(port)) return { problem: { field: "proxyPort" } };
    proxy = {
      kind: form.proxy.kind,
      host: form.proxy.host.trim(),
      port,
      user: said(form.proxy.user),
      password: proxyHasPassword(form.proxy.kind) ? said(form.proxy.password) : null,
    };
  }
  if (form.before === null && form.proxy === null && form.hops.length === 0) return { problem: { field: "hops" } };
  const hops: HopFields_Deserialize[] = [];
  for (const [index, hop] of form.hops.entries()) {
    if (hop.host.trim() === "") return { problem: { field: "hopHost", hop: index } };
    const port = wholeNumber(hop.port, 1, 65535);
    if (Number.isNaN(port)) return { problem: { field: "hopPort", hop: index } };
    if (hop.user.trim() === "") return { problem: { field: "hopUser", hop: index } };
    const auth: AuthMethodItem[] = hop.auth.filter((step) => step.on).map((step) => step.method);
    if (auth.length === 0) return { problem: { field: "hopAuth", hop: index } };
    hops.push({
      host: hop.host.trim(),
      port,
      user: hop.user.trim(),
      auth,
      identityFile: said(hop.identityFile),
      password: said(hop.password),
      // Only the first hop can be reached through a command.
      command: index === 0 ? said(hop.command) : null,
    });
  }
  return {
    ok: {
      name,
      fields: {
        connectTimeout: numbers.connectTimeout ?? null,
        keepaliveInterval: numbers.keepaliveInterval ?? null,
        keepaliveCount: numbers.keepaliveCount ?? null,
        before,
        proxy,
        hops,
      },
    },
  };
}
