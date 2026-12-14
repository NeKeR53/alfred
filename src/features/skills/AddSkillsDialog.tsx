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
import { Row, Stack, Text } from "../../kit";
import { openExternal } from "../../lib/native";
import { errorMessage } from "../modules/api";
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

export function installedOutcome(source: string, result: ApmInstalled): Outcome {
  if (!result.skills.length)
    return { tone: "warning", title: "Rien de nouveau", text: `${source} est déjà installé dans l’espace de travail.` };
  const names = result.skills.join(", ");
  const hidden = result.hidden.length
    ? ` ${result.hidden.join(", ")} : un skill de ce nom est déjà dans skills/, c’est lui qui compte.`
    : "";
  return {
    tone: "success",
    title: `${names} ${result.skills.length > 1 ? "installés" : "installé"}`,
    text: `Le scan de sécurité d’APM n’a rien trouvé. ${result.skills.length > 1 ? "Ils sont inactifs : activez-les" : "Il est inactif : activez-le"} pour que l’agent s’en serve.${hidden}`,
    skill: result.skills[0],
  };
}

export function failedOutcome(error: unknown): Outcome {
  const detail = (error as { detail?: { scan?: boolean; cancelled?: boolean } } | undefined)?.detail;
  if (detail?.cancelled) return { tone: "info", title: "Annulé", text: errorMessage(error) };
  return detail?.scan
    ? {
        tone: "danger",
        title: "Refusé par le scan de sécurité",
        text: `APM a trouvé des caractères cachés dans ce skill : rien n’a été installé. ${errorMessage(error)}`,
      }
    : { tone: "danger", title: "Installation impossible", text: errorMessage(error) };
}

