// Why something was not saved, deleted, opened, tested, trusted, exported or loaded, worded in
// the interface's language from the typed reason the core gives (SSH-206, SSH-236). Every value
// stays as it came; only what the system, a server or another program said (`detail`) is shown
// in its own words, inside a sentence of ours.
import type {
  AgentKindItem,
  AuthorityKeyProblemItem,
  ContainerNameProblemItem,
  DestinationRuleItem,
  EnvironmentNameItem,
  HostsProblemItem,
  IdProblemItem,
  KubeNameItem,
  KubectlMissingItem,
  PersonActionItem,
  ReasonItem,
  SettingProblemItem,
  ShortcutProblemItem,
  SnippetProblemItem,
} from "./bindings";
import { keyFailureText, programMissingText, secretFailureText } from "./failureParts.ts";
import {
  invalidClusterText,
  invalidConnectionText,
  invalidProfileText,
  profileProblemText,
  schemeProblemText,
  snippetProblemText,
  toolsProblemText,
} from "./invalid.ts";
import { importProblemText } from "./importFrom.ts";
import { problemSaid } from "./problems.ts";
import { failureText, type StateText } from "./sessionState.ts";

const R = "errors.reason";

/** A text of no values. */
function bare(key: string): StateText {
  return { key, values: {} };
}

