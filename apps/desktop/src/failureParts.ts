// The parts of a session's failure the core types since SSH-236, as texts of the interface's
// language: what failed at a hop, the route, a hop's connection, a password of the route, and a
// before-connect tool's program and arguments. Every value stays as it came; `detail` is what a
// server, the SSH library, the system or another program said, shown as given.
import type {
  ArgumentProblemItem,
  CertificateFailureItem,
  ChannelAskedItem,
  ChannelStepItem,
  ConnectFailureItem,
  FailedHopItem,
  HopCommandItem,
  HopFailureItem,
  HostLineFailureItem,
  KeyFailureItem,
  KeychainFailureItem,
  ProgramHowItem,
  ProgramMissingItem,
  RouteFailureItem,
  SecretFailureItem,
  SecretWhoseItem,
} from "./bindings";
import type { StateText } from "./sessionState.ts";

const F = "session.failure";

/** A text of no values. */
function bare(key: string): StateText {
  return { key, values: {} };
}

/** A value shown as it came, as an item of a list. */
function given(detail: string): StateText {
  return { key: "errors.asGiven", values: { detail } };
}

/** A hop, counted from 1, and its host. */
export function hopValues(hop: FailedHopItem): Record<string, string> {
  return { hop: String(hop.number), host: hop.host };
}

