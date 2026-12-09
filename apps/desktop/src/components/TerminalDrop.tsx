import { type FormEvent, type RefObject, useEffect, useId, useRef, useState } from "react";
import { getCurrentWebviewWindow } from "@tauri-apps/api/webviewWindow";
import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import type { ContainerEngineItem, EnvironmentNameItem, WhenExistsItem } from "../bindings";
import { commands } from "../bindings";
import type { ConnectionKey } from "../connections";
import { environmentName } from "../environment";
import { errorText } from "../errorText";
import { cssPoint } from "../fileDrag";
import { askStart, type DropPlan, dropPlan, typedFolder } from "../terminalDrop";
import { Dialog } from "./Dialog";
import { ExistsDialog, FollowSnippet } from "./FileExplorer";
import { Icon } from "./Icons";

/** The server whose files a dropped file goes to: the session's own. */
type DropFiles = {
  readonly connection: ConnectionKey;
  readonly name: string;
  readonly container: { readonly engine: ContainerEngineItem; readonly name: string } | null;
};

/** A drop in progress, past the moment it landed: the files' channel held until it is queued,
 *  cancelled or failed. */
type Step =
  | { readonly kind: "idle" }
  /** The shell reported no directory: where to, asked. */
  | { readonly kind: "where"; readonly handle: number; readonly paths: readonly string[]; readonly home: string; readonly start: string }
  /** A guarded server: asked first, naming the directory. */
  | { readonly kind: "guarded"; readonly handle: number; readonly paths: readonly string[]; readonly folder: string }
  /** Some are there already: asked once for all. */
  | { readonly kind: "exists"; readonly text: string; readonly go: (exists: WhenExistsItem) => void; readonly cancel: () => void };

/** What the terminal says after a drop. */
type Notice =
  | { readonly kind: "queued"; readonly count: number; readonly folder: string }
  | { readonly kind: "noFiles" }
  | { readonly kind: "problem"; readonly text: string };

/** Files dragged from the system's file manager onto a session's terminal (SSH-150, FILE-10):
 *  uploaded through the transfer queue, on the session's server's files, to the directory its
 *  shell last reported, shown while they are over it. Without a report the drop asks where;
 *  on a guarded server it asks first. Nothing is ever typed into the shell: the terminal's
 *  input is not touched. A drop goes to this session alone, in an input group too. */