/** Why an id cannot be a connection's, a profile's or an exported item's name, as a text. */
export function idProblemSaid(problem: IdProblemItem): StateText {
  switch (problem) {
    case "empty":
    case "emptyPart":
    case "dotName":
    case "badCharacter":
    case "spaceOrDot":
    case "reserved":
    case "underscore":
    case "hidden":
      return bare(`errors.idProblem.${problem}`);
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why a destination typed in a proposal's review cannot hold its connections (ADR-035). */
export function destinationRuleSaid(rule: DestinationRuleItem): StateText {
  switch (rule.kind) {
    case "absolute":
    case "underscore":
    case "tooDeep":
      return bare(`proposals.destinationRule.${rule.kind}`);
    case "notAFolder":
      return idProblemSaid(rule.problem);
    case "other":
      return { key: "errors.asGiven", values: { detail: rule.rule } };
    default: {
      const unknown: never = rule;
      return unknown;
    }
  }
}

function agentSaid(agent: AgentKindItem): StateText {
  switch (agent) {
    case "sshAgent":
    case "openSsh":
    case "pageant":
      return bare(`keys.agent.${agent}`);
    default: {
      const unknown: never = agent;
      return unknown;
    }
  }
}

function hostsSaid(problem: HostsProblemItem): StateText {
  switch (problem) {
    case "empty":
    case "space":
    case "notPatterns":
      return bare(`errors.hostsProblem.${problem}`);
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function authorityKeySaid(problem: AuthorityKeyProblemItem): StateText {
  switch (problem) {
    case "notAKeyLine":
    case "certificate":
    case "typeMismatch":
    case "unreadable":
      return bare(`errors.authorityKeyProblem.${problem}`);
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function containerNameSaid(problem: ContainerNameProblemItem): StateText {
  switch (problem) {
    case "empty":
    case "tooLong":
    case "firstCharacter":
    case "characters":
      return bare(`errors.containerNameProblem.${problem}`);
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

function kubeNameSaid(what: KubeNameItem): StateText {
  switch (what) {
    case "context":
    case "namespace":
    case "pod":
    case "container":
    case "port":
    case "service":
    case "label":
    case "labelValue":
    case "sentToHost":
      return bare(`errors.kubeName.${what}`);
    default: {
      const unknown: never = what;
      return unknown;
    }
  }
}

function personActionSaid(action: PersonActionItem): StateText {
  switch (action) {
    case "acceptKey":
    case "giveSecret":
    case "checkKey":
      return bare(`errors.personAction.${action}`);
    default: {
      const unknown: never = action;
      return unknown;
    }
  }
}

/** An environment type's name: a built-in type's in the interface's language, a written one as
 *  written (ADR-027). */
function environmentSaid(name: EnvironmentNameItem): StateText {
  switch (name.kind) {
    case "builtIn":
      return bare(`environmentTypes.${name.id}`);
    case "written":
      return { key: "errors.asGiven", values: { detail: name.text } };
    default: {
      const unknown: never = name;
      return unknown;
    }
  }
}

function shortcutSaid(problem: ShortcutProblemItem): StateText {
  const key = `errors.shortcutProblem.${problem.kind}`;
  switch (problem.kind) {
    case "noKey":
      return bare(key);
    case "modifiers":
    case "needsCtrlOrAlt":
      return { key, values: { keys: problem.keys } };
    case "notAKey":
      return { key, values: { key: problem.key } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why a setting cannot have the value given, as a text: the value or the part it lacks. */
export function settingProblemSaid(problem: SettingProblemItem): StateText {
  const key = `errors.settingProblem.${problem.kind}`;
  switch (problem.kind) {
    case "fontName":
    case "termType":
    case "schemeName":
    case "windowTitle":
    case "controlCharacter":
    case "argumentsWithoutProgram":
    case "logFolderNotFullPath":
    case "logFileNameSeparator":
    case "unclosedPlaceholder":
      return bare(key);
    case "interfaceSize":
    case "fontSize":
    case "scrollback":
    case "openAskAbove":
    case "keepaliveInterval":
    case "lockUnusedKeys":
      return { key, values: { found: String(problem.found) } };
    case "unknownPlaceholder":
      return { key, values: { placeholder: problem.placeholder } };
    case "x11Display":
      return { key, values: { display: problem.display } };
    case "notFullPath":
      return { key, values: { path: problem.path } };
    case "highlightRules":
      return { key, values: { max: String(problem.max) } };
    case "highlightId":
      return { key, values: { id: problem.id } };
    case "highlightText":
      return { key, values: { id: problem.id, max: String(problem.max) } };
    case "logFileNameLength":
      return { key, values: { max: String(problem.max) } };
    case "unknownLogPlaceholder":
      return {
        key,
        values: { placeholder: problem.placeholder },
        lists: { known: problem.known.map((placeholder) => ({ key: "errors.asGiven", values: { detail: placeholder } })) },
      };
    case "notCommandId":
      return { key, values: { command: problem.command } };
    case "shortcut":
      return { key, values: { command: problem.command }, lists: { why: [shortcutSaid(problem.problem)] } };
    default: {
      const unknown: never = problem;
      return unknown;
    }
  }
}

/** Why `kubectl` could not be run, as a text. */
function kubectlMissingSaid(why: KubectlMissingItem): StateText {
  const key = `${R}.kubectlWhy.${why.kind}`;
  switch (why.kind) {
    case "notAProgram":
      return { key, values: { program: why.program } };
    case "missing":
      return programMissingText(why.missing);
    case "notOnHost":
      return bare(key);
    case "didNotStart":
      return { key, values: { program: why.program, detail: why.detail } };
    default: {
      const unknown: never = why;
      return unknown;
    }
  }
}

/** Why, as a text of the interface's language: its key, its values as they came, and the parts
 *  said in their own texts. */
/** Why a snippet's line, or the runner's, is not one the app takes. */
export function snippetLineSaid(problem: SnippetProblemItem): StateText {
  return snippetProblemText(problem, shortcutSaid, idProblemSaid);
}

export function reasonSaid(reason: ReasonItem): StateText {
  const key = `${R}.${reason.kind}`;
  switch (reason.kind) {
    case "notSsh":
    case "puttyNeedsExport":
    case "secretsStopped":
    case "serverChanged":
    case "keychainUnavailable":
    case "keyPathEmpty":
    case "hostKeyNotOffered":
    case "stateStopped":
    case "routeNoHops":
    case "kubernetesForward":
    case "noPods":
    case "portForwardOnHost":
    case "updateInstalling":
    case "wrongPassphraseOrChanged":
    case "notOurs":
    case "tooLarge":
    case "passphrasesDiffer":
    case "quickEmpty":
    case "quickTelnetUser":
    case "quickNoHost":
    case "quickHost":
    case "homeFolderNotFound":
    case "programWillNotLast":
      return bare(key);
    case "clientFileNotText":
    case "clientFileNotSettings":
    case "clientServersNotATable":
    case "clientEntryNotOurs":
    case "clientFileOtherWay":
    case "clientFileChanged":
      return { key, values: { file: reason.file } };
    case "clientFileMistake":
      return { key, values: { file: reason.file, line: String(reason.line), column: String(reason.column) } };
    case "io":
    case "wouldNotReadBack":
      return { key, values: { file: reason.file, detail: reason.detail } };
    case "system":
    case "noFreeSession":
    case "kubeUnauthorized":
    case "kubeForbidden":
    case "kubeUnreachable":
    case "kubectlFailed":
    case "kubectlUnreadable":
    case "noSftp":
    case "homeUnknown":
    case "downloadsUnknown":
    case "encryptionFailed":
      return { key, values: { detail: reason.detail } };
    case "fileDoesNotLoad":
      return { key, values: {}, lists: { problem: [problemSaid(reason.problem)] } };
    case "folderNotOpen":
      return { key, values: { folder: reason.folder } };
    case "notTeamFolder":
      return { key, values: { path: reason.path } };
    case "folderUnreachable":
      return { key, values: { path: reason.path, detail: reason.detail } };
    case "missingVariables":
      return {
        key,
        values: {},
        lists: { names: reason.names.map((name) => ({ key: "errors.asGiven", values: { detail: name } })) },
      };
    case "invalidConnection":
      return { key, values: { connection: reason.connection }, lists: { problem: [invalidConnectionText(reason.problem)] } };
    case "notImportable":
      return { key, values: { file: reason.file }, lists: { problem: [importProblemText(reason.problem)] } };
    case "importProfileNotWritten":
      return { key, values: { profile: reason.profile } };
    case "noProposal":
      return bare(key);
    case "proposalAnswered":
      return { key, values: {}, lists: { state: [bare(`proposals.state.${reason.state}`)] } };
    case "proposalDestination":
      return { key, values: { destination: reason.destination }, lists: { rule: [destinationRuleSaid(reason.rule)] } };
    case "invalidCluster":
      return { key, values: { cluster: reason.cluster }, lists: { problem: [invalidClusterText(reason.problem, idProblemSaid)] } };
    case "localShellNotServer":
      return { key, values: { connection: reason.connection } };
    case "programNotFile":
    case "programNotOnPath":
      return { key, values: { program: reason.program } };
    case "programDidNotStart":
      return { key, values: { program: reason.program, detail: reason.detail } };
    case "noTextEditor":
      return {
        key,
        values: {},
        lists: { editors: reason.editors.map((name) => ({ key: "errors.asGiven", values: { detail: name } })) },
      };
    case "secretsNotRead":
      return { key, values: {}, lists: { problem: [secretFailureText(reason.problem)] } };
    case "keyUnreadable":
      return { key, values: {}, lists: { problem: [keyFailureText(reason.problem)] } };
    case "invalidProfile":
      return { key, values: {}, lists: { problem: [invalidProfileText(reason.problem)] } };
    case "profileNotValid":
      return { key, values: {}, lists: { problem: [profileProblemText(reason.problem)] } };
    case "invalidScheme":
      return { key, values: {}, lists: { problem: [schemeProblemText(reason.problem)] } };
    case "invalidTools":
      return { key, values: {}, lists: { problem: [toolsProblemText(reason.problem)] } };
    case "invalidSnippet":
      return { key, values: {}, lists: { problem: [snippetProblemText(reason.problem, shortcutSaid, idProblemSaid)] } };
    case "hostUnavailable":
    case "filesUnavailable":
      return reason.said === null || reason.said === undefined
        ? { key, values: {}, lists: { why: [failureText(reason.failure)] } }
        : { key: `${key}Said`, values: { said: reason.said }, lists: { why: [failureText(reason.failure)] } };
    case "kubectlMissing":
      return { key, values: {}, lists: { why: [kubectlMissingSaid(reason.why)] } };
    case "itemNotWritten":
    case "notAPublicKey":
      return { key, values: { detail: reason.detail } };
    case "keyNeedsPassphrase":
      return { key, values: { path: reason.path } };
    case "keychainFailed":
      return { key, values: { entry: reason.entry, detail: reason.detail } };
    case "hopPasswordLeft":
      return { key, values: { number: String(reason.number) }, lists: { why: [reasonSaid(reason.why)] } };
    case "proxyPasswordLeft":
    case "serverPasswordLeft":
      return { key, values: {}, lists: { why: [reasonSaid(reason.why)] } };
    case "keychainNotKept":
    case "notNamedSecret":
      return { key, values: { entry: reason.entry } };
    case "keyRsaSize":
      return { key, values: { bits: String(reason.bits) } };
    case "keyNoPrivateFormat":
      return { key, values: {} };
    case "keyKdfOutOfRange":
      return {
        key,
        values: { value: String(reason.value), min: String(reason.min), max: String(reason.max) },
        lists: { setting: [{ key: `${R}.kdfSetting.${reason.setting}`, values: {} }] },
      };
    case "keyExists":
    case "keyWrongPassphrase":
    case "keyPassphraseNeeded":
    case "keyNoComment":
    case "keyNotReadBack":
    case "keyNotListed":
    case "noSuchFile":
    case "permissionDenied":
    case "notARegularFile":
    case "uploadNotProtected":
    case "fileTimedOut":
    case "mayHaveRun":
    case "notAFolder":
    case "nameNotLocal":
    case "nameNotRemote":
      return { key, values: { path: reason.path } };
    case "notAKey":
      return { key, values: { path: reason.path, detail: reason.detail } };
    case "agentNotRunning":
    case "agentRefused":
      return { key, values: { detail: reason.detail }, lists: { agent: [agentSaid(reason.agent)] } };
    case "agentNotHere":
      return { key, values: {}, lists: { agent: [agentSaid(reason.agent)] } };
    case "agentCannotHoldHybrid":
      return { key, values: { algorithm: reason.algorithm }, lists: { agent: [agentSaid(reason.agent)] } };
    case "keyNotForPutty":
      return { key, values: { algorithm: reason.algorithm } };
    case "hostLineGone":
      return { key, values: { file: reason.file, line: String(reason.line) } };
    case "invalidHosts":
      return { key, values: {}, lists: { why: [hostsSaid(reason.problem)] } };
    case "invalidAuthorityKey":
      return { key, values: {}, lists: { why: [authorityKeySaid(reason.problem)] } };
    case "notTheAppsFile":
    case "startupFileNotLogin":
      return { key, values: { file: reason.file } };
    case "stateFolder":
    case "stateOpen":
    case "stateDatabase":
    case "stateThread":
      return { key, values: { path: reason.path, detail: reason.detail } };
    case "stateNewer":
      return {
        key,
        values: { path: reason.path, found: String(reason.found), supported: String(reason.supported) },
      };
    case "stateNotShared":
      return { key, values: { path: reason.path, mode: reason.mode } };
    case "stateMigration":
      return { key, values: { path: reason.path, version: String(reason.version), detail: reason.detail } };
    case "stateFolderNotText":
      return { key, values: { folder: reason.folder } };
    case "invalidProfileName":
    case "invalidItemName":
      return { key, values: { name: reason.name }, lists: { why: [idProblemSaid(reason.problem)] } };
    case "profileInUse":
      return {
        key,
        values: { name: reason.name },
        lists: { servers: reason.servers.map((server) => ({ key: "errors.asGiven", values: { detail: server } })) },
      };
    case "profileExists":
    case "profileChanged":
    case "profileDoesNotLoad":
    case "noProfile":
    case "toolNotSetUp":
    case "toolNoPort":
    case "invalidVariableName":
    case "emptyVariable":
      return { key, values: { name: reason.name } };
    case "invalidSchemeId":
    case "builtInScheme":
    case "noScheme":
      return { key, values: { id: reason.id } };
    case "schemeColors":
      return { key, values: { found: String(reason.found) } };
    case "noTool":
      return { key, values: { server: reason.server, name: reason.name } };
    case "noSnippet":
      return { key, values: { id: reason.id } };
    case "unknownServer":
      return { key, values: { server: reason.server } };
    case "unknownCluster":
      return { key, values: { cluster: reason.cluster } };
    case "needsSecondConfirmation":
      return reason.environment == null
        ? { key, values: { server: reason.server } }
        : {
            key: `${R}.needsSecondConfirmationOf`,
            values: { server: reason.server },
            lists: { environment: [environmentSaid(reason.environment)] },
          };
    case "shellsOnAServerOnly":
    case "approvalOnAServerOnly":
      return { key, values: { target: reason.target } };
    case "waitOutOfRange":
      return { key, values: { seconds: String(reason.seconds), shortest: String(reason.shortest), longest: String(reason.longest) } };
    case "notAsked":
      return { key, values: { what: reason.what } };
    case "invalidContainerName":
      return { key, values: { name: reason.name }, lists: { why: [containerNameSaid(reason.problem)] } };
    case "engineSaid":
    case "engineDidNotStart":
      return { key, values: { engine: reason.engine, detail: reason.detail } };
    case "engineNotHere":
      return { key, values: { engine: reason.engine } };
    case "engineNoAnswer":
      return { key, values: { engine: reason.engine, seconds: String(reason.seconds) } };
    case "kubeBadName":
      return { key, values: { name: reason.name }, lists: { what: [kubeNameSaid(reason.what)] } };
    case "kubectlTimedOut":
      return { key, values: { seconds: String(reason.seconds) } };
    case "noWorkload":
      return { key, values: { workload: reason.workload, name: reason.name, namespace: reason.namespace } };
    case "sessionGone":
      return { key, values: { session: String(reason.session) } };
    case "groupGone":
      return { key, values: { group: String(reason.group) } };
    case "filesNeedPerson":
      return { key, values: {}, lists: { why: [failureText(reason.failure)], action: [personActionSaid(reason.action)] } };
    case "fileFailed":
      return { key, values: { path: reason.path, detail: reason.detail } };
    case "connectionLost":
    case "channelClosed":
      return { key, values: { path: reason.path, server: reason.server } };
    case "sftpStartLost":
    case "sftpStartClosed":
      return { key, values: { server: reason.server } };
    case "unknownNameEncoding":
      return { key, values: { encoding: reason.encoding } };
    case "notInNameEncoding":
      return { key, values: { name: reason.name, encoding: reason.encoding } };
    case "unsafeName":
      return { key, values: { folder: reason.folder, name: reason.name } };
    case "passphraseTooShort":
      return { key, values: { min: String(reason.min) } };
    case "notALink":
      return { key, values: { url: reason.url, detail: reason.detail } };
    case "linkHasNoHost":
      return { key, values: { url: reason.url } };
    case "linkScheme":
    case "quickScheme":
      return { key, values: { scheme: reason.scheme } };
    case "quickNoUser":
      return { key, values: { host: reason.host } };
    case "quickPort":
      return { key, values: { port: reason.port } };
    default: {
      const unknown: never = reason;
      return unknown;
    }
  }
}
