// En premier, avant react-dom : rendus par composant et relevés du moniteur de performance (Ctrl+K).
import "./shell/performance/reactRenderTracker";
import { StrictMode } from "react";
import { SocleProvider } from "socle-ui";
import "socle-ui/base.css";
import "socle-ui/styles.css";
import { App } from "./App";
import { accentColor } from "./runtime/accent";
import { useAppearanceStore } from "./shell/appearance";
import { bindDevtoolsShortcut } from "./shell/devtools";
import { createWindowRoot } from "./shell/lastResort";
import { bindRefreshShortcut } from "./shell/refreshShortcut";
import { notifications, soclePlatform, socleStorageKey, useWindowControls, useWindowFullscreen } from "./shell/socle";
import { useShell } from "./shell/store";

/**
 * Racine : `SocleProvider` reçoit l’accent de l’espace ouvert, puis le thème, la langue et la taille du texte choisis
 * par l’utilisateur, comme le cadre de chaque page. L’accent d’un espace passe avant celui du thème.
 */
function Root() {
  const accent = useShell((state) => accentColor(state.snapshot?.accent));
  const theme = useAppearanceStore((state) => state.theme);
  const locale = useAppearanceStore((state) => state.locale);
  const textScale = useAppearanceStore((state) => state.textScale);
  const fullscreen = useWindowFullscreen();
  const windowControls = useWindowControls();
  return (
    <SocleProvider
      accent={accent}
      {...(theme ? { theme } : {})}
      locale={locale}
      textScale={textScale}
      color="tinted"
      density="desktop"
      platform={soclePlatform()}
      isFullscreen={fullscreen}
      {...(windowControls ? { windowControls } : {})}
      storageKey={socleStorageKey}
      notifications={notifications}
    >
      <App />
    </SocleProvider>
  );
}

// La dernière apparence connue est déjà à l’écran ; celle du cœur la remplace dès qu’elle arrive.
void useAppearanceStore.getState().load();
bindDevtoolsShortcut();
bindRefreshShortcut();

performance.mark("script");
new MutationObserver((_, observer) => {
  if (!document.querySelector('[role="treegrid"]')) return;
  observer.disconnect();
  requestAnimationFrame(() => setTimeout(() => performance.mark("menu")));
}).observe(document.documentElement, { childList: true, subtree: true });
const root = document.getElementById("root");
if (root) {
  createWindowRoot(root).render(
    <StrictMode>
      <Root />
    </StrictMode>,
  );
}