/** Jeton d’un dépôt privé : testé auprès de l’hébergeur, puis rangé dans le coffre et donné à APM. */
function TokenFields({ busy }: { busy: boolean }) {
  const tokens = useApm((state) => state.status?.tokens);
  const [host, setHost] = useState<ApmHost>("github");
  const [token, setToken] = useState("");
  const [saving, setSaving] = useState(false);
  const [result, setResult] = useState<{ ok: boolean; text: string }>();
  const current = tokens?.[host];
  const save = async () => {
    setSaving(true);
    setResult(undefined);
    try {
      await apmApi.setToken(host, token.trim());
      setToken("");
      setResult({ ok: true, text: `Jeton ${current?.label ?? ""} testé et enregistré dans le coffre.` });
      void useApm.getState().loadStatus();
    } catch (error) {
      setResult({ ok: false, text: errorMessage(error) });
    } finally {
      setSaving(false);
    }
  };
  return (
    <Stack gap="sm">
      <Text tone="muted">
        Dépôt privé : APM a besoin d’un jeton en lecture. Alfred le teste, le range dans le coffre et le donne à APM
        sans l’écrire ailleurs.
      </Text>
      <Select
        label="Hébergeur"
        isRequired
        value={host}
        onChange={(id) => id && setHost(id as ApmHost)}
        options={(["github", "gitlab", "ado"] as const).map((id) => ({
          id,
          label: `${tokens?.[id].label ?? id}${tokens?.[id].saved ? " · jeton enregistré" : ""}`,
        }))}
      />
      <TextInput
        label="Jeton"
        type="password"
        value={token}
        onChange={setToken}
        autoComplete="off"
        description={
          host === "github"
            ? "Jeton à grain fin, accès en lecture au contenu du dépôt."
            : host === "gitlab"
              ? "Portée read_repository."
              : "Portée Code (lecture)."
        }
      />
      <Row gap="sm" wrap>
        <Button
          icon={<KeyRound {...icon} />}
          onPress={() => void save()}
          isPending={saving}
          isDisabled={busy || !token.trim()}
        >
          Tester et enregistrer
        </Button>
        <Button
          icon={<ExternalLink {...icon} />}
          isDisabled={!current}
          onPress={() => current && void openExternal(current.createUrl)}
        >
          Créer mon jeton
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

const origins = { configured: "chemin réglé", desk: "APM de ce poste", alfred: "installé par Alfred" } as const;

/** Quel APM sert, et sa version : « APM 0.40.1 · APM de ce poste · /usr/local/bin/apm ». */
export function apmLine(status: ApmStatus): string {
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
    } finally {
      setBusy(undefined);
      setCancelling(false);
    }
  };
  const cancel = () => {
    setCancelling(true);
    apmApi.cancel().catch((error: unknown) => {
      setCancelling(false);
      setOutcome({ tone: "danger", title: "Annulation impossible", text: errorMessage(error) });
    });
  };

  const setup = () =>
    run("setup", async () => {
      await apmApi.setup();
      await useApm.getState().loadStatus();
      return { tone: "success", title: "APM est installé", text: "Choisissez maintenant d’où viennent les skills." };
    });
  const usePath = (event?: FormEvent) => {
    event?.preventDefault();
    const path = apmPath.trim();
    if (!path) return;
    void run("path", async () => {
      await apmApi.setPath(path);
      await useApm.getState().loadStatus();
      return { tone: "success", title: "APM trouvé", text: "Choisissez maintenant d’où viennent les skills." };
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
      <Alert tone="danger" action={{ label: "Réessayer", onPress: () => void useApm.getState().loadStatus() }}>
        {failure}
      </Alert>
    ) : (
      <Row gap="sm">
        <Spinner size="sm" label="Lecture d’APM" />
        <Text tone="muted">Lecture d’APM…</Text>
      </Row>
    );
  } else if (!status.installed) {
    body = (
      <Stack gap="md">
        <Text>
          Alfred télécharge les skills avec APM (Agent Package Manager, de Microsoft), celui de ce poste. Il ne l’a pas
          trouvé : ni dans le PATH, ni dans les dossiers habituels (.local/bin, Homebrew, Scoop, WinGet). Donnez son
          chemin.
        </Text>
        <form onSubmit={usePath}>
          <Stack gap="md">
            <TextInput
              label="Chemin d’APM"
              value={apmPath}
              onChange={setApmPath}
              placeholder={navigator.userAgent.includes("Windows") ? "C:\\…\\apm.exe" : "/usr/local/bin/apm"}
              description="Le programme apm installé sur ce poste. Alfred vérifie qu’il répond."
              autoComplete="off"
            />
            <Row gap="sm">
              <Button type="submit" variant="primary" isPending={busy === "path"} isDisabled={!apmPath.trim()}>
                Utiliser cet APM
              </Button>
            </Row>
          </Stack>
        </form>
        {status.uv ? null : (
          <Alert tone="warning">
            Pour installer APM pour Alfred seulement, il faut uv, introuvable sur cet ordinateur.
          </Alert>
        )}
        <Row gap="sm">
          <Button
            variant="subtle"
            icon={<Download {...icon} />}
            onPress={() => void setup()}
            isPending={busy === "setup"}
            isDisabled={!status.uv}
          >
            Installer APM pour Alfred seulement
          </Button>
        </Row>
      </Stack>
    );
  } else {
    body = (
      <Stack gap="md">
        <Text tone="muted">{apmLine(status)}</Text>
        {status.tooOld ? (
          <Alert tone="warning" title="APM trop ancien">
            APM {status.version} ne connaît pas toutes les commandes dont Alfred se sert : il faut la version{" "}
            {status.minimum} ou plus. Mettez à jour l’APM de ce poste.
          </Alert>
        ) : null}
        <SegmentedControl
          label="Source des skills"
          value={mode}
          onChange={(value) => setMode(value as Mode)}
          options={[
            { value: "marketplace", label: "Marketplace de skills" },
            { value: "repo", label: "Adresse d’un dépôt" },
          ]}
        />
        {mode === "marketplace" ? (
          <Stack gap="md">
            {marketplaces === undefined ? (
              marketsFailure ? (
                <Alert tone="danger">{marketsFailure}</Alert>
              ) : (
                <Row gap="sm">
                  <Spinner size="sm" label="Lecture des marketplaces" />
                  <Text tone="muted">Lecture des marketplaces…</Text>
                </Row>
              )
            ) : marketplaces.length ? (
              <>
                <Select
                  label="Marketplace"
                  isRequired
                  value={chosen?.name ?? null}
                  onChange={(id) => setMarket(id)}
                  options={marketplaces.map((candidate) => ({ id: candidate.name, label: candidate.name }))}
                />
                {chosen?.error ? <Alert tone="warning">{chosen.error}</Alert> : null}
                <SearchInput label="les skills du marketplace" onChange={({ text }) => setSearch(text)} />
                <List
                  label={`Skills de ${chosen?.name ?? "ce marketplace"}`}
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
                    {picked.size ? `Installer ${picked.size} ${picked.size > 1 ? "skills" : "skill"}` : "Installer"}
                  </Button>
                  {picked.size ? null : <Text tone="muted">Cochez les skills à installer.</Text>}
                </Row>
              </>
            ) : (
              <Text tone="muted">
                Aucun marketplace de skills. Un marketplace est un dépôt git avec un fichier marketplace.json ; par
                exemple anthropics/skills, les skills d’Anthropic.
              </Text>
            )}
            <form onSubmit={addMarket}>
              <Stack gap="sm">
                <TextInput
                  label="Ajouter un marketplace de skills"
                  value={newMarket}
                  onChange={setNewMarket}
                  placeholder="anthropics/skills"
                  description="owner/dépôt sur GitHub, ou l’adresse https du dépôt."
                  autoComplete="off"
                />
                <Button
                  type="submit"
                  icon={<Plus {...icon} />}
                  isPending={busy === "market"}
                  isDisabled={!newMarket.trim()}
                >
                  Ajouter
                </Button>
              </Stack>
            </form>
          </Stack>
        ) : (
          <form onSubmit={installRepo}>
            <Stack gap="md">
              <TextInput
                label="Adresse du dépôt"
                value={repo}
                onChange={setRepo}
                placeholder="anthropics/skills"
                description="owner/dépôt, owner/dépôt/chemin/du/skill, l’adresse https du dépôt, ou plugin@marketplace."
                autoComplete="off"
                isRequired
              />
              <TextInput
                label="Skills à prendre"
                value={skills}
                onChange={setSkills}
                placeholder="pdf, docx"
                description="Leurs noms, séparés par des virgules. Vide : tous les skills du dépôt."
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
                  Installer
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
      title="Ajouter des skills"
      description="Des skills téléchargés par APM, depuis un marketplace ou un dépôt git. Ils arrivent inactifs."
      isBusy={busy !== undefined}
      footer={
        busy !== undefined ? (
          <Button variant="secondary" onPress={cancel} isPending={cancelling}>
            Annuler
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
                    label: "Ouvrir la fiche",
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
