import { type FormEvent, useCallback, useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { AgentKindItem, CommandError, KeyItem, KeysPage as Page } from "../bindings";
import { commands } from "../bindings";
import { errorDetail } from "../connections";
import { sayText } from "../sessionState";
import {
  agentName,
  agentStatus,
  isHybrid,
  keyActions,
  keyFileText,
  keyTypeOf,
  keyUseText,
  loadableInto,
  noAgentHelp,
  type Text,
  HYBRID_AGENTS,
} from "../keysPage";
import { ChangePassphrase, GenerateKey, InstallKey, LoadKeyFile, SaveAs } from "./KeyActions";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

/** The keys and agents page (AUTH-9, SSH-135), a category of Settings: the person's key files
 *  (the ones servers name and the default ones) with their public fingerprints, the servers that
 *  use them, whether each is unlocked (with "Lock") and in which agent; then the agents found and
 *  the keys each holds. "Load into the agent…" asks first, naming the agent. Nothing of a private
 *  key reaches the page: only paths and public fingerprints. */
export function KeysPage() {
  const { t } = useTranslation("shell");
  const tr = (text: Text) => t(text.key, { ...text.values });
  const [page, setPage] = useState<Page | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [loading, setLoading] = useState<{ key: KeyItem; agent: AgentKindItem } | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  /** The key action open in a dialog (SSH-164). */
  const [acting, setActing] = useState<
    | { readonly kind: "generate" | "loadFile" }
    | { readonly kind: "change" | "saveAs" | "install"; readonly key: KeyItem }
    | null
  >(null);
  const copy = async (key: KeyItem) => {
    const result = await commands.keyPublicLine(key.path);
    if (result.status === "ok") {
      await navigator.clipboard.writeText(result.data);
      setNotice(t("keys.copied", { file: key.path }));
    } else setNotice(t("keys.notChanged", { detail: commandDetail(result.error) }));
  };
  const acted = (text: string) => {
    setActing(null);
    setNotice(text);
    void refresh();
  };
  const addId = useId();

  const refresh = useCallback(async () => {
    const result = await commands.keysPage();
    if (result.status === "ok") {
      setPage(result.data);
      setFailure(null);
    } else {
      setFailure(t("keys.couldNotRead", { detail: sayText(t, errorDetail(result.error)) }));
    }
  }, [t]);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const lock = async (key: KeyItem) => {
    await commands.lockKey(key.path);
    setNotice(t("keys.locked", { file: key.path }));
    await refresh();
  };

  const forget = async (key: KeyItem) => {
    const result = await commands.forgetKeyPassphrase(key.path);
    setNotice(result.status === "ok" ? t("keys.forgotten", { file: key.path }) : t("keys.notChanged", { detail: commandDetail(result.error) }));
    await refresh();
  };

  const remove = async (key: KeyItem) => {
    const result = await commands.removeKey(key.path);
    setNotice(result.status === "ok" ? t("keys.removed", { file: key.path }) : t("keys.notChanged", { detail: commandDetail(result.error) }));
    await refresh();
  };

  const [adding, setAdding] = useState("");
  const add = async (event: FormEvent) => {
    event.preventDefault();
    const path = adding.trim();
    if (path === "") return;
    const result = await commands.addKey(path);
    if (result.status === "ok") {
      setAdding("");
      setNotice(t("keys.added", { file: path }));
    } else setNotice(t("keys.notChanged", { detail: commandDetail(result.error) }));
    await refresh();
  };

  const commandDetail = (error: CommandError) => {
    return sayText(t, errorDetail(error));
  };

  if (failure !== null) {
    return (
      <p className="settings-banner" role="alert">
        <Icon name="error" />
        <span>{failure}</span>
      </p>
    );
  }
  if (page === null) return null;
  const help = noAgentHelp(page.agents);
  /** The agents a key made or loaded may go into: only once the page lists it. */
  const agentsFor = (path: string): AgentKindItem[] => {
    const listed = page.keys.find((key) => key.path === path);
    return listed ? loadableInto(listed, page.agents) : [];
  };
  const loadInto = (path: string, agent: AgentKindItem) => {
    const listed = page.keys.find((key) => key.path === path);
    if (listed) {
      setActing(null);
      setNotice(null);
      setLoading({ key: listed, agent });
    }
  };

  return (
    <>
      <div className="field">
        <div className="key-heading">
          <span className="field-label">{t("keys.keysTitle")}</span>
          <div className="key-actions">
            <button type="button" className="button" onClick={() => setActing({ kind: "loadFile" })}>
              {t("keys.loadFile")}
            </button>
            <button type="button" className="button" onClick={() => setActing({ kind: "generate" })}>
              {t("keys.generate")}
            </button>
          </div>
        </div>
        {page.keys.length === 0 ? (
          <p className="field-help">{t("keys.none")}</p>
        ) : (
          <ul className="key-list">
            {page.keys.map((key) => (
              <li key={key.path} className="key-item">
                <span className="key-title">
                  <span className="key-path">{key.path}</span>
                  {keyTypeOf(key) !== null && <span className="badge tone-neutral">{keyTypeOf(key)}</span>}
                </span>
                <span className="key-meta">{tr(keyFileText(key))}</span>
                <span className="key-meta">{tr(keyUseText(key))}</span>
                {isHybrid(key) && <span className="key-meta">{tr(HYBRID_AGENTS)}</span>}
                {key.inAgents.map((agent) => (
                  <span key={agent} className="key-meta">
                    {t("keys.inAgent", { agent: tr(agentName(agent)) })}
                  </span>
                ))}
                <div className="key-actions">
                  {key.inKeychain && (
                    <>
                      <span className="badge tone-blue">{t("keys.inKeychain")}</span>
                      <button type="button" className="button" onClick={() => void forget(key)}>
                        {t("keys.forget")}
                      </button>
                    </>
                  )}
                  {key.added && (
                    <button type="button" className="button" onClick={() => void remove(key)}>
                      {t("keys.remove")}
                    </button>
                  )}
                  {key.unlocked && (
                    <>
                      <span className="badge tone-amber">{t("keys.unlocked")}</span>
                      <button type="button" className="button" onClick={() => void lock(key)}>
                        {t("keys.lock")}
                      </button>
                    </>
                  )}
                  {keyActions(key).copy && (
                    <button type="button" className="button" onClick={() => void copy(key)}>
                      {t("keys.copyPublic")}
                    </button>
                  )}
                  {keyActions(key).changePassphrase && (
                    <button type="button" className="button" onClick={() => setActing({ kind: "change", key })}>
                      {t("keys.changePassphrase")}
                    </button>
                  )}
                  {keyActions(key).saveAsOpenSsh && (
                    <button type="button" className="button" onClick={() => setActing({ kind: "saveAs", key })}>
                      {t("keys.saveAsOpenSsh")}
                    </button>
                  )}
                  {keyActions(key).install && (
                    <button type="button" className="button" onClick={() => setActing({ kind: "install", key })}>
                      {t("keys.install")}
                    </button>
                  )}
                  {loadableInto(key, page.agents).map((agent) => (
                    <button
                      key={agent}
                      type="button"
                      className="button"
                      onClick={() => {
                        setNotice(null);
                        setLoading({ key, agent });
                      }}
                    >
                      {t("keys.load", { agent: tr(agentName(agent)) })}
                    </button>
                  ))}
                </div>
              </li>
            ))}
          </ul>
        )}
        <form className="field-row" onSubmit={(event) => void add(event)}>
          <div className="field field-grow">
            <label htmlFor={addId}>{t("keys.addLabel")}</label>
            <input
              id={addId}
              className="input input-code"
              value={adding}
              onChange={(event) => setAdding(event.target.value)}
              placeholder={t("keys.addPlaceholder")}
              spellCheck={false}
            />
          </div>
          <div className="key-add">
            <button type="submit" className="button" disabled={adding.trim() === ""}>
              {t("keys.add")}
            </button>
          </div>
        </form>
      </div>
      <div className="field">
        <span className="field-label">{t("keys.agentsTitle")}</span>
        <ul className="key-list">
          {page.agents.map((agent) => (
            <li key={agent.kind} className="key-item">
              <span className="key-name">{tr(agentName(agent.kind))}</span>
              <span className="key-meta">{tr(agentStatus(agent))}</span>
              {agent.state.state === "answering" &&
                agent.state.keys.map((key) => (
                  <span key={key.fingerprint} className="key-path">
                    {t("keys.agentKey", {
                      algorithm: key.algorithm,
                      fingerprint: key.fingerprint,
                      comment: key.comment,
                    })}
                  </span>
                ))}
            </li>
          ))}
        </ul>
        {help !== null && <p className="field-help">{tr(help)}</p>}
      </div>
      <div>
        <button type="button" className="button" onClick={() => void refresh()}>
          {t("keys.refresh")}
        </button>
      </div>
      {notice !== null && (
        <p className="field-help" role="status">
          {notice}
        </p>
      )}
      {acting?.kind === "generate" && (
        <GenerateKey agentsFor={agentsFor} onLoad={loadInto} onMade={() => void refresh()} onCancel={() => setActing(null)} onDone={acted} />
      )}
      {acting?.kind === "loadFile" && <LoadKeyFile agentsFor={agentsFor} onLoad={loadInto} onCancel={() => setActing(null)} onDone={acted} />}
      {acting?.kind === "change" && <ChangePassphrase path={acting.key.path} onCancel={() => setActing(null)} onDone={acted} />}
      {acting?.kind === "saveAs" && <SaveAs path={acting.key.path} format="openSsh" onCancel={() => setActing(null)} onDone={acted} />}
      {acting?.kind === "install" && <InstallKey path={acting.key.path} onCancel={() => setActing(null)} onDone={acted} />}
      {loading !== null && (
        <LoadKey
          path={loading.key.path}
          agent={loading.agent}
          onCancel={() => setLoading(null)}
          onLoaded={() => {
            setNotice(t("keys.loaded", { file: loading.key.path, agent: tr(agentName(loading.agent)) }));
            setLoading(null);
            void refresh();
          }}
        />
      )}
    </>
  );
}

/** "Load the key into the agent?": loading hands the key to another program, so it is asked
 *  first, naming the agent; Cancel has the focus. A passphrase, if the key has one, is asked by
 *  the app's own question. */
function LoadKey({
  path,
  agent,
  onCancel,
  onLoaded,
}: {
  path: string;
  agent: AgentKindItem;
  onCancel: () => void;
  onLoaded: () => void;
}) {
  const { t } = useTranslation("shell");
  const name = agentName(agent);
  const agentText = t(name.key, { ...name.values });
  const [failure, setFailure] = useState<string | null>(null);
  const [sending, setSending] = useState(false);
  const load = async () => {
    setSending(true);
    setFailure(null);
    const result = await commands.loadKeyIntoAgent(path, agent);
    setSending(false);
    if (result.status === "ok") onLoaded();
    else if (result.error.kind === "promptCancelled") onCancel();
    else setFailure(t("keys.notLoaded", { detail: sayText(t, errorDetail(result.error)) }));
  };
  return (
    <Dialog title={t("keys.loadTitle", { agent: agentText })} size="sm" onCancel={onCancel}>
      <p className="dialog-text">{t("keys.loadBody", { file: path, agent: agentText })}</p>
      {failure !== null && (
        <p className="dialog-error" role="alert">
          <Icon name="error" />
          <span>{failure}</span>
        </p>
      )}
      <div className="dialog-actions">
        <button type="button" className="button" data-autofocus onClick={onCancel}>
          {t("dialog.cancel")}
        </button>
        <button type="button" className="button button-primary" disabled={sending} onClick={() => void load()}>
          {t("keys.loadConfirm")}
        </button>
      </div>
    </Dialog>
  );
}
