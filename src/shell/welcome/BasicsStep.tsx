import type { ReactNode } from "react";
import { Accordion, Badge, Button, Link, PageSection, Select, Separator } from "socle-ui";
import { ALL_PROVIDERS, checkHarnesses, type Probe, useHarnesses } from "../../features/agent/harness/installed";
import { PROVIDER_LABEL, type Provider } from "../../features/agent/harness/types";
import { CUSTOM, useAppearance } from "../../features/space/AppearanceSettings";
import { describeSource, useModelSource } from "../../features/space/ModelSourceSection";
import { useT } from "../../i18n";
import { Row, Stack, Text } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { openExternal } from "../../lib/native";
import { notify } from "../notifications";

/** Page d’installation de Claude Code, le premier harnais proposé. Rien ne s’installe depuis l’accueil. */
const AGENT_INSTALL_URL = "https://code.claude.com/docs/fr/setup";

/** État d’un harnais en une étiquette, comme dans Réglages › Agent. */
function HarnessBadge({ probe }: { probe: Probe | undefined }) {
  const t = useT();
  if (!probe || probe.status === "loading") return <Badge tone="pending">{t.welcome.checking}</Badge>;
  if (probe.status === "error") return <Badge>{t.welcome.unknownState}</Badge>;
  if (!probe.value.installed) return <Badge>{t.welcome.notInstalled}</Badge>;
  if (probe.value.loggedIn === false) return <Badge tone="pending">{t.welcome.notConnected}</Badge>;
  return (
    <Badge tone="success">{probe.value.loggedIn === true ? t.welcome.installedConnected : t.welcome.installed}</Badge>
  );
}

/** Harnais installés et connectés, d’après la dernière vérification. */
export function harnessSummary(probes: Partial<Record<Provider, Probe>>): {
  checking: boolean;
  installed: Provider[];
  connected: Provider[];
} {
  const checking = ALL_PROVIDERS.some((provider) => !probes[provider] || probes[provider]?.status === "loading");
  const installed = ALL_PROVIDERS.filter((provider) => {
    const probe = probes[provider];
    return probe?.status === "ready" && probe.value.installed;
  });
  const connected = installed.filter((provider) => {
    const probe = probes[provider];
    return probe?.status === "ready" && probe.value.loggedIn !== false;
  });
  return { checking, installed, connected };
}

function AgentSection() {
  const t = useT();
  const probes = useHarnesses((state) => state.probes);
  const { checking, installed } = harnessSummary(probes);
  return (
    <PageSection
      title={t.welcome.agent}
      description={t.welcome.agentDescription}
      actions={[
        {
          id: "verifier",
          label: t.welcome.checkAgain,
          primary: true,
          isDisabled: checking,
          onPress: () => void checkHarnesses(),
        },
      ]}
    >
      {checking && installed.length === 0 ? (
        <Row justify="between">
          <Text>{t.welcome.codeAgents}</Text>
          <HarnessBadge probe={undefined} />
        </Row>
      ) : installed.length > 0 ? (
        <Stack gap="xs">
          {installed.map((provider) => {
            const probe = probes[provider];
            const disconnected = probe?.status === "ready" && probe.value.loggedIn === false;
            return (
              <Stack key={provider} gap="none">
                <Row justify="between">
                  <Text>{PROVIDER_LABEL[provider]}</Text>
                  <HarnessBadge probe={probe} />
                </Row>
                {disconnected ? (
                  <Text size="meta" tone="muted">
                    {t.welcome.connectIn(PROVIDER_LABEL[provider])}
                  </Text>
                ) : null}
              </Stack>
            );
          })}
        </Stack>
      ) : (
        <Stack gap="xs">
          <Text>{t.welcome.noAgentInstalled}</Text>
          <Text tone="muted">
            {t.welcome.installHint}{" "}
            <Link onPress={() => void openExternal(AGENT_INSTALL_URL)}>{t.welcome.howToInstall}</Link>
          </Text>
        </Stack>
      )}
    </PageSection>
  );
}

/** Mode clair ou sombre et couleur d’accent, comme dans Réglages › Apparence. */
function AppearanceBlock() {
  const t = useT();
  const appearance = useAppearance();
  return (
    <PageSection title={t.welcome.appearance} description={t.welcome.appearanceDescription}>
      <Row gap="md" wrap>
        <Select
          label={t.appearance.mode}
          width="md"
          value={appearance.scheme}
          options={appearance.schemeOptions}
          onChange={(id) => id && appearance.changeScheme(id)}
        />
        {appearance.hasSpace ? (
          <Select
            label={t.appearance.accent}
            width="md"
            value={appearance.accent}
            options={appearance.accentOptions.filter((option) => option.id !== CUSTOM)}
            onChange={(id) =>
              id &&
              void appearance.changeAccent(id).catch((failure) =>
                notify({
                  title: t.welcome.accentNotChanged,
                  description: errorMessage(failure),
                  tone: "error",
                }),
              )
            }
          />
        ) : null}
      </Row>
    </PageSection>
  );
}

/** Le miroir de l’entreprise pour les modèles locaux, replié : la source en une phrase et « Modifier… ». */
function ModelSourceBlock() {
  const t = useT();
  const { source, error, edit } = useModelSource();
  return (
    <Stack gap="sm">
      <Text tone="muted">{t.welcome.modelSourceHelp}</Text>
      <Text>{error ? t.welcome.modelSourceError(error) : source ? describeSource(source) : "…"}</Text>
      <Row>
        <Button size="sm" isDisabled={!source} onPress={() => void edit()}>
          {t.welcome.editModelSource}
        </Button>
      </Row>
    </Stack>
  );
}

/**
 * Quelques réglages, sur un seul écran : apparence, agent, réseau d’entreprise (replié) et voix. Tout a une valeur
 * par défaut et s’applique tout de suite ; rien ne se télécharge ni ne s’installe ici.
 */
export function BasicsStep({ footer }: { footer: ReactNode }) {
  const t = useT();
  return (
    <>
      <Stack gap="md">
        <AppearanceBlock />
        <Separator />
        <AgentSection />
        <Separator />
        <Accordion title={t.welcome.companyNetwork}>
          <ModelSourceBlock />
        </Accordion>
        <Separator />
        <PageSection title={t.welcome.voice} description={t.welcome.voiceDescription}>
          <Text size="meta" tone="muted">
            {t.welcome.voiceLater}
          </Text>
        </PageSection>
      </Stack>
      {footer}
    </>
  );
}
