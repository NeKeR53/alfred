// En premier, avant react-dom : rendus par composant et relevés du moniteur de performance (Ctrl+K).
import "./shell/performance/reactRenderTracker";
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { SocleProvider } from "socle-ui";
import "socle-ui/base.css";
import "socle-ui/styles.css";
import { App } from "./App";
import { accentColor } from "./runtime/accent";
import { bindDevtoolsShortcut } from "./shell/devtools";
import { bindRefreshShortcut } from "./shell/refreshShortcut";
import { rootErrorOptions } from "./shell/rootErrors";
import { notifications, soclePlatform, socleStorageKey, useWindowControls, useWindowFullscreen } from "./shell/socle";
import { useShell } from "./shell/store";

/** Racine : `SocleProvider` reçoit l’accent de l’espace ouvert, comme le cadre de chaque page. */
function Root() {
  const accent = useShell((state) => accentColor(state.snapshot?.accent));
  const fullscreen = useWindowFullscreen();
  const windowControls = useWindowControls();
  return (
    <SocleProvider
      accent={accent}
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

bindDevtoolsShortcut();
bindRefreshShortcut();

const root = document.getElementById("root");
if (root) {
  createRoot(root, rootErrorOptions).render(
    <StrictMode>
      <Root />
    </StrictMode>,
  );
}