export function TerminalDrop({
  split,
  files,
  directory,
  explorerFolder,
  guardedType,
  onShowTransfers,
}: {
  /** The terminal and its files panel: a drop on the terminal's part of it is this one's. */
  split: RefObject<HTMLDivElement | null>;
  /** The session's server's files, `null` when it has none. */
  files: DropFiles | null;
  /** The directory its shell last reported (OSC 7), `null` before one. */
  directory: string | null;
  /** The folder its files panel shows, when it is open. */
  explorerFolder: string | null;
  guardedType: EnvironmentNameItem | null;
  /** Shows the transfers panel. */
  onShowTransfers: () => void;
}) {
  const { t } = useTranslation("shell");
  const [over, setOver] = useState<{ readonly plan: DropPlan; readonly rect: DOMRect } | null>(null);
  const [step, setStep] = useState<Step>({ kind: "idle" });
  const [notice, setNotice] = useState<Notice | null>(null);
  /** The files' channel opened for the drop in progress, closed when it ends. */
  const held = useRef<number | null>(null);
  const release = () => {
    if (held.current !== null) void commands.filesClose(held.current);
    held.current = null;
  };
  useEffect(() => release, []);

  const now = useRef({ files, directory, explorerFolder, guardedType, busy: false });
  now.current = { ...now.current, files, directory, explorerFolder, guardedType };

  /** The terminal under `position` (physical pixels), if it is this one's. */
  const ours = (position: { readonly x: number; readonly y: number }): Element | null => {
    const point = cssPoint(position, window.devicePixelRatio);
    const host = document.elementFromPoint(point.x, point.y)?.closest(".terminal-host") ?? null;
    return host !== null && split.current?.contains(host) ? host : null;
  };

  const problem = (text: string) => {
    release();
    now.current.busy = false;
    setStep({ kind: "idle" });
    setNotice({ kind: "problem", text });
  };

  const queue = async (handle: number, places: readonly { readonly local: string }[], folder: string, exists: WhenExistsItem) => {
    setStep({ kind: "idle" });
    for (const place of places) {
      const result = await commands.transferUpload(handle, place.local, folder, exists);
      if (result.status === "error") {
        problem(errorText(t, "upload", result.error));
        return;
      }
    }
    release();
    now.current.busy = false;
    setNotice({ kind: "queued", count: places.length, folder });
  };

  const upload = async (handle: number, paths: readonly string[], folder: string) => {
    setStep({ kind: "idle" });
    const places: { readonly local: string; readonly remote: string; readonly exists: boolean }[] = [];
    for (const local of paths) {
      const place = await commands.uploadPlace(handle, local, folder);
      if (place.status === "error") {
        problem(errorText(t, "upload", place.error));
        return;
      }
      places.push({ local, ...place.data });
    }
    const there = places.filter((place) => place.exists);
    const go = (exists: WhenExistsItem) => void queue(handle, places, folder, exists);
    if (there.length === 0) {
      go("replace");
      return;
    }
    const text =
      places.length === 1
        ? t("files.existsBodyUpload", { remote: there[0]?.remote ?? "", name: there[0]?.remote.split("/").pop() ?? "" })
        : t("files.existsBodyUploadMany", { count: String(there.length), folder });
    setStep({ kind: "exists", text, go, cancel: () => cancel() });
  };

  /** Where `paths` go once the files are open: asked, confirmed or straight to the queue. */
  const dropped = async (paths: readonly string[], plan: DropPlan) => {
    const { files: target, explorerFolder: at, guardedType: guarded } = now.current;
    switch (plan.kind) {
      case "noFiles":
        setNotice({ kind: "noFiles" });
        return;
      case "to":
      case "ask":
        break;
      default: {
        const unknown: never = plan;
        return unknown;
      }
    }
    if (target === null || now.current.busy) return;
    now.current.busy = true;
    setNotice(null);
    const opening =
      target.container === null
        ? commands.filesOpen(target.connection)
        : commands.filesOpenContainer(target.connection, target.container.engine, target.container.name);
    const opened = await opening;
    if (opened.status === "error") {
      problem(errorText(t, "upload", opened.error));
      return;
    }
    held.current = opened.data.handle;
    const lacks = opened.data.unavailable.find((item) => item.action === "upload");
    if (lacks) {
      problem(t("files.lacks", { program: lacks.program }));
      return;
    }
    const handle = opened.data.handle;
    if (plan.kind === "ask") {
      setStep({ kind: "where", handle, paths, home: opened.data.home, start: askStart(at, opened.data.home) });
    } else if (guarded !== null) {
      setStep({ kind: "guarded", handle, paths, folder: plan.folder });
    } else {
      await upload(handle, paths, plan.folder);
    }
  };

  const cancel = () => {
    release();
    now.current.busy = false;
    setStep({ kind: "idle" });
  };

  const fromSystem = useRef<(paths: readonly string[] | null, position: { readonly x: number; readonly y: number } | null) => void>(() => {});
  fromSystem.current = (paths, position) => {
    if (position === null) {
      setOver(null);
      return;
    }
    const host = ours(position);
    const plan = dropPlan(now.current.files !== null, now.current.directory);
    if (paths === null) {
      setOver(host === null ? null : { plan, rect: host.getBoundingClientRect() });
      return;
    }
    setOver(null);
    if (host !== null && paths.length > 0) void dropped(paths, plan);
  };
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    let gone = false;
    void getCurrentWebviewWindow()
      .onDragDropEvent(({ payload }) => {
        switch (payload.type) {
          case "enter":
          case "over":
            fromSystem.current(null, payload.position);
            return;
          case "drop":
            fromSystem.current(payload.paths, payload.position);
            return;
          case "leave":
            fromSystem.current(null, null);
            return;
          default: {
            const unknown: never = payload;
            return unknown;
          }
        }
      })
      .then((stop) => {
        if (gone) stop();
        else unlisten = stop;
      });
    return () => {
      gone = true;
      unlisten?.();
    };
  }, []);

  const serverName = files?.name ?? "";
  return (
    <>
      {over && (
        <div
          className="terminal-drop"
          data-plan={over.plan.kind}
          style={{ left: over.rect.left, top: over.rect.top, width: over.rect.width, height: over.rect.height }}
          aria-hidden="true"
        >
          <span className="terminal-drop-text">
            <Icon name={over.plan.kind === "noFiles" ? "error" : "upload"} />
            {overText(t, over.plan)}
          </span>
        </div>
      )}
      {notice && (
        <div className={notice.kind === "queued" ? "terminal-drop-notice" : "terminal-drop-notice terminal-drop-trouble"} role={notice.kind === "queued" ? "status" : "alert"}>
          {notice.kind !== "queued" && <Icon name="error" />}
          <span>
            {notice.kind === "queued"
              ? t("terminalDrop.queued", { count: String(notice.count), folder: notice.folder })
              : notice.kind === "noFiles"
                ? t("terminalDrop.noFiles")
                : notice.text}
          </span>
          {notice.kind === "queued" && (
            <button type="button" className="button" onClick={onShowTransfers}>
              {t("terminalDrop.showTransfers")}
            </button>
          )}
          <button type="button" className="icon-button" aria-label={t("terminalDrop.dismiss")} title={t("terminalDrop.dismiss")} onClick={() => setNotice(null)}>
            <Icon name="close" />
          </button>
        </div>
      )}
      {step.kind === "where" && (
        <WhereDialog
          count={step.paths.length}
          name={serverName}
          start={step.start}
          home={step.home}
          guarded={guardedType === null ? null : environmentName(t, guardedType)}
          onCancel={cancel}
          onChoose={(folder) => void upload(step.handle, step.paths, folder)}
        />
      )}
      {step.kind === "guarded" && (
        <Dialog title={t("terminalDrop.guardedTitle")} size="md" onCancel={cancel}>
          <p className="dialog-warning" role="alert">
            {t("terminalDrop.guardedBody", {
              count: String(step.paths.length),
              folder: step.folder,
              name: serverName,
              type: guardedType === null ? "" : environmentName(t, guardedType),
            })}
          </p>
          <div className="dialog-actions">
            <button type="button" className="button" data-autofocus onClick={cancel}>
              {t("dialog.cancel")}
            </button>
            <button type="button" className="button button-primary" onClick={() => void upload(step.handle, step.paths, step.folder)}>
              {t("terminalDrop.upload")}
            </button>
          </div>
        </Dialog>
      )}
      {step.kind === "exists" && <ExistsDialog text={step.text} onCancel={step.cancel} onChoose={step.go} />}
    </>
  );
}

