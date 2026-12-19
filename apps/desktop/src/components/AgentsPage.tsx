import { useCallback, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type {
  AgentAccessItem,
  AgentClusterItem,
  AgentServerItem,
  AgentServersItem,
  AgentTargetItem,
  ApprovalEndpointItem,
  EnvironmentNameItem,
  McpSetupItem,
} from "../bindings";
import { commands } from "../bindings";
import {
  accessAt,
  asksTwice,
  INSIDE_CAPABILITIES,
  SERVER_SWITCHES,
  type Switch,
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
  /** It turns off the person's approval of each call in the app (ADR-034). */
  readonly endsApproval: boolean;
  readonly step: "first" | "second";
};

/** The agents page (SSH-64, SSH-232, MCP-2, MCP-5, MCP-6, MCP-8, CONT-12), a category of
 *  Settings: what agents may do on each server, in its containers and in each cluster entry's
 *  pods, written to the person's `ssh/agents.toml` by the core; and how to add SpelaionSSH's
 *  server to an MCP client; and whether agents may propose new connections (ADR-035 §3), off by
 *  default, which the person reviews in the MCP agents view. The audit of every call is the MCP agents view of the side panel
 *  (SSH-261), which `onShowActivity` opens. A guarded server or cluster is asked about twice
 *  before a capability is turned on, or before the approval of each call in the app (ADR-034)
 *  is turned off, and the core refuses it otherwise. */
export function AgentsPage({ onShowActivity }: { onShowActivity: () => void }) {
  const { t } = useTranslation("shell");
  const [state, setState] = useState<State>({ kind: "loading" });
  const [query, setQuery] = useState("");
  const [confirming, setConfirming] = useState<Confirming | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [endpoint, setEndpoint] = useState<ApprovalEndpointItem | null>(null);
  const id = useId();
  useEffect(() => {
    void commands.approvalEndpoint().then(setEndpoint);
  }, []);
  /** Why this app does not answer agents' calls waiting for approval (ADR-034); none when it does. */
  const endpointProblem = (() => {
    if (endpoint === null) return null;
    switch (endpoint.kind) {
      case "open":
        return null;
      case "taken":
        return t("agents.approvalTaken", { address: endpoint.address });
      case "failed":
        return t("agents.approvalFailed", { detail: endpoint.detail });
      case "noPersonalFolder":
        return t("agents.approvalNoFolder");
      default: {
        const unknown: never = endpoint;
        return unknown;
      }
    }
  })();

  const reload = useCallback(async () => {
    const result = await commands.agentServers();
    if (result.status === "ok") setState({ kind: "loaded", listing: result.data });
    else setState({ kind: "failed", message: errorText(t, "readAgents", result.error) });
  }, [t]);
  useEffect(() => {
    void reload();
  }, [reload]);

  // ADR-035 §3: saved at once through the core, asking nothing, since every proposal is
  // reviewed before anything is written.
  const setProposing = async (on: boolean) => {
    const result = await commands.setProposeConnections(on);
    if (result.status === "ok") setFailure(null);
    else setFailure(errorText(t, "saveProposing", result.error));
    await reload();
  };

  const save = async (target: AgentTargetItem, next: AgentAccessItem, confirmedTwice: boolean) => {
    const result = await commands.setAgentAccess(target, next, confirmedTwice);
    if (result.status === "ok") setFailure(null);
    else setFailure(errorText(t, "saveAgents", result.error));
    await reload();
  };

  const change = (about: About, capability: Switch, on: boolean) => {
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
    if (asksTwice(guarded, before, next)) {
      setConfirming({ about, target, next, endsApproval: before.approveInApp && !next.approveInApp, step: "first" });
    } else void save(target, next, false);
  };

  const capabilityName = (capability: Switch): string => {
    switch (capability) {
      case "runCommands":
        return t("agents.runCommands");
      case "readFiles":
        return t("agents.readFiles");
      case "writeFiles":
        return t("agents.writeFiles");
      case "interactiveShells":
        return t("agents.interactiveShells");
      case "approveInApp":
        return t("agents.approveInApp");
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
  /** The boxes a switch shows: a server itself has its own shells and the approval of each call
   *  in the app; its containers and a cluster's pods never (ADR-028, ADR-034). */
  const boxesOf = (about: About): readonly Switch[] => {
    switch (about.kind) {
      case "server":
        return SERVER_SWITCHES;
      case "containers":
      case "cluster":
        return INSIDE_CAPABILITIES;
      default: {
        const unknown: never = about;
        return unknown;
      }
    }
  };
  /** The boxes of one thing agents may be allowed in. */
  const boxes = (about: About, access: AgentAccessItem, key: string) => (
    <div className="agents-capabilities">
      {boxesOf(about).map((capability) => {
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
      {endpointProblem !== null && (
        <p className="settings-banner" role="status">
          <Icon name="info" />
          <span>{endpointProblem}</span>
        </p>
      )}

      <label className="check-field agents-propose">
        <input
          type="checkbox"
          className="checkbox"
          checked={listing.proposeConnections}
          disabled={listing.problem !== null}
          onChange={(event) => void setProposing(event.target.checked)}
        />
        <span className="check-text">
          <span>{t("agents.proposeConnections")}</span>
          <span className="field-help">{t("agents.proposeConnectionsHelp")}</span>
        </span>
      </label>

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
      <p className="field-help agents-activity">
        <span>{t("agents.activityMoved")}</span>
        <button type="button" className="button" onClick={onShowActivity}>
          {t("agents.showActivity")}
        </button>
      </p>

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
          {confirming.endsApproval && <p className="dialog-text">{t("agents.confirmEndsApproval")}</p>}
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
