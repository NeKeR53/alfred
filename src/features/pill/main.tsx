/**
 * Entrée des fenêtres flottantes (`pill.html`) : la pastille et le calque « Montre-moi ». Un bundle à part, sans la
 * coquille : la fenêtre s’ouvre vite et ne charge que ce qu’elle montre. Le cœur dit le rôle de la fenêtre par
 * `window.__ALFRED_FLOATING__` (script d’initialisation) ; `?role=overlay` le remplace hors de l’app, pour l’essai.
 * L’apparence est la dernière connue (cache partagé avec la fenêtre principale), puis celle du cœur. L’accent suit
 * l’espace ouvert dès qu’il change (`accent.ts`), et le mode clair ou sombre aussi (`mode.ts`).
 */
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { SocleProvider } from "socle-ui";
import "socle-ui/base.css";
import "socle-ui/styles.css";
import { useAppearanceStore } from "../../shell/appearance";
import { rootErrorOptions } from "../../shell/rootErrors";
import { soclePlatform, socleStorageKey } from "../../shell/socle";
import { useSpaceAccent } from "./accent";
import { closePreview } from "./core";
import { followMode } from "./mode";
import { OverlayWindow } from "./OverlayWindow";
import { PillWindow } from "./PillWindow";
import { giveUp } from "./reading/veil";
import { escapePill } from "./store";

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

function Root({ role }: { role: "pill" | "overlay" }) {
  const theme = useAppearanceStore((state) => state.theme);
  const locale = useAppearanceStore((state) => state.locale);
  const textScale = useAppearanceStore((state) => state.textScale);
  const accent = useSpaceAccent();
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
followMode();
void useAppearanceStore.getState().load();

// Échap ferme aussi quand le focus n’est dans aucun composant (fenêtre tout juste activée) : la carte, la pastille et
// le calque traitent d’abord la touche eux-mêmes.
window.addEventListener("keydown", (event) => {
  if (event.key !== "Escape" || event.defaultPrevented) return;
  if (role === "pill") escapePill();
  else void closePreview().catch((error: unknown) => console.warn("Calque non fermé :", error));
});

const root = document.getElementById("root");
if (root) {
  createRoot(root, {
    ...rootErrorOptions,
    // React a tout retiré de la page : dans la grande vue, il ne resterait que le fond flou.
    onUncaughtError: (error, info) => {
      rootErrorOptions.onUncaughtError?.(error, info);
      if (role === "overlay") giveUp("render", error);
    },
  }).render(
    <StrictMode>
      <Root role={role} />
    </StrictMode>,
  );
}
