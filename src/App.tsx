import "./app/register";
import { lazy, Suspense, useEffect } from "react";
import { ErrorBoundary, Stack } from "socle-ui";
import { AppShell } from "./app/AppShell";
import { CommandPalette } from "./app/CommandPalette";
import { PageWindow, pageWindowReference } from "./app/PageWindow";
import { usePerformanceMonitor } from "./app/PerformanceMonitorHost";
import { ShellServices, useSpaceCatchUp } from "./app/services";
import { AgentPage, AgentTopBarActions, ConversationTracking, useAgentTitle } from "./features/agent/AgentPage";
import { isAgentsWindow, serveAgentsWindow } from "./features/agent/agentsWindow";
import { useAgentDetailOpen, useAgentDetailTabs } from "./features/agent/conversationViews";
import { checkHarnesses, useInstalledProviders } from "./features/agent/harness";
import { ModuleAgentDetail, ModuleAgentPage } from "./features/agent/ModuleAgentPage";
import { AgentPanel, bindPageAi } from "./features/agent/pageAgent";
import { openThread } from "./features/agent/threadActions";
import { UiFixTool } from "./features/agent/uiFix";
import { useAgentZone } from "./features/agentPanel/agentZone";
import { bindAutomationAgents } from "./features/automations/agentRuns";
import { bindAutomationAlerts } from "./features/automations/supervision";
import { useModuleUpdates } from "./features/modules/useModuleUpdates";
import { bindPillAgent } from "./features/pill/agentBridge";
import { bindAgentNotify } from "./features/pill/agentNotify";
import { bindBellCount } from "./features/pill/bell";
import { buildSettingsTabs } from "./features/settings/tabs";
import { OnboardingHost } from "./features/setup/Onboarding";
import { useT } from "./i18n";
import { useNewConversationShortcut } from "./shell/newConversationShortcut";
import { isSecondaryWindow } from "./shell/pageWindowMode";
import { useShortcuts } from "./shell/shortcuts";
import { startScreen } from "./shell/startScreen";
import { useShell } from "./shell/store";
import type { AgentPageRenderer } from "./shell/types";
import { useWelcome } from "./shell/welcomeStore";

// Accueil du premier lancement : chargé seulement quand il s’affiche.
const Accueil = lazy(() => import("./app/welcome/Accueil").then((m) => ({ default: m.Accueil })));
const ShortWelcome = lazy(() => import("./app/welcome/Accueil").then((m) => ({ default: m.ShortWelcome })));

const agentPages: AgentPageRenderer = {
  main: (page, shown) => <ModuleAgentPage key={page.reference} page={page} shown={shown} />,
  detail: (page) => <ModuleAgentDetail key={page.reference} page={page} />,
};

/** Ctrl+N : le fil d’Alfred (AP-15). Hors du composant : une fonction stable, sans dépendance. */
const talkToAlfred = () =>
  void openThread().catch((error: unknown) => console.warn("Fil d’Alfred non ouvert :", error));

