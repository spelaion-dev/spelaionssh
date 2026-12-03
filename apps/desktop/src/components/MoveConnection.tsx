import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import type { ConnectionKeyItem_Serialize } from "../bindings";
import { commands } from "../bindings";
import { type Connection, displayName } from "../connections";
import { errorText } from "../errorText";
import { folderOf } from "../tree";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

/** "Move to…": the keyboard's way to do what dragging a server onto a folder does. The
 *  configuration moves the file, and never over another server. */
export function MoveConnection({
  connection,
  targets,
  onCancel,
  onMoved,
}: {
  connection: Connection;
  /** Folder paths, `""` for the top. */
  targets: readonly string[];
  onCancel: () => void;
  onMoved: (key: ConnectionKeyItem_Serialize) => void;
}) {
  const { t } = useTranslation("shell");
  const current = folderOf(connection.key.id);
  const [target, setTarget] = useState(targets.find((path) => path !== current) ?? current);
  const [failure, setFailure] = useState<string | null>(null);
  const [moving, setMoving] = useState(false);
  const id = useId();
  const move = async () => {
    setMoving(true);
    setFailure(null);
    const result = await commands.moveConnection(connection.key, target);
    setMoving(false);
    if (result.status === "ok") onMoved(result.data);
    else setFailure(errorText(t, "move", result.error));
  };
  return (
    <Dialog title={t("moveConnection.title", { name: displayName(connection) })} size="sm" onCancel={onCancel}>
      <form
        className="form"
        onSubmit={(event) => {
          event.preventDefault();
          void move();
        }}
      >
        <div className="field">
          <label htmlFor={`${id}-folder`}>{t("moveConnection.folder")}</label>
          <select
            id={`${id}-folder`}
            className="input input-code"
            data-autofocus
            value={target}
            onChange={(event) => setTarget(event.target.value)}
          >
            {targets.map((path) => (
              <option key={path} value={path} disabled={path === current}>
                {path === "" ? t("moveConnection.top") : path}
              </option>
            ))}
          </select>
          <p className="field-help">{t("moveConnection.help")}</p>
        </div>
        {failure !== null && (
          <p className="dialog-error" role="alert">
            <Icon name="error" />
            <span>{failure}</span>
          </p>
        )}
        <div className="dialog-actions">
          <button type="button" className="button" onClick={onCancel}>
            {t("dialog.cancel")}
          </button>
          <button type="submit" className="button button-primary" disabled={moving || target === current}>
            {t("moveConnection.confirm")}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
