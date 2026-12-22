import { useState } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "../bindings";
import { type Connection, displayName } from "../connections";
import { errorText } from "../errorText";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

/** "Delete connection?" (docs/ui-guidelines.md, "Dialogs and confirmations"): Cancel has the
 *  focus and Escape is Cancel; the configuration deletes the file. */
export function DeleteConnection({
  connection,
  onCancel,
  onDeleted,
}: {
  connection: Connection;
  onCancel: () => void;
  /** The ids where the keychain may still hold its password: none, unless it failed. */
  onDeleted: (passwordsLeft: readonly string[]) => void;
}) {
  const { t } = useTranslation("shell");
  const [failure, setFailure] = useState<string | null>(null);
  const [deleting, setDeleting] = useState(false);
  const remove = async () => {
    setDeleting(true);
    setFailure(null);
    const result = await commands.deleteConnection(connection.key);
    setDeleting(false);
    if (result.status === "ok") onDeleted(result.data);
    else setFailure(errorText(t, "delete", result.error));
  };
  return (
    <Dialog title={t("deleteConnection.title")} size="sm" onCancel={onCancel}>
      <p className="dialog-text">{t("deleteConnection.body", { name: displayName(connection) })}</p>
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
        <button type="button" className="button button-danger" disabled={deleting} onClick={() => void remove()}>
          {t("deleteConnection.confirm")}
        </button>
      </div>
    </Dialog>
  );
}
