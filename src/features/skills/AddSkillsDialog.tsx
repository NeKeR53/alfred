/**
 * « Ajouter des skills » : APM (Agent Package Manager) télécharge des skills depuis un marketplace de skills ou
 * l’adresse d’un dépôt. Le parcours accompagne chaque étape : APM absent → l’installer d’un clic ; une source, avec
 * exemples ; un dépôt privé → un jeton, testé aussitôt et rangé dans le coffre. Un skill installé arrive inactif.
 *
 * Chemin de chargement : la fenêtre s’ouvre tout de suite ; l’état d’APM (lecture locale) puis les catalogues (cache
 * d’APM, réseau seulement s’il manque) arrivent ensuite. Une erreur reste affichée dans la fenêtre, avec le texte
 * d’APM. Pendant un travail d’APM, la fenêtre ne se ferme pas, mais « Annuler » l’arrête tout de suite (APM ou uv et
 * leurs descendants) : la fenêtre redevient fermable. Le cœur arrête aussi APM passé son délai.
 */
import { Download, ExternalLink, KeyRound, Plus } from "lucide-react";
import { type FormEvent, useEffect, useState } from "react";
import { Alert, Button, List, Modal, SearchInput, SegmentedControl, Select, Spinner, TextInput } from "socle-ui";
import { messages, useT } from "../../i18n";
import { Row, Stack, Text } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { openExternal } from "../../lib/native";
import { type ApmHost, type ApmInstalled, type ApmStatus, apmApi, startApm, useApm } from "./apm";
import { openSkill } from "./model";

const icon = { size: 16, "aria-hidden": true } as const;

type Mode = "marketplace" | "repo";

export interface Outcome {
  tone: "success" | "danger" | "warning" | "info";
  title: string;
  text: string;
  skill?: string;
}

/** Une ligne par skill proposé : `<plugin>@<marketplace>`, et le skill choisi. */
interface Offer {
  id: string;
  title: string;
  subtitle: string;
  meta: string;
  install: string;
  skill: string;
}

function installedOutcome(source: string, result: ApmInstalled): Outcome {
  const t = messages().skills;
  if (!result.skills.length) return { tone: "warning", title: t.nothingNew, text: t.alreadyInstalled(source) };
  const names = result.skills.join(", ");
  const hidden = result.hidden.length ? t.hidden(result.hidden.join(", ")) : "";
  return {
    tone: "success",
    title: t.installed(names, result.skills.length),
    text: t.installedText(result.skills.length, hidden),
    skill: result.skills[0],
  };
}

export function failedOutcome(error: unknown): Outcome {
  const detail = (error as { detail?: { scan?: boolean; cancelled?: boolean } } | undefined)?.detail;
  const t = messages().skills;
  if (detail?.cancelled) return { tone: "info", title: t.cancelled, text: errorMessage(error) };
  return detail?.scan
    ? { tone: "danger", title: t.scanRefused, text: t.scanRefusedText(errorMessage(error)) }
    : { tone: "danger", title: t.installFailed, text: errorMessage(error) };
}

