// Why a connection, a network profile, a cluster entry, the tools, a scheme or a snippet is not
// one the files can hold, in the interface's language (SSH-236, SSH-250): the configuration's typed problems, every
// value as it came. A field is named as its file writes it; `detail` is the TOML reader's or
// writer's words.
import type {
  BeforeProblemItem,
  ClusterProblemItem,
  ConnectionProblemItem,
  InvalidClusterItem,
  InvalidConnectionItem,
  InvalidProfileItem,
  ProfileProblemItem,
  ProfileTextItem,
  RouteProblemItem,
  SchemeProblemItem,
  SecretReferenceProblemItem,
  ServerProblemItem,
  SnippetProblemItem,
  ToolArgumentItem,
  ToolsProblemItem,
  TunnelProblemItem,
  VariableErrorItem,
  VariableLabelItem,
  VariableProblemItem,
  WebPathProblemItem,
} from "./bindings";
import { problemSaid } from "./problems.ts";
import type { StateText } from "./sessionState.ts";

const I = "errors.invalid";

function bare(key: string): StateText {
  return { key, values: {} };
}

function given(detail: string): StateText {
  return { key: "errors.asGiven", values: { detail } };
}

/** `text`, followed by the folder file its value came from when it came from one. */
function fromFile(text: StateText, from: string | null | undefined): StateText {
  return from === null || from === undefined ? text : { key: `${I}.from`, values: { from }, lists: { text: [text] } };
}

function secretReferenceText(problem: SecretReferenceProblemItem): StateText {
  return bare(`${I}.secretReference.${problem}`);
}

