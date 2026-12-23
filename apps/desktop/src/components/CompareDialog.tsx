import { type KeyboardEvent, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { type CommandError, type CompareRowsItem, commands, type ReviewItem, type ShownItem, type SyncDirectionItem } from "../bindings";
import { actionText, countOf, type DirectionChoice, fileText, foundText, hasWork, isFolder, planText, SHOWN, sides } from "../compare";
import { errorText } from "../errorText";
import { movedSelection, rowWindow } from "../explorer";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";
import { Segmented } from "./Segmented";

/** The height of a row, as `--row-h` draws it. */
const ROW_HEIGHT = 26;
/** How many rows are asked of the core at once. */
const PAGE = 200;

type Phase =
  | { readonly kind: "reading"; readonly read: number }
  | { readonly kind: "failed"; readonly error: CommandError }
  | { readonly kind: "ready"; readonly review: ReviewItem };

/** The deletions of a guarded server, asked apart. */
type Asking = { readonly server: string; readonly deleted: number };

/** Compares the two folders an explorer shows and synchronises them one way (FILE-11). The
 *  core compares them, plans and refuses; this shows what it found, takes the direction, the
 *  deletions and what is left out, and starts the list the person sees. The rows stay in the
 *  core: only those near the view are asked for. */
export function CompareDialog({
  handle,
  local,
  remote,
  server,
  onClose,
  onQueued,
}: {
  handle: number;
  local: string;
  remote: string;
  server: string;
  onClose: () => void;
  /** The synchronisation is in the transfers' queue. */
  onQueued: (transfer: number) => void;
}) {
  const { t, i18n } = useTranslation("shell");
  const rowId = useId();
  const [id, setId] = useState<number | null>(null);
  const [phase, setPhase] = useState<Phase>({ kind: "reading", read: 0 });
  const [shown, setShown] = useState<ShownItem>("differences");
  const [page, setPage] = useState<CompareRowsItem | null>(null);
  const [selected, setSelected] = useState(0);
  const [scrollTop, setScrollTop] = useState(0);
  const [height, setHeight] = useState(400);
  const [changing, setChanging] = useState(false);
  const [asking, setAsking] = useState<Asking | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const list = useRef<HTMLDivElement>(null);
  const asked = useRef(0);

  useEffect(() => {
    let mine: number | null = null;
    let gone = false;
    let polling: ReturnType<typeof setInterval> | undefined;
    const run = async () => {
      const opened = await commands.compareOpen(handle);
      if (opened.status === "error") {
        if (!gone) setPhase({ kind: "failed", error: opened.error });
        return;
      }
      if (gone) {
        void commands.compareClose(opened.data);
        return;
      }
      const comparison = opened.data;
      mine = comparison;
      setId(comparison);
      polling = setInterval(() => {
        void commands.compareRead(comparison).then((read) => {
          if (!gone && read.status === "ok") setPhase((now) => (now.kind === "reading" ? { kind: "reading", read: read.data } : now));
        });
      }, 300);
      const result = await commands.compareRun(comparison, local, remote);
      clearInterval(polling);
      if (gone) return;
      setPhase(result.status === "ok" ? { kind: "ready", review: result.data } : { kind: "failed", error: result.error });
    };
    void run();
    return () => {
      gone = true;
      clearInterval(polling);
      // Closing it stops the reading.
      if (mine !== null) void commands.compareClose(mine);
    };
    // Once, when the dialog opens: it compares the folders shown then.
  }, []);

  const review = phase.kind === "ready" ? phase.review : null;
  const total = page?.total ?? 0;
  const drawn = rowWindow(total, ROW_HEIGHT, scrollTop, height);
  const rows = page === null ? [] : page.rows.slice(Math.max(0, drawn.first - page.from), Math.max(0, drawn.last - page.from));
  const load = async (from: number) => {
    if (id === null) return;
    asked.current += 1;
    const mine = asked.current;
    const result = await commands.compareRows(id, shown, from, PAGE);
    if (mine !== asked.current) return;
    if (result.status === "ok") setPage(result.data);
    else setProblem(errorText(t, "compareFolders", result.error));
  };
  const revision = review?.revision ?? null;
  // The rows again when what is shown or chosen changes, and more of them as the list moves.
  useEffect(() => {
    if (revision !== null) void load(Math.max(0, drawn.first - PAGE / 4));
  }, [revision, shown]);
  const missing = page !== null && (drawn.first < page.from || drawn.last > page.from + page.rows.length);
  useEffect(() => {
    if (missing) void load(Math.max(0, drawn.first - PAGE / 4));
  }, [missing, drawn.first]);
  useEffect(() => {
    const element = list.current;
    if (!element) return;
    const observer = new ResizeObserver(() => setHeight(element.clientHeight));
    observer.observe(element);
    return () => observer.disconnect();
  }, [phase.kind]);

  /** Asks the core for a change of the choice: it answers with the new totals. */
  const change = async (call: ReturnType<typeof commands.compareChoose>) => {
    setChanging(true);
    const result = await call;
    setChanging(false);
    if (result.status === "ok") {
      setProblem(null);
      setPhase({ kind: "ready", review: result.data });
    } else {
      setProblem(errorText(t, "compareFolders", result.error));
    }
  };
  const choose = (direction: SyncDirectionItem, deletes: boolean) => {
    if (id !== null) void change(commands.compareChoose(id, direction, deletes));
  };
  const toggle = (at: number) => {
    const row = page?.rows[at - page.from];
    if (id === null || !row || !row.canLeaveOut || row.leftOut === "withFolder") return;
    void change(commands.compareLeaveOut(id, row.index, row.leftOut === "no"));
  };
  const start = async (confirmed: boolean) => {
    if (id === null || review === null) return;
    setAsking(null);
    const result = await commands.syncStart(id, review.revision, confirmed);
    if (result.status === "error") {
      setProblem(errorText(t, "compareFolders", result.error));
      return;
    }
    switch (result.data.kind) {
      case "queued":
        onQueued(result.data.id);
        return;
      case "mustConfirm":
        setAsking({ server: result.data.server, deleted: result.data.deleted });
        return;
      case "nothing":
        setProblem(t("compare.plan.nothing"));
        return;
      case "notAsShown":
        setProblem(t("compare.notAsShown"));
        return;
      default: {
        const unknown: never = result.data;
        return unknown;
      }
    }
  };

  const select = (index: number) => {
    setSelected(index);
    const element = list.current;
    if (!element) return;
    const top = index * ROW_HEIGHT;
    if (top < element.scrollTop) element.scrollTop = top;
    else if (top + ROW_HEIGHT > element.scrollTop + element.clientHeight) element.scrollTop = top + ROW_HEIGHT - element.clientHeight;
  };
  const onKey = (event: KeyboardEvent<HTMLDivElement>) => {
    const moved = movedSelection(event.key, selected, total, Math.max(1, Math.floor(height / ROW_HEIGHT) - 1));
    if (moved !== null) {
      event.preventDefault();
      select(moved);
    } else if (event.key === " ") {
      event.preventDefault();
      toggle(selected);
    }
  };
  const number = (n: number) => n.toLocaleString(i18n.language);
  const plan = review === null ? null : planText(review, i18n.language);
  const direction: DirectionChoice = review?.direction ?? "";

  return (
    <Dialog title={t("compare.title")} description={t("compare.folders", { local, server, remote })} size="lg" onCancel={onClose}>
      {phase.kind === "reading" && (
        <p className="dialog-text" role="status">
          {t("compare.reading", { entries: number(phase.read) })}
        </p>
      )}
      {phase.kind === "failed" && (
        <p className="files-problem" role="alert">
          <Icon name="error" />
          <span>{errorText(t, "compareFolders", phase.error)}</span>
        </p>
      )}
      {review !== null && (
        <div className="compare">
          <p className="dialog-text">
            {t(review.serverWithoutTimes ? "compare.howWithoutTimes" : "compare.how")}
            {!review.serverWithoutTimes && review.bySize > 0 && ` ${t("compare.bySize", { files: number(review.bySize) })}`}
          </p>
          <div className="compare-choice">
            <Segmented<DirectionChoice>
              label={t("compare.direction")}
              value={direction}
              options={[
                ["toServer", t("compare.toServer")],
                ["toComputer", t("compare.toComputer")],
              ]}
              onChange={(next) => {
                // Deleting is chosen for one direction, never carried to the other.
                if (next !== "" && next !== direction) choose(next, false);
              }}
            />
            <label className="check-field">
              <input
                type="checkbox"
                className="checkbox"
                checked={review.deletes}
                disabled={direction === ""}
                onChange={(event) => {
                  if (direction !== "") choose(direction, event.target.checked);
                }}
              />
              <span>{t(direction === "toServer" ? "compare.deleteThere" : direction === "toComputer" ? "compare.deleteHere" : "compare.delete")}</span>
            </label>
          </div>
          <div className="field compare-shown">
            <label htmlFor={`${rowId}-shown`}>{t("compare.show")}</label>
            <select
              id={`${rowId}-shown`}
              className="input"
              value={shown}
              onChange={(event) => {
                const next = SHOWN.find((one) => one === event.target.value);
                if (next === undefined) return;
                setShown(next);
                setSelected(0);
                setScrollTop(0);
                list.current?.scrollTo({ top: 0 });
              }}
            >
              {SHOWN.map((one) => (
                <option key={one} value={one}>
                  {t(`compare.shown.${one}`, { count: number(countOf(review, one)) })}
                </option>
              ))}
            </select>
          </div>
          <div className="compare-columns" aria-hidden="true">
            <span />
            <span>{t("files.name")}</span>
            <span>{t("compare.here")}</span>
            <span>{t("compare.there")}</span>
            <span>{t("compare.what")}</span>
          </div>
          <div
            ref={list}
            className="files-list compare-list"
            role="tree"
            tabIndex={0}
            aria-label={t("compare.entries")}
            aria-activedescendant={total > 0 ? `${rowId}-${selected}` : undefined}
            onKeyDown={onKey}
            onScroll={(event) => setScrollTop(event.currentTarget.scrollTop)}
          >
            {page !== null && total === 0 && <p className="files-empty">{t(shown === "differences" ? "compare.noDifferences" : "compare.none")}</p>}
            <div className="files-rows" role="presentation" style={{ height: total * ROW_HEIGHT }}>
              {rows.map((row, offset) => {
                const at = Math.max(drawn.first, page?.from ?? 0) + offset;
                const { here, there } = sides(row.found);
                const found = foundText(row.found);
                const what = t(found.key, { ...found.values });
                const left = row.leftOut !== "no";
                const does = row.canLeaveOut && left ? t("compare.leftOut") : row.action === "nothing" ? "" : t(actionText(row.action));
                return (
                  <div
                    key={row.index}
                    id={`${rowId}-${at}`}
                    role="treeitem"
                    aria-level={row.depth + 1}
                    aria-selected={at === selected}
                    aria-checked={row.canLeaveOut ? !left : undefined}
                    aria-label={[row.name, what, does].filter((part) => part !== "").join(", ")}
                    className={at === selected ? "files-row compare-row files-row-selected" : "files-row compare-row"}
                    style={{ top: at * ROW_HEIGHT }}
                    title={`${row.name}: ${what}`}
                    onClick={() => select(at)}
                  >
                    {row.canLeaveOut ? (
                      <input
                        type="checkbox"
                        className="checkbox"
                        aria-hidden="true"
                        tabIndex={-1}
                        checked={!left}
                        disabled={row.leftOut === "withFolder"}
                        onChange={() => toggle(at)}
                      />
                    ) : (
                      <span />
                    )}
                    {/* Its depth in the tree: data, not a size of the design. */}
                    <span className="files-name" style={{ paddingLeft: `calc(${row.depth} * var(--space-lg))` }}>
                      <Icon name={isFolder(row.found) ? "folder" : row.found.kind === "setAside" && row.found.why.kind === "link" ? "link" : "file"} />
                      <span>{row.name}</span>
                    </span>
                    {row.found.kind === "setAside" ? (
                      <span className="compare-why">{what}</span>
                    ) : (
                      <>
                        <span className="files-date">{fileText(here, i18n.language)}</span>
                        <span className="files-date">{fileText(there, i18n.language)}</span>
                        <span className="compare-does">{does}</span>
                      </>
                    )}
                  </div>
                );
              })}
            </div>
          </div>
          <p className="compare-plan" role="status">
            {plan === null ? t("compare.plan.choose") : t(plan.key, { ...plan.values })}
          </p>
          {problem !== null && (
            <p className="files-problem" role="alert">
              <Icon name="error" />
              <span>{problem}</span>
            </p>
          )}
        </div>
      )}
      <div className="dialog-actions">
        <button type="button" className="button" data-autofocus onClick={onClose}>
          {t("dialog.cancel")}
        </button>
        {review !== null && (
          <button type="button" className="button button-primary" disabled={changing || !hasWork(review)} onClick={() => void start(false)}>
            {t("compare.start")}
          </button>
        )}
      </div>
      {asking !== null && (
        <Dialog title={t("compare.guardedTitle")} size="sm" onCancel={() => setAsking(null)}>
          <p className="dialog-text">{t("compare.guardedBody", { server: asking.server, entries: number(asking.deleted), remote })}</p>
          <div className="dialog-actions">
            <button type="button" className="button" data-autofocus onClick={() => setAsking(null)}>
              {t("dialog.cancel")}
            </button>
            <button type="button" className="button button-danger" onClick={() => void start(true)}>
              {t("compare.guardedConfirm")}
            </button>
          </div>
        </Dialog>
      )}
    </Dialog>
  );
}