function overText(t: TFunction<"shell">, plan: DropPlan): string {
  switch (plan.kind) {
    case "to":
      return t("terminalDrop.overTo", { folder: plan.folder });
    case "ask":
      return t("terminalDrop.overAsk");
    case "noFiles":
      return t("terminalDrop.overNoFiles");
    default: {
      const unknown: never = plan;
      return unknown;
    }
  }
}

/** Where the dropped files go, when the shell has not said where it is: a folder on the
 *  server, and the snippet that makes the shell say it, so the next drop asks nothing. On a
 *  guarded server it warns too, naming the server's type. */
function WhereDialog({
  count,
  name,
  start,
  home,
  guarded,
  onCancel,
  onChoose,
}: {
  count: number;
  name: string;
  start: string;
  home: string;
  guarded: string | null;
  onCancel: () => void;
  onChoose: (folder: string) => void;
}) {
  const { t } = useTranslation("shell");
  const id = useId();
  const [text, setText] = useState(start);
  const [error, setError] = useState(false);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const folder = typedFolder(text, home);
    if (folder === null) {
      setError(true);
      return;
    }
    onChoose(folder);
  };
  return (
    <Dialog title={t("terminalDrop.whereTitle")} size="lg" onCancel={onCancel}>
      <form className="form" noValidate onSubmit={submit}>
        <p className="dialog-text">{t("terminalDrop.whereBody", { count: String(count), name })}</p>
        {guarded !== null && (
          <p className="dialog-warning" role="alert">
            {t("terminalDrop.whereGuarded", { name, type: guarded })}
          </p>
        )}
        <div className="field">
          <label htmlFor={`${id}-folder`}>{t("terminalDrop.whereLabel", { name })}</label>
          <input
            id={`${id}-folder`}
            className="input input-code"
            data-autofocus
            spellCheck={false}
            autoComplete="off"
            value={text}
            aria-invalid={error ? true : undefined}
            onChange={(event) => {
              setText(event.target.value);
              setError(false);
            }}
          />
          {error && (
            <p className="field-error">
              <Icon name="error" />
              {t("terminalDrop.whereInvalid")}
            </p>
          )}
        </div>
        <FollowSnippet text={t("terminalDrop.whereSnippet")} />
        <div className="dialog-actions">
          <button type="button" className="button" onClick={onCancel}>
            {t("dialog.cancel")}
          </button>
          <button type="submit" className="button button-primary">
            {t("terminalDrop.upload")}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