function webPathText(problem: WebPathProblemItem): StateText {
  const key = `${I}.webPath.${problem.kind}`;
  switch (problem.kind) {
    case "noLeadingSlash":
      return { key, values: { path: problem.path } };
    case "tooLong":
      return { key, values: { max: String(problem.max) } };
    case "character":
      return { key, values: { path: problem.path, character: problem.character } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function tunnelText(problem: TunnelProblemItem): StateText {
  const key = `${I}.tunnel.${problem.kind}`;
  switch (problem.kind) {
    case "several":
      return { key, values: { name: problem.name }, lists: { folders: problem.folders.map(given) } };
    case "notFound":
    case "notInRepository":
    case "untrusted":
    case "changed":
      return { key, values: { name: problem.name, folder: problem.folder } };
    case "doesNotLoad":
      return { key, values: {}, lists: { problem: [problemSaid(problem.problem)] } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why a network profile is not a route a server can use. */
export function routeProblemText(problem: RouteProblemItem): StateText {
  const key = `${I}.route.${problem.kind}`;
  switch (problem.kind) {
    case "programBeforeInTeamFolder":
    case "programBeforeForTeamServer":
    case "programBeforeElsewhere":
      return { key, values: { program: problem.program } };
    case "programBeforeReplaced":
      return { key, values: {}, lists: { problem: [beforeProblemText(problem.problem)] } };
    case "ssm":
    case "kubernetes":
      return bare(key);
    case "proxyPassword":
      return { key, values: {}, lists: { problem: [secretReferenceText(problem.problem)] } };
    case "hopNoHost":
    case "hopNoUser":
    case "hopPortZero":
    case "hopNoAuth":
    case "hopCommandInTeamFolder":
    case "hopCommandNotFirst":
      return { key, values: { hop: String(problem.hop) } };
    case "hopPassword":
      return { key, values: { hop: String(problem.hop) }, lists: { problem: [secretReferenceText(problem.problem)] } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function serverProblemText(problem: ServerProblemItem): StateText {
  const key = `${I}.server.${problem.kind}`;
  switch (problem.kind) {
    case "localInTeamFolder":
    case "notALocalShell":
    case "sessionNotForTelnet":
    case "filesNotForTelnet":
    case "containerNotForTelnet":
    case "forwardsNotForTelnet":
    case "programEmpty":
    case "programControlCharacter":
    case "argsWithoutProgram":
    case "argControlCharacter":
    case "startDirectoryEmpty":
    case "noUser":
    case "noAuth":
    case "containerNameAndLabel":
    case "containerNoNameNorLabel":
    case "severalToolsOpen":
    case "knockPortZero":
    case "knockThroughProxy":
    case "knockByCommand":
    case "connectTimeoutZero":
      return bare(key);
    case "envNotAType":
      return { key, values: { id: problem.id } };
    case "envTypesDoNotLoad":
    case "envTypesDoNotLoadYet":
      return { key, values: { label: problem.label }, lists: { problem: [problemSaid(problem.problem)] } };
    case "envUnknown":
      return { key, values: { label: problem.label, id: problem.id }, lists: { known: problem.known.map(given) } };
    case "empty":
    case "zero":
    case "noHomeFolder":
    case "notForTelnet":
    case "notForLocal":
      return { key, values: { field: problem.field } };
    case "sectionNotForLocal":
      return { key: `${key}.${problem.section}`, values: {} };
    case "loginCommandEmpty":
    case "loginCommandControlCharacter":
    case "forwardNeedsTarget":
    case "dynamicForwardTarget":
      return { key, values: { number: String(problem.number) } };
    case "password":
      return { key, values: {}, lists: { problem: [secretReferenceText(problem.problem)] } };
    case "containerName":
    case "toolName":
    case "toolListedTwice":
    case "toolPortZero":
      return { key, values: { name: problem.name } };
    case "containerLabel":
      return { key, values: { label: problem.label } };
    case "toolPath":
      return { key, values: { name: problem.name }, lists: { problem: [webPathText(problem.problem)] } };
    case "knockPause":
      return { key, values: { max: String(problem.max) } };
    case "tunnel":
      return tunnelText(problem.problem);
    case "route":
      return { key, values: { file: problem.file }, lists: { problem: [routeProblemText(problem.problem)] } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function connectionProblemText(problem: ConnectionProblemItem): StateText {
  return fromFile(serverProblemText(problem.problem), problem.from);
}

function profileTextText(text: ProfileTextItem): StateText {
  const key = `${I}.profileText.${text.kind}`;
  switch (text.kind) {
    case "beforeArg":
      return { key, values: { number: String(text.number) } };
    case "beforeProgram":
    case "proxyHost":
    case "proxyUser":
      return bare(key);
    case "hopHost":
    case "hopUser":
    case "hopIdentityFile":
      return { key, values: { hop: String(text.hop) } };
    default: {
      const unknown: never = text;
      return unknown;
    }
  }
}

function labelText(label: VariableLabelItem): StateText {
  switch (label.kind) {
    case "server":
      return given(label.field);
    case "profile":
      return { key: `${I}.variableLabel.profile`, values: { name: label.name }, lists: { text: [profileTextText(label.text)] } };
    case "cluster":
      return given(label.key);
    default: {
      const unknown: never = label;
      return unknown;
    }
  }
}

function variableErrorText(error: VariableErrorItem): StateText {
  const key = `${I}.variableError.${error.kind}`;
  switch (error.kind) {
    case "unclosed":
      return bare(key);
    case "notAVariable":
    case "invalidName":
      return { key, values: { inside: error.inside } };
    default: {
      const unknown: never = error;
      return unknown;
    }
  }
}

function variableProblemText(problem: VariableProblemItem): StateText {
  const key = `${I}.variable.${problem.kind}`;
  const label = labelText(problem.label);
  switch (problem.kind) {
    case "malformed":
      return fromFile({ key, values: {}, lists: { label: [label], error: [variableErrorText(problem.error)] } }, problem.from);
    case "userFileDoesNotLoad":
      return fromFile(
        { key, values: { name: problem.name }, lists: { label: [label], problem: [problemSaid(problem.problem)] } },
        problem.from,
      );
    case "notInEnvironment":
      return fromFile({ key, values: { name: problem.name }, lists: { label: [label] } }, problem.from);
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why the files do not make a usable connection. */
export function invalidConnectionText(invalid: InvalidConnectionItem): StateText {
  const key = `${I}.connection.${invalid.kind}`;
  switch (invalid.kind) {
    case "doesNotLoad":
    case "folderDoesNotLoad":
      return { key, values: {}, lists: { problem: [problemSaid(invalid.problem)] } };
    case "variables":
      return { key, values: { file: invalid.file }, lists: { problems: invalid.problems.map(variableProblemText) } };
    case "problems":
      return { key, values: { file: invalid.file }, lists: { problems: invalid.problems.map(connectionProblemText) } };
    case "programNotAFile":
    case "programNotOnPath":
      return { key, values: { program: invalid.program } };
    default: {
      const unknown: never = invalid;
      return unknown;
    }
  }
}

/** An id's problem, as the caller words it (`idProblemSaid`, which other texts share). */
type IdSaid = (problem: Extract<ClusterProblemItem, { kind: "serverId" }>["reason"]) => StateText;

/** What of a cluster entry's file cannot be used, every value as the file wrote it. */
function clusterProblemText(problem: ClusterProblemItem, id: IdSaid): StateText {
  const key = `${I}.cluster.${problem.kind}`;
  switch (problem.kind) {
    case "context":
      return { key, values: { context: problem.context } };
    case "namespace":
      return { key, values: { namespace: problem.namespace } };
    case "selectorAndWorkload":
    case "selectorEmpty":
      return bare(key);
    case "selectorKey":
      return { key, values: { label: problem.label } };
    case "selectorValue":
      return { key, values: { label: problem.label, value: problem.value } };
    case "workloadName":
      return { key, values: { name: problem.name } };
    case "serverId":
      return { key, values: { id: problem.id }, lists: { problem: [id(problem.reason)] } };
    case "noSuchServer":
      return { key: `${key}.${problem.team ? "team" : "personal"}`, values: { id: problem.id } };
    case "envUnknown":
      return { key, values: { label: problem.label, id: problem.id }, lists: { known: problem.known.map(given) } };
    case "envTypesDoNotLoad":
      return { key, values: { label: problem.label }, lists: { problem: [problemSaid(problem.problem)] } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why a cluster entry's file does not make a usable entry (SSH-250); `id` words an id's
 *  problem. */
export function invalidClusterText(invalid: InvalidClusterItem, id: IdSaid): StateText {
  const key = `${I}.clusterEntry.${invalid.kind}`;
  switch (invalid.kind) {
    case "doesNotLoad":
      return { key, values: {}, lists: { problem: [problemSaid(invalid.problem)] } };
    case "variables":
      return { key, values: { file: invalid.file }, lists: { problems: invalid.problems.map(variableProblemText) } };
    case "problems":
      return {
        key,
        values: { file: invalid.file },
        lists: { problems: invalid.problems.map((problem) => clusterProblemText(problem, id)) },
      };
    default: {
      const unknown: never = invalid;
      return unknown;
    }
  }
}

/** Why a network profile does not make a route. */
export function invalidProfileText(invalid: InvalidProfileItem): StateText {
  const key = `${I}.profile.${invalid.kind}`;
  switch (invalid.kind) {
    case "doesNotLoad":
      return { key, values: {}, lists: { problem: [problemSaid(invalid.problem)] } };
    case "variables":
      return { key, values: { file: invalid.file }, lists: { problems: invalid.problems.map(variableProblemText) } };
    case "route":
      return { key, values: { file: invalid.file }, lists: { problems: invalid.problems.map(routeProblemText) } };
    default: {
      const unknown: never = invalid;
      return unknown;
    }
  }
}

/** Why a profile's `[before]` is not one its file can hold. */
function beforeProblemText(problem: BeforeProblemItem): StateText {
  const key = `${I}.beforeProblem.${problem.kind}`;
  switch (problem.kind) {
    case "noProgram":
    case "spacesAround":
    case "relative":
      return bare(key);
    case "tooManyArguments":
    case "timeout":
      return { key, values: { max: String(problem.max) } };
    case "tooLong":
      return {
        key,
        values: { max: String(problem.max) },
        lists: { text: [bare(`${I}.beforeText.${problem.text}`)] },
      };
    case "hiddenCharacters":
    case "otherVariable":
      return { key, values: {}, lists: { text: [bare(`${I}.beforeText.${problem.text}`)] } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why a network profile is not one its file can hold. */
export function profileProblemText(problem: ProfileProblemItem): StateText {
  const key = `${I}.profileProblem.${problem.kind}`;
  switch (problem.kind) {
    case "before":
      return beforeProblemText(problem.problem);
    case "kubernetesWithOthers":
    case "kubernetesSshSettings":
    case "kubernetesResource":
    case "noWay":
    case "ssmAndProxy":
    case "commandAndSsm":
    case "ssmNoTarget":
    case "proxyNoHost":
    case "proxyPort":
    case "proxyPasswordWithoutUser":
    case "socks4Password":
    case "commandAndProxy":
      return bare(key);
    case "empty":
    case "hiddenCharacters":
      return { key, values: {}, lists: { value: [bare(`${I}.profileValue.${problem.value}`)] } };
    case "keepaliveInterval":
    case "keepaliveCount":
    case "connectTimeout":
      return { key, values: { max: String(problem.max) } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function toolArgumentText(problem: ToolArgumentItem): StateText {
  const key = `${I}.toolArgument.${problem.kind}`;
  switch (problem.kind) {
    case "unclosed":
      return { key, values: { argument: problem.argument } };
    case "secret":
    case "notAPlaceholder":
      return { key, values: { name: problem.name } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why the person's tools are not a list their file can hold. */
export function toolsProblemText(problem: ToolsProblemItem): StateText {
  const key = `${I}.tools.${problem.kind}`;
  switch (problem.kind) {
    case "toolName":
    case "noProgram":
    case "programControlCharacter":
    case "definedTwice":
      return { key, values: { name: problem.name } };
    case "argument":
      return { key, values: { name: problem.name }, lists: { problem: [toolArgumentText(problem.problem)] } };
    case "timeLimit":
      return { key, values: { name: problem.name, max: String(problem.max) } };
    case "wouldNotReadBack":
      return { key, values: { detail: problem.detail } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why a color scheme is not one its file can hold. */
export function schemeProblemText(problem: SchemeProblemItem): StateText {
  const key = `${I}.scheme.${problem.kind}`;
  switch (problem.kind) {
    case "nameEmpty":
      return bare(key);
    case "notAColor":
      return { key, values: { field: problem.field, color: problem.color } };
    case "wouldNotWrite":
      return { key, values: { detail: problem.detail } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why a snippet is not one the app takes; `shortcut` and `id` word a shortcut's and an id's
 *  problems, which other texts share. */
export function snippetProblemText(
  problem: SnippetProblemItem,
  shortcut: (problem: Extract<SnippetProblemItem, { kind: "keys" }>["problem"]) => StateText,
  id: (problem: Extract<SnippetProblemItem, { kind: "invalidId" }>["problem"]) => StateText,
): StateText {
  const key = `${I}.snippet.${problem.kind}`;
  switch (problem.kind) {
    case "lineEmpty":
    case "lineControlCharacter":
    case "lineUnclosed":
    case "keysEmpty":
      return bare(key);
    case "lineNotAVariable":
      return { key, values: { name: problem.name } };
    case "keys":
      return { key, values: {}, lists: { problem: [shortcut(problem.problem)] } };
    case "invalidId":
      return { key, values: { id: problem.id }, lists: { problem: [id(problem.problem)] } };
    case "wouldNotWrite":
      return { key, values: { detail: problem.detail } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}
