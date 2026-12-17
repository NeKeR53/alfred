/**
 * Accueil au premier démarrage, quand aucun espace n’est connu : bienvenue, l’espace de travail, les modules d’un
 * marketplace, la mémoire, quelques réglages, puis le résumé. Il se relance depuis Réglages › Général (« Revoir l’accueil »).
 * Quand le dernier espace est fermé, `ShortWelcome` n’en garde que le choix de l’espace.
 */
import { FolderOpen } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import {
  Alert,
  Button,
  Code,
  List,
  OnboardingPage,
  ProgressIndicator,
  PropertyRow,
  Stack as SocleStack,
} from "socle-ui";
import { useHarnesses } from "../../features/agent/harness/installed";
import { PROVIDER_LABEL } from "../../features/agent/harness/types";
import { describeMemory } from "../../features/memory/api";
import { useMemory } from "../../features/memory/MemorySettings";
import { openOnboarding } from "../../features/setup/Onboarding";
import { accentLabel } from "../../features/space/AppearanceSettings";
import { useT } from "../../i18n";
import { formatList } from "../../i18n/format";
import { Row, Stack, Text } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { SETTINGS_SECTION } from "../navigationLayout";
import { useShell } from "../store";
import { BasicsStep, harnessSummary } from "./BasicsStep";
import { MemoryStep } from "./MemoryStep";
import { ModulesStep } from "./ModulesStep";
import { SpaceChoice } from "./SpaceChoice";
import { closeWelcome, goToStep, useWelcome, WELCOME_STEPS, type WelcomeStep } from "./store";

/** Les quatre étapes numérotées de l’accueil ; « Bonjour » et « C’est prêt » les encadrent. */
const NUMBERED_STEPS = ["space", "modules", "memory", "basics"] as const;

/** Écran centré, hors AppShell : le gabarit `OnboardingPage` de Socle (D-581). */
function Frame({
  title,
  intro,
  step,
  children,
  onClose,
}: {
  title: string;
  intro?: ReactNode;
  step?: WelcomeStep;
  children: ReactNode;
  onClose?: () => void;
}) {
  const t = useT();
  const numbered = NUMBERED_STEPS.some((item) => item === step);
  const steps = NUMBERED_STEPS.map((id) => ({ id, title: t.welcome.steps[id] }));
  return (
    <OnboardingPage
      title={title}
      intro={intro}
      progress={
        numbered && step ? <ProgressIndicator label={t.welcome.stepsLabel} steps={steps} current={step} /> : undefined
      }
      onClose={onClose}
      closeLabel={t.welcome.close}
    >
      {children}
    </OnboardingPage>
  );
}

/**
 * Pied d’un écran : les boutons secondaires à gauche, le seul bouton principal à droite. Posé dans le contenu, car
 * les étapes le construisent autour de leur propre bouton principal.
 */
function Footer({ secondary, primary }: { secondary?: ReactNode; primary: ReactNode }) {
  return (
    <SocleStack padding={{ top: 8 }}>
      <Row justify="between">
        <Row gap="xs">{secondary}</Row>
        {primary}
      </Row>
    </SocleStack>
  );
}

const next = (step: WelcomeStep) => WELCOME_STEPS[WELCOME_STEPS.indexOf(step) + 1] ?? "ready";
const previous = (step: WelcomeStep) => WELCOME_STEPS[WELCOME_STEPS.indexOf(step) - 1] ?? "hello";

function BackButton({ step }: { step: WelcomeStep }) {
  const t = useT();
  return (
    <Button variant="subtle" onPress={() => goToStep(previous(step))}>
      {t.welcome.back}
    </Button>
  );
}

function LaterButton({ step }: { step: WelcomeStep }) {
  const t = useT();
  return (
    <Button variant="subtle" onPress={() => goToStep(next(step))}>
      {t.welcome.later}
    </Button>
  );
}

const listNames = formatList;

/** « Ouvrir Alfred » : le parcours se ferme ; le premier module importé enchaîne sur sa configuration. */
function finish() {
  const { imported } = useWelcome.getState();
  closeWelcome();
  const first = imported[0];
  if (first) {
    useShell.getState().setActiveTab(SETTINGS_SECTION, "plugins:modules");
    openOnboarding(first.id, "first");
  }
}