/** Jeton d’un dépôt privé : testé auprès de l’hébergeur, puis rangé dans le coffre et donné à APM. */
function TokenFields({ busy }: { busy: boolean }) {
  const tokens = useApm((state) => state.status?.tokens);
  const t = useT().skills;
  const [host, setHost] = useState<ApmHost>("github");
  const [token, setToken] = useState("");
  const [saving, setSaving] = useState(false);
  const [result, setResult] = useState<{ ok: boolean; text: string }>();
  const current = tokens?.[host];
  const save = async () => {
    setSaving(true);
    setResult(undefined);
    const attempt = async () => {
      await apmApi.setToken(host, token.trim());
      setToken("");
      setResult({ ok: true, text: t.tokenSaved(current?.label ?? "") });
      void useApm.getState().loadStatus();
    };
    await attempt().catch((error) => {
      setResult({ ok: false, text: errorMessage(error) });
    });
    setSaving(false);
  };
  return (
    <Stack gap="sm">
      <Text tone="muted">{t.privateRepo}</Text>
      <Select
        label={t.host}
        isRequired
        value={host}
        onChange={(id) => id && setHost(id as ApmHost)}
        options={(["github", "gitlab", "ado"] as const).map((id) => ({
          id,
          label: `${tokens?.[id].label ?? id}${tokens?.[id].saved ? t.tokenStored : ""}`,
        }))}
      />
      <TextInput
        label={t.token}
        type="password"
        value={token}
        onChange={setToken}
        autoComplete="off"
        description={t.tokenHints[host]}
      />
      <Row gap="sm" wrap>
        <Button
          icon={<KeyRound {...icon} />}
          onPress={() => void save()}
          isPending={saving}
          isDisabled={busy || !token.trim()}
        >
          {t.testAndSave}
        </Button>
        <Button
          icon={<ExternalLink {...icon} />}
          isDisabled={!current}
          onPress={() => current && void openExternal(current.createUrl)}
        >
          {t.createToken}
        </Button>
      </Row>
      {result ? (
        <Alert announce tone={result.ok ? "success" : "danger"}>
          {result.text}
        </Alert>
      ) : null}
    </Stack>
  );
}

/** Quel APM sert, et sa version : « APM 0.40.1 · APM de ce poste · /usr/local/bin/apm ». */
export function apmLine(status: ApmStatus): string {
  const origins = messages().skills.apmOrigins;
  return [`APM ${status.version ?? ""}`.trim(), status.origin ? origins[status.origin] : null, status.path]
    .filter(Boolean)
    .join(" · ");
}

