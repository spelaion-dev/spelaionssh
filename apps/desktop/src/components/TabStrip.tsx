import { useTranslation } from "react-i18next";
import type { Tabs } from "../connections";
import { Icon } from "./Icons";

/** The strip of tabs, one per connection opened and one for the settings (SSH-21, SSH-48; their sessions arrive with SSH-17 and
 *  the rest of the tabs with SSH-23). It draws no tablist while there is no tab: an empty one is
 *  a list of nothing to assistive technology. */
export function TabStrip({
  tabs,
  onActivate,
  onClose,
}: {
  tabs: Tabs;
  onActivate: (id: number) => void;
  onClose: (id: number) => void;
}) {
  const { t } = useTranslation("shell");
  if (tabs.tabs.length === 0) return <div className="tab-strip" />;
  return (
    <div className="tab-strip" role="tablist" aria-label={t("tabs.label")}>
      {tabs.tabs.map((tab) => {
        const active = tab.id === tabs.active;
        const name = tab.kind === "settings" ? t("settings.title") : tab.name;
        const close = t("tabs.close", { name });
        return (
          <div key={tab.id} className="tab" data-active={active}>
            <button
              type="button"
              role="tab"
              id={`tab-${tab.id}`}
              className="tab-label"
              aria-selected={active}
              aria-controls={`tab-panel-${tab.id}`}
              tabIndex={active ? 0 : -1}
              title={name}
              onClick={() => onActivate(tab.id)}
              onAuxClick={(event) => {
                if (event.button === 1) onClose(tab.id);
              }}
            >
              <Icon name={tab.kind === "settings" ? "settings" : "session"} />
              <span className="tab-name">{name}</span>
            </button>
            <button
              type="button"
              className="icon-button tab-close"
              aria-label={close}
              title={close}
              onClick={() => onClose(tab.id)}
            >
              <Icon name="close" />
            </button>
          </div>
        );
      })}
    </div>
  );
}
