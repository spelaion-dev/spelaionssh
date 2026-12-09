import { useCallback, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type {
  AgentAccessItem,
  AgentClusterItem,
  AgentServerItem,
  AgentServersItem,
  AgentTargetItem,
  AuditEntryItem,
  AuditOutcomeItem,
  AuditToolItem,
  EnvironmentNameItem,
  McpSetupItem,
} from "../bindings";
import { commands } from "../bindings";
import {
  accessAt,
  asksTwice,
  CAPABILITIES,
  type Capability,
  CLIENTS,
  type Client,
  capabilitiesOf,
  clusterTarget,
  folderName,
  has,
  matching,
  PLACES,
  type Place,
  type ServerRef,
  serverKey,
  serverTarget,
  snippet,
  withCapability,
} from "../agents";
import { environmentName } from "../environment";
import { errorText } from "../errorText";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

type State =
  | { readonly kind: "loading" }
  | { readonly kind: "loaded"; readonly listing: AgentServersItem }
  | { readonly kind: "failed"; readonly message: string };

/** What a switch is about, as the page words it: a server itself, its containers, or a
 *  cluster entry's pods. */
type About =
  | { readonly kind: "server"; readonly server: AgentServerItem }
  | { readonly kind: "containers"; readonly server: AgentServerItem }
  | { readonly kind: "cluster"; readonly cluster: AgentClusterItem };

/** A change to something guarded waiting for the person's two answers (MCP-8). */
type Confirming = {
  readonly about: About;
  readonly target: AgentTargetItem;
  readonly next: AgentAccessItem;
  readonly step: "first" | "second";
};

const AUDIT_LIMIT = 200;
const TOOLS: readonly AuditToolItem[] = [
  "listConnections",
  "runCommand",
  "listDirectory",
  "readFile",
  "writeFile",
  "listContainers",
  "listPods",
];
const OUTCOMES: readonly AuditOutcomeItem[] = ["done", "failed", "refused"];

/** The agents page (SSH-64, SSH-232, MCP-2, MCP-5, MCP-6, MCP-8, CONT-12), a category of
 *  Settings: what agents may do on each server, in its containers and in each cluster entry's
 *  pods, written to the person's `ssh/agents.toml` by the core; how to add SpelaionSSH's server
 *  to an MCP client; and the audit of every call. A guarded server or cluster is asked about
 *  twice before a capability is turned on, and the core refuses it otherwise. */
export function AgentsPage() {
  const { t } = useTranslation("shell");
  const [state, setState] = useState<State>({ kind: "loading" });
  const [query, setQuery] = useState("");
  const [confirming, setConfirming] = useState<Confirming | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const id = useId();

  const reload = useCallback(async () => {
    const result = await commands.agentServers();
    if (result.status === "ok") setState({ kind: "loaded", listing: result.data });
    else setState({ kind: "failed", message: errorText(t, "readAgents", result.error) });
  }, [t]);
  useEffect(() => {
    void reload();
  }, [reload]);

  const save = async (target: AgentTargetItem, next: AgentAccessItem, confirmedTwice: boolean) => {
    const result = await commands.setAgentAccess(target, next, confirmedTwice);
    if (result.status === "ok") setFailure(null);
    else setFailure(errorText(t, "saveAgents", result.error));
    await reload();
  };

  const change = (about: About, capability: Capability, on: boolean) => {
    const [before, target, guarded] = (() => {
      switch (about.kind) {
        case "server":
          return [about.server.access, serverTarget(about.server, "server"), about.server.guarded] as const;
        case "containers":
          return [about.server.containers, serverTarget(about.server, "containers"), about.server.guarded] as const;
        case "cluster":
          return [about.cluster.access, clusterTarget(about.cluster), about.cluster.guarded] as const;
        default: {
          const unknown: never = about;
          return unknown;
        }
      }
    })();
    const next = withCapability(before, capability, on);
    if (asksTwice(guarded, before, next)) setConfirming({ about, target, next, step: "first" });
    else void save(target, next, false);
  };

  const capabilityName = (capability: Capability): string => {
    switch (capability) {
      case "runCommands":
        return t("agents.runCommands");
      case "readFiles":
        return t("agents.readFiles");
      case "writeFiles":
        return t("agents.writeFiles");
      default: {
        const unknown: never = capability;
        return unknown;
      }
    }
  };
  const serverName = (server: ServerRef) =>
    server.folder == null ? server.id : t("agents.teamServer", { id: server.id, folder: folderName(server.folder) });
  const clusterName = (cluster: ServerRef) =>
    cluster.folder == null
      ? t("agents.clusterNamed", { id: cluster.id })
      : t("agents.teamServer", { id: t("agents.clusterNamed", { id: cluster.id }), folder: folderName(cluster.folder) });
  const placeName = (place: Place): string => {
    switch (place) {
      case "server":
        return t("agents.onTheServer");
      case "containers":
        return t("agents.inItsContainers");
      default: {
        const unknown: never = place;
        return unknown;
      }
    }
  };
  /** How the page names what a switch is about, in a sentence. */
  const aboutName = (about: About): string => {
    switch (about.kind) {
      case "server":
        return serverName(about.server);
      case "containers":
        return t("agents.containersOf", { server: serverName(about.server) });
      case "cluster":
        return t("agents.podsOf", { cluster: clusterName(about.cluster) });
      default: {
        const unknown: never = about;
        return unknown;
      }
    }
  };
  const environmentOf = (about: About): EnvironmentNameItem | null => {
    switch (about.kind) {
      case "server":
      case "containers":
        return about.server.environment ?? null;
      case "cluster":
        return about.cluster.environment ?? null;
      default: {
        const unknown: never = about;
        return unknown;
      }
    }
  };
  const guardedLine = (environment: EnvironmentNameItem | null | undefined) =>
    environment == null ? t("agents.guardedUnknown") : t("agents.guarded", { environment: environmentName(t, environment) });
  /** The three boxes of one thing agents may be allowed in. */
  const boxes = (about: About, access: AgentAccessItem, key: string) => (
    <div className="agents-capabilities">
      {CAPABILITIES.map((capability) => {
        const box = `${id}-${key}-${capability}`;
        return (
          <div key={capability} className="check-field">
            <input
              id={box}
              type="checkbox"
              className="checkbox"
              checked={has(access, capability)}
              disabled={listing.problem !== null}
              aria-label={t("agents.capabilityOn", { capability: capabilityName(capability), server: aboutName(about) })}
              onChange={(event) => change(about, capability, event.target.checked)}
            />
            <label htmlFor={box}>{capabilityName(capability)}</label>
          </div>
        );
      })}
    </div>
  );

  if (state.kind === "loading") return <p className="field-help">{t("agents.loading")}</p>;
  if (state.kind === "failed") {
    return (
      <p className="settings-banner" role="alert">
        <Icon name="error" />
        <span>{state.message}</span>
      </p>
    );
  }
  const { listing } = state;
  const typeName = (name: EnvironmentNameItem) => environmentName(t, name);
  const shown = matching(listing.servers, query, typeName);
  const shownClusters = matching(listing.clusters, query, typeName);

  return (
    <div className="agents">
      <p className="field-help">{t("agents.intro")}</p>
      <p className="settings-banner agents-boundary" role="note">
        <Icon name="info" />
        <span>{t("agents.boundary")}</span>
      </p>
      {listing.problem !== null && (
        <p className="settings-banner" role="alert">
          <Icon name="error" />
          <span>{t("agents.fileProblem", { detail: listing.problem })}</span>
        </p>
      )}
      {failure !== null && (
        <p className="settings-banner" role="alert">
          <Icon name="error" />
          <span>{failure}</span>
        </p>
      )}

      <section className="host-group" aria-labelledby={`${id}-servers`}>
        <h4 id={`${id}-servers`} className="host-group-title">
          {t("agents.servers")}
        </h4>
        {listing.servers.length === 0 ? (
          <p className="field-help">{t("agents.noServers")}</p>
        ) : (
          <>
            <div className="tree-filter known-hosts-filter">
              <Icon name="search" />
              <input
                id={`${id}-search`}
                className="tree-filter-input"
                type="search"
                aria-label={t("agents.search")}
                placeholder={t("agents.search")}
                value={query}
                onChange={(event) => setQuery(event.target.value)}
              />
            </div>
            {shown.length === 0 ? (
              <p className="field-help">{t("agents.noMatch")}</p>
            ) : (
              <ul className="host-list">
                {shown.map((server) => (
                  <li key={serverKey(server)} className="host-row agents-row">
                    <div className="host-text">
                      <span className="host-hosts">{serverName(server)}</span>
                      {server.guarded && <span className="host-where">{guardedLine(server.environment)}</span>}
                    </div>
                    <div className="agents-places">
                      {PLACES.map((place) => (
                        <div key={place} className="agents-place">
                          <span className="agents-place-name">{placeName(place)}</span>
                          {boxes(
                            place === "server" ? { kind: "server", server } : { kind: "containers", server },
                            accessAt(server, place),
                            `${serverKey(server)}-${place}`,
                          )}
                        </div>
                      ))}
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </>
        )}
      </section>

      <section className="host-group" aria-labelledby={`${id}-clusters`}>
        <h4 id={`${id}-clusters`} className="host-group-title">
          {t("agents.clusters")}
        </h4>
        <p className="field-help">{t("agents.clustersHelp")}</p>
        {listing.clusters.length === 0 ? (
          <p className="field-help">{t("agents.noClusters")}</p>
        ) : shownClusters.length === 0 ? (
          <p className="field-help">{t("agents.noMatch")}</p>
        ) : (
          <ul className="host-list">
            {shownClusters.map((cluster) => (
              <li key={serverKey(cluster)} className="host-row agents-row">
                <div className="host-text">
                  <span className="host-hosts">{clusterName(cluster)}</span>
                  {cluster.guarded && <span className="host-where">{guardedLine(cluster.environment)}</span>}
                </div>
                {boxes({ kind: "cluster", cluster }, cluster.access, `cluster-${serverKey(cluster)}`)}
              </li>
            ))}
          </ul>
        )}
      </section>

      <ClientSetup />
      <AuditView servers={listing.servers} clusters={listing.clusters} serverName={serverName} clusterName={clusterName} />

      {confirming !== null && (
        <Dialog
          title={
            confirming.step === "first"
              ? confirming.about.kind === "cluster"
                ? t("agents.confirmTitleCluster")
                : t("agents.confirmTitle")
              : t("agents.confirmAgainTitle")
          }
          size="md"
          onCancel={() => setConfirming(null)}
        >
          <p className="dialog-text">
            {t(confirming.step === "first" ? "agents.confirmBody" : "agents.confirmAgainBody", {
              server: aboutName(confirming.about),
              environment: (() => {
                const environment = environmentOf(confirming.about);
                return environment == null ? t("agents.unknownType") : environmentName(t, environment);
              })(),
              capabilities: capabilitiesOf(confirming.next).map(capabilityName).join(", "),
            })}
          </p>
          <p className="dialog-note">{t("agents.boundary")}</p>
          <div className="dialog-actions">
            <button type="button" className="button" data-autofocus onClick={() => setConfirming(null)}>
              {t("dialog.cancel")}
            </button>
            {confirming.step === "first" ? (
              <button type="button" className="button button-primary" onClick={() => setConfirming({ ...confirming, step: "second" })}>
                {t("agents.confirmContinue")}
              </button>
            ) : (
              <button
                type="button"
                className="button button-danger"
                onClick={() => {
                  const { target, next } = confirming;
                  setConfirming(null);
                  void save(target, next, true);
                }}
              >
                {t("agents.confirmTurnOn")}
              </button>
            )}
          </div>
        </Dialog>
      )}
    </div>
  );
}

/** How to add SpelaionSSH's server to the common MCP clients. */
function ClientSetup() {
  const { t } = useTranslation("shell");
  const [setup, setSetup] = useState<McpSetupItem | null>(null);
  const [client, setClient] = useState<Client>("claudeCode");
  const [copied, setCopied] = useState(false);
  const id = useId();
  useEffect(() => {
    void commands.mcpSetup().then((result) => {
      if (result.status === "ok") setSetup(result.data);
    });
  }, []);
  if (setup === null) return null;
  const clientName = (which: Client): string => {
    switch (which) {
      case "claudeCode":
        return t("agents.clientClaudeCode");
      case "claudeDesktop":
        return t("agents.clientClaudeDesktop");
      case "codex":
        return t("agents.clientCodex");
      default: {
        const unknown: never = which;
        return unknown;
      }
    }
  };
  const text = snippet(client, setup);
  return (
    <section className="host-group" aria-labelledby={`${id}-clients`}>
      <h4 id={`${id}-clients`} className="host-group-title">
        {t("agents.clients")}
      </h4>
      <p className="field-help">{t("agents.clientsHelp")}</p>
      {!setup.found && <p className="field-help">{t("agents.programNotFound")}</p>}
      <div className="field settings-field">
        <label htmlFor={`${id}-client`}>{t("agents.client")}</label>
        <select
          id={`${id}-client`}
          className="input"
          value={client}
          onChange={(event) => {
            const chosen = CLIENTS.find((which) => which === event.target.value);
            if (chosen) {
              setClient(chosen);
              setCopied(false);
            }
          }}
        >
          {CLIENTS.map((which) => (
            <option key={which} value={which}>
              {clientName(which)}
            </option>
          ))}
        </select>
      </div>
      <pre className="paste-preview agents-snippet">{text}</pre>
      <div>
        <button
          type="button"
          className="button"
          onClick={() =>
            void navigator.clipboard.writeText(text).then(
              () => setCopied(true),
              () => setCopied(false),
            )
          }
        >
          {copied ? t("agents.copied") : t("agents.copy")}
        </button>
      </div>
      <p className="field-help">{t("agents.approvalHelp")}</p>
    </section>
  );
}

/** The audit: every call of an agent, the latest first, filtered by server or cluster entry,
 *  tool and outcome. */
function AuditView({
  servers,
  clusters,
  serverName,
  clusterName,
}: {
  servers: readonly AgentServerItem[];
  clusters: readonly AgentClusterItem[];
  serverName: (server: ServerRef) => string;
  clusterName: (cluster: ServerRef) => string;
}) {
  const { t, i18n } = useTranslation("shell");
  const [server, setServer] = useState("");
  const [tool, setTool] = useState<AuditToolItem | "">("");
  const [outcome, setOutcome] = useState<AuditOutcomeItem | "">("");
  const [entries, setEntries] = useState<readonly AuditEntryItem[] | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const id = useId();

  const load = useCallback(async () => {
    const chosen = servers.find((each) => `server:${serverKey(each)}` === server) ?? null;
    const chosenCluster = clusters.find((each) => `cluster:${serverKey(each)}` === server) ?? null;
    const result = await commands.agentAudit({
      connection: chosen === null ? null : { folder: chosen.folder ?? null, id: chosen.id },
      cluster: chosenCluster === null ? null : { folder: chosenCluster.folder ?? null, id: chosenCluster.id },
      tool: tool === "" ? null : tool,
      outcome: outcome === "" ? null : outcome,
      limit: AUDIT_LIMIT,
    });
    if (result.status === "ok") {
      setEntries(result.data);
      setFailure(null);
    } else setFailure(errorText(t, "readAudit", result.error));
  }, [servers, clusters, server, tool, outcome, t]);
  useEffect(() => {
    void load();
  }, [load]);

  const toolName = (which: AuditToolItem): string => {
    switch (which) {
      case "listConnections":
        return t("agents.toolListConnections");
      case "runCommand":
        return t("agents.toolRunCommand");
      case "listDirectory":
        return t("agents.toolListDirectory");
      case "readFile":
        return t("agents.toolReadFile");
      case "writeFile":
        return t("agents.toolWriteFile");
      case "listContainers":
        return t("agents.toolListContainers");
      case "listPods":
        return t("agents.toolListPods");
      default: {
        const unknown: never = which;
        return unknown;
      }
    }
  };
  const outcomeName = (which: AuditOutcomeItem): string => {
    switch (which) {
      case "done":
        return t("agents.outcomeDone");
      case "failed":
        return t("agents.outcomeFailed");
      case "refused":
        return t("agents.outcomeRefused");
      default: {
        const unknown: never = which;
        return unknown;
      }
    }
  };
  const when = new Intl.DateTimeFormat(i18n.language, { dateStyle: "short", timeStyle: "medium" });

  return (
    <section className="host-group" aria-labelledby={`${id}-audit`}>
      <h4 id={`${id}-audit`} className="host-group-title">
        {t("agents.audit")}
      </h4>
      <p className="field-help">{t("agents.auditHelp", { count: AUDIT_LIMIT })}</p>
      <div className="agents-filters">
        <div className="field settings-field">
          <label htmlFor={`${id}-server`}>{t("agents.filterServer")}</label>
          <select id={`${id}-server`} className="input" value={server} onChange={(event) => setServer(event.target.value)}>
            <option value="">{t("agents.allServers")}</option>
            {servers.map((each) => (
              <option key={serverKey(each)} value={`server:${serverKey(each)}`}>
                {serverName(each)}
              </option>
            ))}
            {clusters.map((each) => (
              <option key={`cluster-${serverKey(each)}`} value={`cluster:${serverKey(each)}`}>
                {clusterName(each)}
              </option>
            ))}
          </select>
        </div>
        <div className="field settings-field">
          <label htmlFor={`${id}-tool`}>{t("agents.filterTool")}</label>
          <select
            id={`${id}-tool`}
            className="input"
            value={tool}
            onChange={(event) => setTool(TOOLS.find((which) => which === event.target.value) ?? "")}
          >
            <option value="">{t("agents.allTools")}</option>
            {TOOLS.map((which) => (
              <option key={which} value={which}>
                {toolName(which)}
              </option>
            ))}
          </select>
        </div>
        <div className="field settings-field">
          <label htmlFor={`${id}-outcome`}>{t("agents.filterOutcome")}</label>
          <select
            id={`${id}-outcome`}
            className="input"
            value={outcome}
            onChange={(event) => setOutcome(OUTCOMES.find((which) => which === event.target.value) ?? "")}
          >
            <option value="">{t("agents.allOutcomes")}</option>
            {OUTCOMES.map((which) => (
              <option key={which} value={which}>
                {outcomeName(which)}
              </option>
            ))}
          </select>
        </div>
        <button type="button" className="button agents-refresh" onClick={() => void load()}>
          {t("agents.refresh")}
        </button>
      </div>
      {failure !== null && (
        <p className="settings-banner" role="alert">
          <Icon name="error" />
          <span>{failure}</span>
        </p>
      )}
      {entries !== null && entries.length === 0 && <p className="field-help">{t("agents.noCalls")}</p>}
      {entries !== null && entries.length > 0 && (
        <ul className="host-list" aria-label={t("agents.audit")}>
          {entries.map((entry) => (
            <li key={entry.sequence} className="host-row agents-call">
              <div className="host-text">
                <span className="host-hosts">
                  {toolName(entry.tool)}
                  {entry.connection != null && ` · ${serverName(entry.connection)}`}
                  {entry.cluster != null && ` · ${clusterName(entry.cluster)}`}
                  {entry.inside != null && ` · ${entry.inside}`}
                </span>
                {entry.request !== "" && <span className="host-key">{entry.request}</span>}
                <span className="host-where">
                  {t("agents.callLine", {
                    when: when.format(new Date(entry.atMs ?? 0)),
                    client: entry.client,
                    outcome: outcomeName(entry.outcome),
                    message: entry.message,
                  })}
                </span>
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