export function AddSkillsDialog({ onClose }: { onClose: () => void }) {
  const status = useApm((state) => state.status);
  const failure = useApm((state) => state.failure);
  const marketplaces = useApm((state) => state.marketplaces);
  const marketsFailure = useApm((state) => state.marketplacesFailure);
  const [mode, setMode] = useState<Mode>("marketplace");
  const [market, setMarket] = useState<string | null>(null);
  const [search, setSearch] = useState("");
  const [repo, setRepo] = useState("");
  const [skills, setSkills] = useState("");
  const [newMarket, setNewMarket] = useState("");
  const [apmPath, setApmPath] = useState("");
  const [busy, setBusy] = useState<string>();
  const [cancelling, setCancelling] = useState(false);
  const [outcome, setOutcome] = useState<Outcome>();
  const [picked, setPicked] = useState<Set<string>>(new Set());
  const t = useT().skills;

  useEffect(() => startApm(), []);
  useEffect(() => {
    if (status?.installed && marketplaces === undefined) void useApm.getState().loadMarketplaces();
  }, [status?.installed, marketplaces]);

  const chosen = marketplaces?.find((candidate) => candidate.name === market) ?? marketplaces?.[0];
  const words = search.trim().toLowerCase();
  const offers: Offer[] = (chosen?.plugins ?? [])
    .flatMap((plugin) =>
      plugin.skills.map((skill) => ({
        id: `${plugin.name}/${skill}`,
        title: skill,
        subtitle: plugin.description ?? "",
        meta: plugin.name,
        install: plugin.install,
        skill,
      })),
    )
    .filter((offer) => !words || `${offer.title} ${offer.subtitle} ${offer.meta}`.toLowerCase().includes(words));

  const run = async (key: string, work: () => Promise<Outcome | undefined>) => {
    setBusy(key);
    setOutcome(undefined);
    try {
      const result = await work();
      if (result) setOutcome(result);
    } catch (error) {
      setOutcome(failedOutcome(error));
    }
    setBusy(undefined);
    setCancelling(false);
  };
  const cancel = () => {
    setCancelling(true);
    apmApi.cancel().catch((error: unknown) => {
      setCancelling(false);
      setOutcome({ tone: "danger", title: t.cancelFailed, text: errorMessage(error) });
    });
  };

  const setup = () =>
    run("setup", async () => {
      await apmApi.setup();
      await useApm.getState().loadStatus();
      return { tone: "success", title: t.apmInstalled, text: t.apmInstalledText };
    });
  const submitPath = (event?: FormEvent) => {
    event?.preventDefault();
    const path = apmPath.trim();
    if (!path) return;
    void run("path", async () => {
      await apmApi.setPath(path);
      await useApm.getState().loadStatus();
      return { tone: "success", title: t.apmFound, text: t.apmInstalledText };
    });
  };
  const install = (source: string, names: string[]) =>
    run(`install:${source}:${names.join(",")}`, async () =>
      installedOutcome(source, await apmApi.install(source, names)),
    );
  /** Les skills cochés, groupés par paquet : un appel à APM par paquet. */
  const installPicked = () => {
    const bySource = new Map<string, string[]>();
    for (const offer of offers.filter((candidate) => picked.has(candidate.id)))
      bySource.set(offer.install, [...(bySource.get(offer.install) ?? []), offer.skill]);
    void run("install:picked", async () => {
      const results: ApmInstalled = { skills: [], hidden: [] };
      for (const [source, names] of bySource) {
        const result = await apmApi.install(source, names);
        results.skills.push(...result.skills);
        results.hidden.push(...result.hidden);
      }
      setPicked(new Set());
      return installedOutcome(chosen?.name ?? "", results);
    });
  };
  const addMarket = (event?: FormEvent) => {
    event?.preventDefault();
    const source = newMarket.trim();
    if (!source) return;
    void run("market", async () => {
      const list = await apmApi.addMarketplace(source);
      setNewMarket("");
      setMarket(list[list.length - 1]?.name ?? null);
      return undefined;
    });
  };
  const installRepo = (event?: FormEvent) => {
    event?.preventDefault();
    const source = repo.trim();
    if (!source) return;
    const names = skills
      .split(",")
      .map((name) => name.trim())
      .filter(Boolean);
    void install(source, names);
  };

  let body: React.ReactNode;
  if (status === undefined) {
    body = failure ? (
      <Alert tone="danger" action={{ label: t.retry, onPress: () => void useApm.getState().loadStatus() }}>
        {failure}
      </Alert>
    ) : (
      <Row gap="sm">
        <Spinner size="sm" label={t.readingApm} />
        <Text tone="muted">{t.readingApmText}</Text>
      </Row>
    );
  } else if (!status.installed) {
    body = (
      <Stack gap="md">
        <Text>{t.apmIntro}</Text>
        <form onSubmit={submitPath}>
          <Stack gap="md">
            <TextInput
              label={t.apmPath}
              value={apmPath}
              onChange={setApmPath}
              placeholder={navigator.userAgent.includes("Windows") ? "C:\\…\\apm.exe" : "/usr/local/bin/apm"}
              description={t.apmPathHint}
              autoComplete="off"
            />
            <Row gap="sm">
              <Button type="submit" variant="primary" isPending={busy === "path"} isDisabled={!apmPath.trim()}>
                {t.useThisApm}
              </Button>
            </Row>
          </Stack>
        </form>
        {status.uv ? null : <Alert tone="warning">{t.uvMissing}</Alert>}
        <Row gap="sm">
          <Button
            variant="subtle"
            icon={<Download {...icon} />}
            onPress={() => void setup()}
            isPending={busy === "setup"}
            isDisabled={!status.uv}
          >
            {t.installApm}
          </Button>
        </Row>
      </Stack>
    );
  } else {
    body = (
      <Stack gap="md">
        <Text tone="muted">{apmLine(status)}</Text>
        {status.tooOld ? (
          <Alert tone="warning" title={t.apmTooOld}>
            {t.apmTooOldText(status.version ?? "", status.minimum ?? "")}
          </Alert>
        ) : null}
        <SegmentedControl
          label={t.source}
          value={mode}
          onChange={(value) => setMode(value as Mode)}
          options={[
            { value: "marketplace", label: t.sourceMarketplace },
            { value: "repo", label: t.sourceRepo },
          ]}
        />
        {mode === "marketplace" ? (
          <Stack gap="md">
            {marketplaces === undefined ? (
              marketsFailure ? (
                <Alert tone="danger">{marketsFailure}</Alert>
              ) : (
                <Row gap="sm">
                  <Spinner size="sm" label={t.readingMarketplaces} />
                  <Text tone="muted">{t.readingMarketplacesText}</Text>
                </Row>
              )
            ) : marketplaces.length ? (
              <>
                <Select
                  label={t.marketplace}
                  isRequired
                  value={chosen?.name ?? null}
                  onChange={(id) => setMarket(id)}
                  options={marketplaces.map((candidate) => ({ id: candidate.name, label: candidate.name }))}
                />
                {chosen?.error ? <Alert tone="warning">{chosen.error}</Alert> : null}
                <SearchInput label={t.search} onChange={({ text }) => setSearch(text)} />
                <List
                  label={t.skillsOf(chosen?.name ?? t.thisMarketplace)}
                  selectionMode="multiple"
                  items={offers}
                  selectedKeys={picked}
                  onSelectionChange={(keys) => setPicked(new Set([...keys].map(String)))}
                  searchTerms={words ? [words] : undefined}
                />
                <Row gap="sm">
                  <Button
                    variant="primary"
                    icon={<Download {...icon} />}
                    onPress={installPicked}
                    isPending={busy === "install:picked"}
                    isDisabled={!picked.size}
                  >
                    {picked.size ? t.installCount(picked.size) : t.install}
                  </Button>
                  {picked.size ? null : <Text tone="muted">{t.checkSkills}</Text>}
                </Row>
              </>
            ) : (
              <Text tone="muted">{t.noMarketplace}</Text>
            )}
            <form onSubmit={addMarket}>
              <Stack gap="sm">
                <TextInput
                  label={t.addMarketplace}
                  value={newMarket}
                  onChange={setNewMarket}
                  placeholder="anthropics/skills"
                  description={t.addMarketplaceHint}
                  autoComplete="off"
                />
                <Button
                  type="submit"
                  icon={<Plus {...icon} />}
                  isPending={busy === "market"}
                  isDisabled={!newMarket.trim()}
                >
                  {t.add}
                </Button>
              </Stack>
            </form>
          </Stack>
        ) : (
          <form onSubmit={installRepo}>
            <Stack gap="md">
              <TextInput
                label={t.repo}
                value={repo}
                onChange={setRepo}
                placeholder="anthropics/skills"
                description={t.repoHint}
                autoComplete="off"
                isRequired
              />
              <TextInput
                label={t.skillsToTake}
                value={skills}
                onChange={setSkills}
                placeholder="pdf, docx"
                description={t.skillsToTakeHint}
                autoComplete="off"
              />
              <Row gap="sm">
                <Button
                  type="submit"
                  variant="primary"
                  icon={<Download {...icon} />}
                  isPending={busy?.startsWith("install:")}
                  isDisabled={!repo.trim()}
                >
                  {t.install}
                </Button>
              </Row>
            </Stack>
          </form>
        )}
        <TokenFields busy={busy !== undefined} />
      </Stack>
    );
  }

  return (
    <Modal
      isOpen
      size="lg"
      title={t.addTitle}
      description={t.addDescription}
      isBusy={busy !== undefined}
      footer={
        busy !== undefined ? (
          <Button variant="secondary" onPress={cancel} isPending={cancelling}>
            {t.cancel}
          </Button>
        ) : undefined
      }
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <Stack gap="md">
        {outcome ? (
          <Alert
            announce
            tone={outcome.tone}
            title={outcome.title}
            action={
              outcome.skill
                ? {
                    label: t.openCard,
                    onPress: () => {
                      const skill = outcome.skill;
                      onClose();
                      if (skill) openSkill(skill);
                    },
                  }
                : undefined
            }
          >
            {outcome.text}
          </Alert>
        ) : null}
        {body}
      </Stack>
    </Modal>
  );
}