export function keyFailureText(problem: KeyFailureItem): StateText {
  const key = `${F}.key.${problem.kind}`;
  switch (problem.kind) {
    case "unreadable":
      return { key, values: { path: problem.path, detail: problem.detail } };
    case "unsupportedCipher":
      return { key, values: { path: problem.path, cipher: problem.cipher } };
    case "wrongPassphrase":
      return { key, values: { path: problem.path, asked: String(problem.asked) } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function certificateText(problem: CertificateFailureItem): StateText {
  const key = `${F}.certificate.${problem.kind}`;
  switch (problem.kind) {
    case "notHostCertificate":
    case "notValidYet":
    case "expired":
    case "badSignature":
    case "criticalOptions":
    case "noPrincipals":
      return bare(key);
    case "notForHost":
      return { key, values: { host: problem.host }, lists: { principals: problem.principals.map(given) } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function hostLineText(problem: HostLineFailureItem): StateText {
  const key = `${F}.hostLine.${problem.kind}`;
  switch (problem.kind) {
    case "invalidEntry":
    case "invalidKey":
    case "invalidHashedHost":
    case "unknownMarker":
      return bare(key);
    case "certificate":
      return { key, values: {}, lists: { problem: [certificateText(problem.problem)] } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function askedText(asked: ChannelAskedItem): StateText {
  const key = `${F}.asked.${asked.kind}`;
  switch (asked.kind) {
    case "terminal":
    case "agentForwarding":
    case "x11Forwarding":
    case "shell":
    case "command":
      return bare(key);
    case "variable":
    case "subsystem":
      return { key, values: { name: asked.name } };
    default: {
      const unknown: never = asked;
      return unknown;
    }
  }
}

function stepText(step: ChannelStepItem): StateText {
  const key = `${F}.step.${step.kind}`;
  switch (step.kind) {
    case "openSession":
    case "remoteForward":
    case "resize":
    case "send":
    case "sendEnd":
      return bare(key);
    case "ask":
      return { key, values: {}, lists: { request: [askedText(step.request)] } };
    default: {
      const unknown: never = step;
      return unknown;
    }
  }
}

/** What failed at a hop that was reached, without the hop. */
export function hopFailureText(problem: HopFailureItem): StateText {
  const key = `${F}.hopProblem.${problem.kind}`;
  switch (problem.kind) {
    case "said":
    case "agentSigning":
    case "serverClosed":
      return { key, values: { detail: problem.detail } };
    case "key":
      return { key, values: {}, lists: { problem: [keyFailureText(problem.problem)] } };
    case "certificateUnreadable":
      return { key, values: { path: problem.path, detail: problem.detail } };
    case "certificateNotForKey":
      return { key, values: { certificate: problem.certificate, key: problem.key } };
    case "knownHostsUnreadable":
    case "fingerprintNotStored":
      return { key, values: { file: problem.file, detail: problem.detail } };
    case "knownHostsLine":
      return {
        key,
        values: { file: problem.file, line: String(problem.line) },
        lists: { problem: [hostLineText(problem.problem)] },
      };
    case "channel":
      return { key, values: { detail: problem.detail }, lists: { step: [stepText(problem.step)] } };
    case "refused":
      return { key, values: {}, lists: { request: [askedText(problem.request)] } };
    case "channelClosed":
    case "connectionEnded":
      return bare(key);
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why a route could not be opened or used. */
export function routeFailureText(problem: RouteFailureItem): StateText {
  const key = `${F}.routeProblem.${problem.kind}`;
  switch (problem.kind) {
    case "noHops":
    case "connectionNeedsHop":
    case "noSession":
    case "noX11Cookie":
    case "closed":
    case "closedWhileOpening":
    case "knockThroughProxy":
    case "knockBeforeCommand":
    case "commandBehindProxy":
    case "commandNotFirst":
      return bare(key);
    case "down":
      return { key, values: hopValues(problem.hop), lists: { problem: [hopFailureText(problem.problem)] } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function hopCommandText(problem: HopCommandItem): StateText {
  const key = `${F}.hopCommand.${problem.kind}`;
  switch (problem.kind) {
    case "quoteNotClosed":
    case "empty":
      return bare(key);
    case "hostIsOption":
      return { key, values: { host: problem.host } };
    case "notLaunched":
    case "notTied":
      return { key, values: { program: problem.program, detail: problem.detail } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why a hop could not be connected to, without the hop. */
export function connectFailureText(problem: ConnectFailureItem): StateText {
  const key = `${F}.connectProblem.${problem.kind}`;
  switch (problem.kind) {
    case "said":
      return { key, values: { detail: problem.detail } };
    case "noCommonAlgorithm": {
      const lists = {
        algorithm: [bare(`${F}.algorithm.${problem.algorithm}`)],
        server: problem.server.map(given),
        ours: problem.ours.map(given),
      };
      if (problem.switch === null || problem.switch === undefined) return { key, values: {}, lists };
      return {
        key: `${key}Legacy.${problem.switch}`,
        values: {},
        lists: { ...lists, legacy: problem.legacy.map(given) },
      };
    }
    case "command":
      return { key, values: {}, lists: { problem: [hopCommandText(problem.problem)] } };
    case "commandSaid":
      return { key, values: { said: problem.said }, lists: { problem: [connectFailureText(problem.problem)] } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function whoseText(whose: SecretWhoseItem): StateText {
  switch (whose.kind) {
    case "hop":
      return { key: `${F}.whose.hop`, values: { hop: String(whose.number), host: whose.host } };
    case "proxy":
      return { key: `${F}.whose.proxy`, values: { host: whose.host } };
    default: {
      const unknown: never = whose;
      return unknown;
    }
  }
}

function keychainText(problem: KeychainFailureItem): StateText {
  const key = `${F}.keychain.${problem.kind}`;
  switch (problem.kind) {
    case "unavailable":
      return bare(key);
    case "failed":
      return { key, values: { entry: problem.entry, detail: problem.detail } };
    case "notKept":
      return { key, values: { entry: problem.entry } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function howText(how: ProgramHowItem): StateText {
  const key = `${F}.programHow.${how.kind}`;
  switch (how.kind) {
    case "notRun":
      return { key, values: { program: how.program, detail: how.detail } };
    case "exited":
      return { key, values: { program: how.program, status: how.status } };
    case "timedOut":
    case "partlyStopped":
      return { key, values: { program: how.program, seconds: String(how.seconds) } };
    case "notText":
      return { key, values: { program: how.program } };
    case "noPassword":
      return bare(key);
    default: {
      const unknown: never = how;
      return unknown;
    }
  }
}

/** Why a password of the route was not read: whose, and why. */
export function secretFailureText(problem: SecretFailureItem): StateText {
  const key = `${F}.secret.${problem.kind}`;
  switch (problem.kind) {
    case "keychain":
      return { key, values: {}, lists: { whose: [whoseText(problem.whose)], problem: [keychainText(problem.problem)] } };
    case "env":
      return { key, values: { variable: problem.variable }, lists: { whose: [whoseText(problem.whose)] } };
    case "program": {
      const lists = {
        whose: [whoseText(problem.whose)],
        program: [bare(`${F}.secretProgram.${problem.program}`)],
        how: [howText(problem.how)],
      };
      return problem.output === null || problem.output === undefined
        ? { key, values: {}, lists }
        : { key: `${key}Said`, values: { output: problem.output }, lists };
    }
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

export function programMissingText(missing: ProgramMissingItem): StateText {
  switch (missing.kind) {
    case "noFile":
    case "notOnPath":
      return { key: `${F}.programMissing.${missing.kind}`, values: { program: missing.program } };
    default: {
      const unknown: never = missing;
      return unknown;
    }
  }
}

export function argumentProblemText(problem: ArgumentProblemItem): StateText {
  const key = `${F}.argument.${problem.kind}`;
  switch (problem.kind) {
    case "braceNotClosed":
    case "becomesOption":
      return { key, values: { argument: problem.argument } };
    case "notAPlaceholder":
    case "controlCharacter":
      return { key, values: { name: problem.name } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}
