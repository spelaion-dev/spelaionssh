import { useTranslation } from "react-i18next";
import type { ServerFiguresItem } from "../bindings";
import { figuresLine } from "../serverFigures";
import { sayText } from "../sessionState";

/** A server's CPU, memory and disk in a pane's status line (ADR-041). In a short line they are
 *  what goes first, a whole figure at a time. */
export function ServerFigures({ shown }: { shown: ServerFiguresItem | undefined }) {
  const { t, i18n } = useTranslation("shell");
  const line = figuresLine(shown, i18n.language);
  if (line === null) return null;
  return (
    <span className="session-figures" data-muted={line.muted || undefined} title={sayText(t, line.title)}>
      {line.parts.map((part) => (
        <span key={part.key} className="session-figure">
          {sayText(t, part)}
        </span>
      ))}
    </span>
  );
}
