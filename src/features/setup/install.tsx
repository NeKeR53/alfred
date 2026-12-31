/**
 * Installation d’un module en un clic, depuis Réglages → Extensions → Modules, la fenêtre d’un marketplace ou la
 * fenêtre d’un module proposé : pas de fenêtre d’accès ni de détail. Le panneau « Installation en cours » s’affiche
 * tout de suite ; à la fin, l’onboarding du module s’ouvre de lui-même. Un échec le dit dans le panneau, avec
 * « Réessayer » ; le module reste alors non installé.
 *
 * Chemin de chargement :
 * - premier affichage : le panneau s’ouvre au clic, sans rien lire ;
 * - arrière-plan : `marketplace.install` (git, disque, réseau, dans le cœur) ; la ligne du catalogue passe à
 *   « installé » dès la réponse, sans attendre la relecture du catalogue ;
 * - requêtes : une seule, `marketplace.install` ; une deuxième installation attend la fin de la première ;
 * - panne : le message du cœur dans un encart du panneau ; un cœur qui ne répond pas laisse le panneau fermable, et
 *   l’installation finie plus tard le dit par une notification qui ouvre l’onboarding.
 */
import { Alert, Button, Modal, ProgressBar } from "socle-ui";
import { create } from "zustand";
import { messages, useT } from "../../i18n";
import { Stack, Text } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { notify } from "../../shell/notifications";
import { type CatalogEntry, moduleActions, useModules } from "../moduleStore/api";
import { openOnboarding } from "./onboardingStore";

interface InstallState {
  /** Module en cours d’installation (ou dont l’installation a échoué), sinon `null`. */
  entry: CatalogEntry | null;
  failure: string | null;
  /** Le panneau est affiché ; fermé pendant l’installation, la fin se dit par une notification. */
  shown: boolean;
}

export const useInstall = create<InstallState>(() => ({ entry: null, failure: null, shown: false }));

const nameOf = (entry: CatalogEntry) => entry.module.name || entry.module.id;

/**
 * Installe le module d’un catalogue : panneau tout de suite, puis l’onboarding à la fin. La promesse se termine avec
 * l’installation (réussie ou non) : le bouton qui l’a lancée montre son attente jusque-là.
 */
export async function installModule(entry: CatalogEntry): Promise<void> {
  const running = useInstall.getState();
  if (running.entry && !running.failure) {
    useInstall.setState({ shown: true });
    return;
  }
  useInstall.setState({ entry, failure: null, shown: true });
  try {
    await moduleActions.install(entry.marketplace.id, entry.module.id, entry.module.version);
  } catch (failure) {
    useInstall.setState({ failure: errorMessage(failure), shown: true });
    return;
  }
  // Effet visible tout de suite : la ligne passe à « installé » sans attendre la relecture du catalogue.
  useModules.setState((state) => ({
    catalog: state.catalog?.map((candidate) =>
      candidate.key === entry.key
        ? { ...candidate, module: { ...candidate.module, installed: entry.module.version ?? "" } }
        : candidate,
    ),
  }));
  const { shown } = useInstall.getState();
  useInstall.setState({ entry: null, failure: null, shown: false });
  if (shown) {
    openOnboarding(entry.module.id, "first");
    return;
  }
  const t = messages().setup.install;
  notify({
    title: t.installed(nameOf(entry)),
    tone: "success",
    action: { label: t.configure, run: () => openOnboarding(entry.module.id, "first") },
  });
}

/** Panneau de l’installation, monté une fois dans l’app avec l’onboarding ; rien tant qu’aucune ne se montre. */
export function InstallPanel() {
  const entry = useInstall((state) => state.entry);
  const failure = useInstall((state) => state.failure);
  const shown = useInstall((state) => state.shown);
  const t = useT().setup.install;
  if (!entry || !shown) return null;
  const name = nameOf(entry);
  const close = () => {
    if (failure) useInstall.setState({ entry: null, failure: null, shown: false });
    else useInstall.setState({ shown: false });
  };
  return (
    <Modal
      isOpen
      size="sm"
      title={t.title(name)}
      description={entry.marketplace.name}
      onOpenChange={(open) => {
        if (!open) close();
      }}
      footer={
        failure ? (
          <>
            <Button onPress={close}>{t.close}</Button>
            <Button variant="primary" onPress={() => void installModule(entry)}>
              {t.retry}
            </Button>
          </>
        ) : (
          <Button onPress={close}>{t.background}</Button>
        )
      }
    >
      {failure ? (
        <Alert announce tone="danger" title={t.failed(name)}>
          {failure}
        </Alert>
      ) : (
        <Stack gap="md">
          <ProgressBar label={t.installing(name)} />
          <Text tone="muted">{t.next}</Text>
        </Stack>
      )}
    </Modal>
  );
}
