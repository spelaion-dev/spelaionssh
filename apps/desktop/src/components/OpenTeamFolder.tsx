import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands } from "../bindings";
import { errorText } from "../errorText";
import { Dialog } from "./Dialog";
import { Icon } from "./Icons";

/** "Open team folder" (TEAM-1, ADR-014): the folder of a team's repository, the one that holds
 *  `.spelaion/`. Opening it lists its connections; nothing of it is used until it is trusted. */
export function OpenTeamFolder({ onCancel, onOpened }: { onCancel: () => void; onOpened: (root: string) => void }) {
  const { t } = useTranslation("shell");
  const [path, setPath] = useState("");
  const [failure, setFailure] = useState<string | null>(null);
  const [opening, setOpening] = useState(false);
  const id = useId();
  const open = async () => {
    setOpening(true);
    setFailure(null);
    const result = await commands.openTeamFolder(path);
    setOpening(false);
    if (result.status === "ok") onOpened(result.data);
    else setFailure(errorText(t, "openFolder", result.error));
  };
  return (
    <Dialog title={t("teams.openTitle")} size="md" onCancel={onCancel}>
      <form
        className="form"
        onSubmit={(event) => {
          event.preventDefault();
          void open();
        }}
      >
        <div className="field">
          <label htmlFor={`${id}-path`}>{t("teams.folder")}</label>
          <input
            id={`${id}-path`}
            className="input input-code"
            data-autofocus
            spellCheck={false}
            autoComplete="off"
            value={path}
            onChange={(event) => setPath(event.target.value)}
          />
          <p className="field-help">{t("teams.folderHelp")}</p>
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
          <button type="submit" className="button button-primary" disabled={opening || path.trim() === ""}>
            {t("teams.open")}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
