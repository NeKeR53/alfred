/**
 * Entrée des fenêtres flottantes (`pill.html`) : la pastille et le calque « Montre-moi ». Un bundle à part, sans la
 * coquille : la fenêtre s’ouvre vite et ne charge que ce qu’elle montre. Le cœur dit le rôle de la fenêtre par
 * `window.__ALFRED_FLOATING__` (script d’initialisation) ; `?role=overlay` le remplace hors de l’app, pour l’essai.
 * L’apparence est la dernière connue (cache partagé avec la fenêtre principale), puis celle du cœur.
 */
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { SocleProvider } from "socle-ui";
import "socle-ui/base.css";
import "socle-ui/styles.css";
import { accentColor } from "../../runtime/accent";
import { useAppearanceStore } from "../../shell/appearance";
import { rootErrorOptions } from "../../shell/rootErrors";
import { soclePlatform, socleStorageKey } from "../../shell/socle";
import { hideActivities, useActivities } from "./activities";
import { dismissPill, previewAction } from "./api";
import { OverlayWindow } from "./OverlayWindow";
import { PillWindow } from "./PillWindow";
import { usePill } from "./store";

declare global {
  interface Window {
    __ALFRED_FLOATING__?: "pill" | "overlay";
  }
}

/** Rôle de la fenêtre : posé par le cœur, sinon lu dans l’adresse (essai hors de l’app). */
export function floatingRole(): "pill" | "overlay" {
  if (window.__ALFRED_FLOATING__) return window.__ALFRED_FLOATING__;
  return new URLSearchParams(window.location.search).get("role") === "overlay" ? "overlay" : "pill";
}

/**
 * Accent de l’espace ouvert, lu dans le dernier espace connu de la fenêtre principale (`alfred.start`, même origine) :
 * la pastille prend la couleur de l’app sans charger sa coquille. Illisible : l’accent du thème.
 */
function lastAccent(): string | undefined {
  try {
    const cached = JSON.parse(localStorage.getItem("alfred.start") ?? "null") as { snapshot?: { accent?: unknown } };
    return accentColor(typeof cached?.snapshot?.accent === "string" ? cached.snapshot.accent : undefined);
  } catch (error) {
    console.warn("Dernier espace connu illisible, accent du thème :", error);
    return undefined;
  }
}

function Root({ role }: { role: "pill" | "overlay" }) {
  const theme = useAppearanceStore((state) => state.theme);
  const locale = useAppearanceStore((state) => state.locale);
  const textScale = useAppearanceStore((state) => state.textScale);
  const accent = lastAccent();
  return (
    <SocleProvider
      {...(accent ? { accent } : {})}
      {...(theme ? { theme } : {})}
      locale={locale}
      textScale={textScale}
      color="tinted"
      density="desktop"
      platform={soclePlatform()}
      storageKey={socleStorageKey}
    >
      {role === "overlay" ? <OverlayWindow /> : <PillWindow />}
    </SocleProvider>
  );
}

const role = floatingRole();
void useAppearanceStore.getState().load();

// Échap ferme aussi quand le focus n’est dans aucun composant (fenêtre tout juste activée) : la carte, la pastille et
// le calque traitent d’abord la touche eux-mêmes.
window.addEventListener("keydown", (event) => {
  if (event.key !== "Escape" || event.defaultPrevented) return;
  // Seule l’activité se montre (AP-10) : Échap replie sa liste, puis la cache jusqu’à la prochaine activité.
  const { view } = usePill.getState();
  const activities = useActivities.getState();
  if (role === "pill" && view.phase.kind === "closed" && !view.question && activities.view.shown) {
    if (activities.expanded) activities.setExpanded(false);
    else void hideActivities().catch((error: unknown) => console.warn("Activités non cachées :", error));
    return;
  }
  void (role === "overlay" ? previewAction("close") : dismissPill()).catch((error: unknown) =>
    console.warn("Pastille non fermée :", error),
  );
});

const root = document.getElementById("root");
if (root) {
  createRoot(root, rootErrorOptions).render(
    <StrictMode>
      <Root role={role} />
    </StrictMode>,
  );
}