export function App() {
  const snapshot = useShell((state) => state.snapshot);
  const start = useShell((state) => state.start);
  const firstRun = useShell((state) => state.recentSpaces.length === 0);
  // Le démarrage est fini quand l’app a répondu (ou échoué) : avant, la liste des espaces récents est encore vide.
  const started = useShell((state) => state.info !== null || state.startupError !== null);
  const welcoming = useWelcome((state) => state.active);
  useSpaceCatchUp();
  useEffect(() => {
    bindPageAi();
    // Les passages agentiques des automatisations partent des fenêtres qui font tourner les conversations : la
    // fenêtre principale et celle des agents (jamais une fenêtre de page).
    if (!pageWindowReference()) {
      bindAutomationAgents();
      // Les messages de la pastille aussi (conversation « Pastille » de l’agent Alfred).
      bindPillAgent();
    }
    // La cloche porte le même nombre que l’icône d’Alfred, dans toutes les fenêtres.
    bindBellCount();
    // Les fenêtres secondaires affichent et pilotent les conversations de la fenêtre principale.
    if (!isSecondaryWindow()) {
      serveAgentsWindow().catch((error: unknown) => console.warn("Échange entre fenêtres :", error));
      // Les notifications demandées par un agent (`alfred notify`, AP-14) : une seule fenêtre les montre.
      bindAgentNotify();
      // Les alertes des automatisations (A-32) : un échec prévient toujours, une seule fenêtre le montre.
      bindAutomationAlerts();
    }
    void start();
    // Illisibles, les raccourcis par défaut servent ; en changer un relit d’abord les autres.
    useShortcuts
      .getState()
      .load()
      .catch((error: unknown) => console.warn("Raccourcis non lus :", error));
    // Quels agents sont installés : un agent absent n’est proposé nulle part.
    void checkHarnesses();
  }, [start]);
  const installed = useInstalledProviders();
  // L’entrée Agent n’apparaît qu’une fois la vérification faite, et seulement si un agent est installé.
  const agentAvailable = installed === null ? null : installed.length > 0;

  // Les données des modules se lisent dès l’ouverture : le menu des Réglages dit ce qui attend, sans rien relire.
  useModuleUpdates();
  const agentZone = useAgentZone();
  const agentTitle = useAgentTitle();
  const agentDetailOpen = useAgentDetailOpen();
  const agentDetailTabs = useAgentDetailTabs();
  const t = useT();
  const tabs = buildSettingsTabs(t);
  const screen = startScreen({ started, welcoming, snapshotOpen: snapshot !== null, firstRun });
  // Raccourci et moniteur de la fenêtre principale seulement, une fois l’espace ouvert (ni accueil, ni fenêtre
  // détachée). Des hooks, pas des composants hôtes vides : rien de plus n’est monté sur chaque page.
  const mainShell = snapshot !== undefined && !isAgentsWindow() && !pageWindowReference() && screen === "shell";
  // « Parler à Alfred » (AP-15) : le fil d’Alfred, plus de nouvelle conversation.
  useNewConversationShortcut(mainShell && agentAvailable ? talkToAlfred : undefined);
  const monitor = usePerformanceMonitor();

  if (snapshot === undefined) return null;
  // Fenêtre Agent détachée : la page Agent seule ; ses conversations sont celles de la fenêtre principale.
  if (isAgentsWindow()) {
    return (
      <>
        <Stack height="window">
          <ErrorBoundary>
            <AgentPage detached />
          </ErrorBoundary>
        </Stack>
        <ShellServices />
      </>
    );
  }
  // Fenêtre de page : la page seule, avec les demandes du backend (accès, fonctions) traitées ici aussi.
  const windowPage = pageWindowReference();
  if (windowPage) {
    return (
      <>
        <PageWindow
          reference={windowPage}
          renderAgentPanel={(conversation, close) => <AgentPanel conversationId={conversation} onClose={close} />}
          renderAgentPage={agentPages}
          renderPageTools={(page, container) => <UiFixTool key={page.reference} page={page} container={container} />}
        />
        <ShellServices />
      </>
    );
  }
  // Accueil complet : au premier démarrage (aucun espace connu), ou relancé depuis Réglages › Général. Il reste
  // affiché après l’ouverture de l’espace, jusqu’à « Ouvrir Alfred ». Le dernier espace fermé : la version courte.
  if (screen === "loading") return null;
  if (screen === "welcome")
    return (
      <Suspense fallback={null}>
        <Accueil />
      </Suspense>
    );
  if (screen === "short-welcome")
    return (
      <Suspense fallback={null}>
        <ShortWelcome />
      </Suspense>
    );
  return (
    <>
      <AppShell
        agent={<AgentPage />}
        agentTitle={agentTitle}
        agentActions={<AgentTopBarActions />}
        agentDetail={<ConversationTracking withList={false} />}
        agentDetailOpen={agentDetailOpen}
        agentDetailTabs={agentDetailTabs}
        agentZone={agentZone}
        agentAvailable={agentAvailable}
        settingsTabs={tabs}
        renderAgentPanel={(conversation, close) => <AgentPanel conversationId={conversation} onClose={close} />}
        renderAgentPage={agentPages}
        renderPageTools={(page, container) => <UiFixTool key={page.reference} page={page} container={container} />}
      />
      <ShellServices />
      <CommandPalette />
      {monitor}
      <OnboardingHost />
    </>
  );
}