function ReadyStep() {
  const t = useT();
  const snapshot = useShell((state) => state.snapshot);
  const theme = useShell((state) => (state.themeFollowsSystem ? "system" : state.theme));
  const imported = useWelcome((state) => state.imported);
  const probes = useHarnesses((state) => state.probes);
  const agents = harnessSummary(probes);
  const mode =
    theme === "system" ? t.appearance.modeSystem : theme === "dark" ? t.appearance.modeDark : t.appearance.modeLight;
  const accent = snapshot?.accent ? accentLabel(t, snapshot.accent) : null;
  const names = imported.map((module) => module.name);
  const memory = useMemory().overview;

  return (
    <Frame title={t.welcome.readyTitle} intro={t.welcome.readyIntro}>
      <Stack gap="none">
        <PropertyRow
          label={t.welcome.readySpace}
          value={
            snapshot ? (
              <Stack gap="xs">
                <Text>{t.welcome.quoted(snapshot.name)}</Text>
                <Code>{snapshot.path}</Code>
              </Stack>
            ) : (
              t.welcome.none
            )
          }
        />
        <PropertyRow
          label={t.welcome.readyModules}
          value={names.length === 0 ? t.welcome.noModules : t.welcome.modulesImported(listNames(names), names.length)}
        />
        <PropertyRow label={t.welcome.readyMemory} value={memory ? describeMemory(memory) : "…"} />
        <PropertyRow label={t.welcome.readyAppearance} value={t.welcome.appearanceSummary(mode, accent)} />
        <PropertyRow
          label={t.welcome.readyAgent}
          value={
            agents.connected.length > 0
              ? t.welcome.agentsReady(
                  listNames(agents.connected.map((provider) => PROVIDER_LABEL[provider])),
                  agents.connected.length,
                )
              : agents.installed.length > 0
                ? t.welcome.agentsToConnect(listNames(agents.installed.map((provider) => PROVIDER_LABEL[provider])))
                : t.welcome.noAgent
          }
        />
      </Stack>
      {names.length > 0 ? (
        <Text tone="muted">
          {names.length > 1
            ? t.welcome.guideOthers(names[0] ?? "", listNames(names.slice(1)), names.length - 1)
            : t.welcome.guideFirst(names[0] ?? "")}
        </Text>
      ) : null}
      <Footer
        secondary={<BackButton step="ready" />}
        primary={
          <Button variant="primary" onPress={finish} autoFocus>
            {t.welcome.openAlfred}
          </Button>
        }
      />
    </Frame>
  );
}

