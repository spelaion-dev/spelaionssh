import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import App from "./App";
import { commands, type SettingsState_Serialize } from "./bindings";
import "./i18n";
import "./styles.css";
import { followTheme } from "./theme";

// WebKitGTK (Linux) opens the browser's own menu (Back, Reload, Inspect…) on a right click
// anywhere the app has no menu of its own. Selected text keeps it, for copying; development
// builds keep it everywhere, for the inspector.
window.addEventListener("contextmenu", (e) => {
  if (import.meta.env.DEV || e.defaultPrevented) return;
  if (window.getSelection()?.toString()) return;
  e.preventDefault();
});

const root = document.getElementById("root");
if (!root) throw new Error("missing #root");

// The settings are read before the first render, so the window never flashes the wrong theme
// or side; the language follows the system's (i18n.ts). Without a personal folder the
// defaults apply, and the settings page says why.
void commands.getSettings().then((result) => {
  const initial: SettingsState_Serialize | null = result.status === "ok" ? result.data : null;
  followTheme(initial?.settings.theme ?? "system");
  createRoot(root).render(
    <StrictMode>
      <App initial={initial} />
    </StrictMode>,
  );
});
