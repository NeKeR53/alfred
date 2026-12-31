/** Contexte d’une page tel que son cadre le lit (`usePageContext`). */

import { useAppearanceStore } from "./appearance";
import { declaredReference, type FrameIdentity } from "./frameIdentity";
import { selectionOf } from "./frameSelection";
import { SECTION_ZONE } from "./menuZones";
import { pageWindowParams, pageWindowReference } from "./pageWindowMode";
import { useShell } from "./store";

/**
 * Entrée du menu ouverte dans la page (ou dans la page d’un panneau) : `usePageContext().entry`, avec la section créée
 * qui la porte (`menu.addSection`), s’il y a lieu.
 */
function entryOf(identity: FrameIdentity): { id: string; label: string; section?: string } | null {
  if (identity.kind === "function") return null;
  const opened = useShell.getState().activeEntry[identity.host ?? identity.reference];
  if (!opened) return null;
  const section = opened.zone.startsWith(SECTION_ZONE) ? opened.zone.split("/").slice(1).join("/") : undefined;
  return section ? { id: opened.id, label: opened.label, section } : { id: opened.id, label: opened.label };
}

/** Paramètres de la fenêtre ouverte sur un élément précis, pour sa page et son panneau ; ailleurs `null`. */
function paramsOf(identity: FrameIdentity): Record<string, unknown> | null {
  if (identity.kind === "function") return null;
  const shown = pageWindowReference();
  return shown && shown === (identity.host ?? identity.reference) ? pageWindowParams() : null;
}

export function frameContext(identity: FrameIdentity) {
  const { theme, snapshot } = useShell.getState();
  const appearance = useAppearanceStore.getState();
  const reference = declaredReference(identity);
  const [module, page] = reference.split("/");
  return {
    reference,
    module,
    page,
    instance: identity.instance ?? null,
    accounts: identity.accounts ?? {},
    kind: identity.kind,
    surface: snapshot?.settingsPages.some((page) => page.reference === identity.reference) ? "settings" : "section",
    theme,
    accent: snapshot?.accent ?? null,
    // Thème, langue et taille du texte de l’utilisateur : le cadre les passe à son `SocleProvider` (pageHost.tsx).
    locale: appearance.locale,
    textScale: appearance.textScale,
    socleTheme: appearance.theme ?? null,
    selection: identity.selection ? identity.selection.value : identity.host ? selectionOf(identity.host) : null,
    entry: entryOf(identity),
    params: paramsOf(identity),
    view:
      identity.kind !== "function" && identity.view
        ? { id: identity.view.id, label: identity.view.label, params: identity.view.params }
        : null,
    conversation: identity.conversation ? { id: identity.conversation } : null,
  };
}