/** Le parcours complet, du premier démarrage ou relancé depuis les Réglages. */
export function Accueil() {
  const t = useT();
  const step = useWelcome((state) => state.step);
  const active = useWelcome((state) => state.active);
  const replay = useWelcome((state) => state.replay);
  const snapshot = useShell((state) => state.snapshot);
  const startupError = useShell((state) => state.startupError);

  // Premier démarrage : le parcours reste affiché une fois l’espace ouvert, jusqu’à « Ouvrir Alfred ». Pas quand le
  // démarrage a échoué : l’accueil ne montre alors que l’erreur, et ne doit pas rester par-dessus l’espace rouvert.
  useEffect(() => {
    if (!active && !startupError) useWelcome.setState({ active: true });
  }, [active, startupError]);

  // Sans espace ouvert, les étapes suivantes n’ont rien où écrire : retour au choix de l’espace.
  const lost = !snapshot && (step === "modules" || step === "memory" || step === "basics");
  useEffect(() => {
    if (lost) goToStep("space");
  }, [lost]);

  const onClose = replay ? closeWelcome : undefined;

  if (step === "hello") {
    return (
      <Frame title={t.welcome.helloTitle} intro={t.welcome.helloIntro} onClose={onClose}>
        {startupError ? <Alert tone="danger">{startupError}</Alert> : null}
        <Footer
          primary={
            <Button variant="primary" onPress={() => goToStep("space")} autoFocus>
              {t.welcome.start}
            </Button>
          }
        />
      </Frame>
    );
  }

  if (step === "space") {
    return (
      <Frame title={t.welcome.spaceTitle} intro={t.welcome.spaceIntro} step="space" onClose={onClose}>
        <SpaceChoice
          onOpened={() => goToStep("modules")}
          extraChoice={
            snapshot
              ? {
                  title: t.welcome.keepSpace(snapshot.name),
                  description: t.welcome.keepSpaceDescription,
                  submitLabel: t.welcome.continue,
                  onSubmit: () => goToStep("modules"),
                }
              : undefined
          }
          footer={(primary) => <Footer secondary={<BackButton step="space" />} primary={primary} />}
        />
      </Frame>
    );
  }

  if (lost) return null;

  if (step === "modules") {
    return (
      <Frame title={t.welcome.modulesTitle} intro={t.welcome.modulesIntro} step="modules" onClose={onClose}>
        <ModulesStep
          onDone={() => goToStep("memory")}
          footer={(primary) => (
            <Footer
              secondary={
                <>
                  <BackButton step="modules" />
                  <LaterButton step="modules" />
                </>
              }
              primary={primary}
            />
          )}
        />
      </Frame>
    );
  }

  if (step === "memory") {
    return (
      <Frame title={t.welcome.memoryTitle} intro={t.welcome.memoryIntro} step="memory" onClose={onClose}>
        <MemoryStep
          footer={
            <Footer
              secondary={
                <>
                  <BackButton step="memory" />
                  <LaterButton step="memory" />
                </>
              }
              primary={
                <Button variant="primary" onPress={() => goToStep("basics")}>
                  {t.welcome.continue}
                </Button>
              }
            />
          }
        />
      </Frame>
    );
  }

  if (step === "basics") {
    return (
      <Frame title={t.welcome.basicsTitle} intro={t.welcome.basicsIntro} step="basics" onClose={onClose}>
        <BasicsStep
          footer={
            <Footer
              secondary={
                <>
                  <BackButton step="basics" />
                  <LaterButton step="basics" />
                </>
              }
              primary={
                <Button variant="primary" onPress={() => goToStep("ready")}>
                  {t.welcome.continue}
                </Button>
              }
            />
          }
        />
      </Frame>
    );
  }

  return <ReadyStep />;
}

/** Le dernier espace vient d’être fermé : seulement créer ou ouvrir un espace, avec les récents à portée de clic. */
export function ShortWelcome() {
  const t = useT();
  const recent = useShell((state) => state.recentSpaces);
  const openSpace = useShell((state) => state.openSpace);
  const startupError = useShell((state) => state.startupError);
  return (
    <Frame title={t.welcome.shortTitle} intro={t.welcome.shortIntro}>
      {startupError ? <Alert tone="danger">{startupError}</Alert> : null}
      <RecentList spaces={recent.slice(0, 5)} open={(path) => openSpace(path, undefined, { existing: true })} />
      <SpaceChoice footer={(primary) => <Footer primary={primary} />} />
    </Frame>
  );
}

/** Les espaces récents : une ligne par espace, « Ouvrir » au survol, Entrée ou double-clic ; un échec en encart. */
function RecentList({
  spaces,
  open,
}: {
  spaces: Array<{ path: string; name: string }>;
  open: (path: string) => Promise<void>;
}) {
  const t = useT();
  const [failure, setFailure] = useState<{ name: string; message: string } | null>(null);
  if (spaces.length === 0) return null;
  const openSpace = async (path: string) => {
    const space = spaces.find((item) => item.path === path);
    setFailure(null);
    try {
      await open(path);
    } catch (error) {
      setFailure({ name: space?.name ?? path, message: errorMessage(error) });
    }
  };
  return (
    <Stack gap="sm">
      {failure ? (
        <Alert tone="danger" title={t.welcome.notOpened(failure.name)} announce>
          {failure.message}
        </Alert>
      ) : null}
      <List
        label={t.welcome.recentSpaces}
        selectionMode="none"
        items={spaces.map((space) => ({ id: space.path, title: space.name, subtitle: space.path }))}
        onAction={(path) => void openSpace(path)}
        itemActions={(item) => [
          {
            icon: <FolderOpen size={16} aria-hidden="true" />,
            label: t.welcome.openSpaceNamed(item.title),
            onPress: () => void openSpace(item.id),
          },
        ]}
      />
    </Stack>
  );
}
