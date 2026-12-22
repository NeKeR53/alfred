/**
 * Parcours de configuration d’un module (onboarding), pour quelqu’un qui n’y connaît rien. Étapes, chacune seulement
 * si le module en a besoin :
 *
 * 1. Skills requis : télécharger et installer, en un clic, ceux qui manquent, tels quels (`SkillsStep`) ;
 * 2. un compte par besoin (`clients` du module, puis de ses dépendances) : choisir un compte déjà connecté de tout
 *    l’espace ou en connecter un nouveau, et le tester ; prêt = compte prêt ET test réussi ;
 * 3. les autres réglages : modèle d’IA à choisir, outils du poste (`SettingsStep`) ;
 * 4. les pages : activer chacune ou non, et choisir sa place dans le menu (`PagesStep`) ;
 * 5. le récapitulatif de tout ce qui a été fait, avec « Ouvrir <module> » (`SummaryStep`). En y arrivant, le parcours
 *    accorde aux fonctions du module l’accès à leurs comptes (`setup.grant`) et donne son skill à l’agent : la page
 *    s’ouvre sans étape manuelle restante.
 *
 * Rien n’est mémorisé : chaque étape se lit dans l’état réel, et la reprise repart de la première étape incomplète.
 *
 * Chemin de chargement :
 * - premier affichage : la modale tout de suite ; l’attente dure le temps de lire la configuration du module
 *   (`modules.setup`) et les comptes (`clients.list`), déjà partagés avec les autres écrans ; des comptes illisibles
 *   ne retiennent pas le parcours ;
 * - arrière-plan : les outils du poste (`cli.list`) et les catalogues de skills s’ajoutent à leur arrivée, sans
 *   retenir l’écran ;
 * - requêtes : une écriture par geste (compte choisi, page ajoutée, place changée) ; jamais une lecture par ligne ;
 * - panne : chaque échec se dit dans un encart de son étape, ou par une notification pour un geste ; la dernière
 *   valeur connue reste affichée.
 */
import { Plus } from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import {
  Alert,
  Button,
  Modal,
  PageSection,
  ProgressBar,
  ProgressIndicator,
  RadioButtonGroup,
  useConfirm,
} from "socle-ui";
import { type AlfredMessages, useT } from "../../i18n";
import { Row, Stack } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { withoutKey } from "../../lib/records";
import type { ModuleSummary, NewTab } from "../../lib/types";
import { applyLayoutChange } from "../../shell/navigationEditing";
import { reorderSections, setSectionHidden } from "../../shell/navigationLayout";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { type ClientItem, type FailureReason, testClient, validateClient } from "../clients/api";
import type { ClientsController } from "../clients/useClients";
import { userPages } from "../modules/menuApi";
import { openModules } from "../modules/page/open";
import { useModules } from "../modules/store";
import { AccountWizard, failureText } from "./AccountWizard";
import { grantSetup, type ModuleSetup, type SetupGrant } from "./api";
import {
  type AccountOption,
  type AccountState,
  accountState,
  accountStep,
  currentOption,
  DONE,
  draftChanges,
  entriesOf,
  flowSteps,
  initialDrafts,
  type NeedPlan,
  needDone,
  needPlan,
  optionsOf,
  ownClient,
  PAGES,
  type PageDraft,
  placedOrder,
  primaryTabs,
  resumeStep,
  SETTINGS,
  SKILLS,
  settingsDone,
} from "./flow";
import { useGiveSkill } from "./giveSkill";
import type { OnboardingStart } from "./Onboarding";
import { defaultPlace, PagesStep, type Places } from "./PagesStep";
import { SettingsStep } from "./SettingsStep";
import { installSkills, SkillsStep, useSkillSources } from "./SkillsStep";
import { SummaryStep } from "./SummaryStep";

/** Compte choisi qui n’est pas prêt : ce qu’il lui manque, et le geste qui le termine (comme un nouveau clic). */
function pendingAction(t: AlfredMessages["setup"]["flow"], state: AccountState) {
  return state === "ready" ? undefined : { text: t.pending[state], action: t.pendingActions[state] };
}

const hostOf = (url: string | null | undefined) => {
  try {
    return url ? new URL(url).host : "";
  } catch {
    return "";
  }
};

/**
 * Raison d’un échec gardé par Alfred. Le cœur la garde avec le dernier test (`reason`) ; un test plus ancien n’a que
 * son message, traduit : seul le code HTTP entre parenthèses, le même dans toutes les langues, s’y lit.
 */
export function reasonOf(lastTest: { message: string; reason?: FailureReason | null }): FailureReason {
  if (lastTest.reason) return lastTest.reason;
  const { message } = lastTest;
  if (/\(401\)/.test(message)) return "refused";
  if (/\(403\)/.test(message)) return "forbidden";
  if (/\((404|405)\)/.test(message)) return "notFound";
  return "error";
}

/** Ce que montre l’étape d’un compte : les comptes à choisir, ou l’assistant d’un nouveau compte (ou à compléter). */
type Sub = { view: "choose" } | { view: "wizard"; need: string; editing?: AccountOption };

export function SetupFlow({
  title,
  setup,
  modules,
  services,
  start,
  step: wanted,
  onClose,
  onOpenSection,
  onSetupChanged = () => {},
}: {
  /** Titre de la modale : « Configurer … ». */
  title: string;
  setup: ModuleSetup | undefined;
  modules: ModuleSummary[];
  services: ClientsController;
  /** `first` : depuis la première étape ; `resume` : à la première étape incomplète. */
  start: OnboardingStart;
  /** Compte (`module/besoin`) qui manque à une page : le parcours s’ouvre sur son étape. */
  step?: string;
  onClose: () => void;
  /** Ferme le parcours et ouvre une page du menu. */
  onOpenSection: (id: string) => void;
  /** Relit la configuration du module (après un skill installé, un modèle d’IA choisi). */
  onSetupChanged?: () => void;
}) {
  const snapshot = useShell((state) => state.snapshot);
  const overview = services.overview;
  const module = setup?.module;
  const tools = useModules((state) => (module ? state.cli[module] : undefined));
  const [current, setCurrent] = useState<string>();
  const [sub, setSub] = useState<Sub>({ view: "choose" });
  /** Compte choisi pendant le parcours, par besoin (`module/besoin`), pour les pages ajoutées ensuite. */
  const [chosen, setChosen] = useState<Record<string, string>>({});
  /** Pages telles que l’utilisateur les a cochées ; sans geste de sa part, elles suivent le menu. */
  const [editedDrafts, setDrafts] = useState<PageDraft[]>();
  const [places, setPlaces] = useState<Places>({});
  const [applying, setApplying] = useState(false);
  /** Compte en cours de vérification (`client#instance`), et dernier échec de chaque compte. */
  const [checking, setChecking] = useState<string>();
  const [failures, setFailures] = useState<Record<string, { reason?: FailureReason | null; message: string }>>({});
  const [installingSkills, setInstallingSkills] = useState(false);
  const [skillError, setSkillError] = useState<string>();
  const [grants, setGrants] = useState<SetupGrant[]>();
  const [grantFailure, setGrantFailure] = useState<string>();
  const [grantRun, setGrantRun] = useState(0);
  const confirm = useConfirm();
  const t = useT().setup.flow;

  const flow = setup && snapshot ? flowSteps(setup, snapshot, tools) : undefined;
  // Le menu d’un module tout juste installé arrive après l’ouverture : les cases le suivent jusqu’au premier geste.
  const drafts = editedDrafts ?? (snapshot && module ? initialDrafts(snapshot, module) : undefined);
  const missingSkills = (setup?.skillSteps ?? []).filter((item) => item.state !== "ready").map((item) => item.skill);
  const skillSources = useSkillSources(missingSkills, missingSkills.length > 0);
  const atDone = current === DONE;
  // Arrivé au bout, le skill dont dépend le module est donné à l’agent.
  const givenSkill = useGiveSkill(module, atDone);

  // Les outils du poste se lisent une fois, en arrière-plan : ils ne retiennent pas l’ouverture.
  useEffect(() => {
    if (module) void useModules.getState().loadCli(module);
  }, [module]);

  const accountsKnown = overview !== undefined || Boolean(services.error);
  useEffect(() => {
    if (current || !setup || !snapshot || !accountsKnown) return;
    const steps = flowSteps(setup, snapshot, useModules.getState().cli[setup.module]);
    const first =
      start === "first" && !wanted ? steps.ids[0] : resumeStep(steps, setup, snapshot, overview, {}, wanted);
    setCurrent(first ?? DONE);
  }, [current, setup, snapshot, overview, accountsKnown, start, wanted]);
  // Arrivé au récapitulatif : les fonctions du module reçoivent l’accès à leurs comptes, sans question plus tard.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `grantRun` redemande les accès (« Réessayer »).
  useEffect(() => {
    if (!atDone || !module) return;
    let live = true;
    setGrantFailure(undefined);
    grantSetup(module)
      .then((granted) => {
        if (live) setGrants(granted);
      })
      .catch((failure: unknown) => {
        if (live) setGrantFailure(errorMessage(failure));
      });
    return () => {
      live = false;
    };
  }, [atDone, module, grantRun]);

  /** La modale du parcours : les étapes et l’étape en cours, puis le pied (« Terminer plus tard », l’action). */
  const frame = (body: ReactNode, footer?: ReactNode, description?: string) => (
    <Modal
      isOpen
      size="lg"
      title={title}
      description={description}
      footer={footer}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      {body}
    </Modal>
  );

  if (!setup || !snapshot || !flow || !current || !accountsKnown) return frame(<ProgressBar label={t.loading} />);

  const { ids } = flow;
  // Une étape disparue entre-temps (compte retiré, outil trouvé) : on reprend à la première étape incomplète.
  const shown = ids.includes(current) ? current : resumeStep(flow, setup, snapshot, overview, chosen);
  const index = ids.indexOf(shown);
  const options = (key: string) => optionsOf(snapshot, overview, key);
  const keyOf = (option: AccountOption) => `${option.client.id}#${option.instance.id}`;
  const needStep = flow.needs.find((candidate) => accountStep(candidate.key) === shown);
  const plan = needStep ? needPlan(snapshot, setup, needStep) : undefined;

  /** Va à une étape ; celle d’un compte sans compte possible ouvre tout de suite l’assistant. */
  const go = (id: string) => {
    const target = flow.needs.find((candidate) => accountStep(candidate.key) === id);
    setSub(target && options(target.key).length === 0 ? { view: "wizard", need: target.key } : { view: "choose" });
    setCurrent(id);
  };
  const next = () => go(ids[Math.min(ids.length - 1, index + 1)] ?? DONE);
  const previous = () => go(ids[Math.max(0, index - 1)] ?? DONE);
  // Première arrivée sur l’étape d’un compte sans compte possible : l’assistant, sans clic de plus.
  const view: Sub =
    plan && sub.view === "choose" && options(plan.key).length === 0 ? { view: "wizard", need: plan.key } : sub;

  /** Teste un compte et garde l’échec pour l’afficher sous le groupe. Rend vrai s’il répond. */
  async function verify(option: AccountOption): Promise<boolean> {
    const key = keyOf(option);
    setChecking(key);
    const ok = await testClient(option.client.id, option.client.simple ? undefined : option.instance.id).then(
      (result) => {
        setFailures((all) => {
          const rest = withoutKey(all, key);
          return result.ok ? rest : { ...rest, [key]: { reason: result.reason, message: result.message } };
        });
        return result.ok;
      },
      (failure) => {
        setFailures((all) => ({ ...all, [key]: { message: errorMessage(failure) } }));
        return false;
      },
    );
    setChecking(undefined);
    await services.load();
    return ok;
  }

  /** Le compte devient celui du besoin : gardé pour les pages à venir, et donné aux onglets qui en ont besoin. */
  async function assign(need: NeedPlan, value: string) {
    setChosen((all) => ({ ...all, [need.key]: value }));
    for (const tab of primaryTabs(need)) {
      const accounts = { ...(tab.accounts ?? {}) };
      if (value) accounts[need.need] = value;
      else delete accounts[need.need];
      if ((tab.accounts?.[need.need] ?? "") === value) continue;
      await userPages.configure(tab.reference, { accounts });
    }
  }

  /** Clic sur un compte : il devient celui du besoin, après ce qu’il lui manque (accord, connexion, test). */
  async function pick(need: NeedPlan, option: AccountOption) {
    const state = accountState(option.instance);
    if (state === "secret" || state === "invalid") {
      setSub({ view: "wizard", need: need.key, editing: option });
      return;
    }
    const choose = async () => {
      if (state === "approve") {
        const accepted = await confirm({
          title: t.approveTitle(option.instance.label || option.client.label),
          message: t.approveMessage(hostOf(option.instance.effectiveUrl) || t.itsAddress),
          confirmLabel: t.authorize,
        });
        if (!accepted) return;
        await validateClient(option.client);
        await services.load();
      }
      await assign(need, option.value);
      if (state === "connect") {
        await services.connect({ client: option.client, instance: option.client.simple ? undefined : option.instance });
        return;
      }
      if (state !== "ready") await verify(option);
    };
    await choose().catch((failure) => {
      notify({ title: t.notChosen, description: errorMessage(failure), tone: "error" });
    });
  }

  /** Installe d’un clic les skills manquants, depuis leurs marketplaces. */
  async function installMissingSkills() {
    setInstallingSkills(true);
    setSkillError(undefined);
    try {
      const installed = await installSkills(missingSkills, skillSources.sources);
      if (installed.length > 0) notify({ title: t.skillsInstalled(installed.join(", ")), tone: "success" });
      onSetupChanged();
    } catch (failure) {
      setSkillError(errorMessage(failure));
    }
    setInstallingSkills(false);
  }

  /**
   * Enregistre les pages : retraits, masquages, ajouts (avec les comptes choisis), puis la place de chacune dans le
   * menu, chacun comme depuis la fiche du module.
   */
  async function applyPages() {
    if (!drafts || !snapshot || !setup || !flow) return;
    const { remove, hide, show, rename, add } = draftChanges(drafts, snapshot);
    const save = async () => {
      for (const entry of remove) await userPages.remove(entry);
      // Un refus est déjà signalé et annulé : l’étape reste ouverte.
      for (const entry of [...hide, ...show])
        if (!(await applyLayoutChange((now) => setSectionHidden(now, entry, hide.includes(entry))))) return;
      for (const { entry, label } of rename) await userPages.configure(entry, { label });
      /** Page du menu de chaque carte cochée : la sienne, ou celle qui vient d’être ajoutée. */
      const placed: Array<{ entry: string; after: string }> = [];
      for (const draft of drafts) {
        if (!draft.checked) continue;
        const after = places[draft.key] ?? defaultPlace(snapshot, draft);
        if (draft.entry) {
          placed.push({ entry: draft.entry, after });
          continue;
        }
        const page = add.find((candidate) => candidate.section === draft.section.id);
        if (!page) continue;
        const tabs: NewTab[] = draft.templates.map((template) => ({
          page: template.reference,
          ...accountsFor(template),
        }));
        const created = await userPages.addPage(page.section, tabs, page.label);
        if (created) placed.push({ entry: created, after });
      }
      // Une page déjà à sa place, parmi les pages visibles du menu, n’écrit rien.
      for (const { entry, after } of placed) {
        const now = useShell.getState().snapshot?.sections ?? [];
        const seen = (id: string) => id === entry || now.some((section) => section.id === id && !section.hidden);
        const order = now.map((section) => section.id);
        const wanted = placedOrder(order, entry, after);
        if (wanted.filter(seen).join("\n") === order.filter(seen).join("\n")) continue;
        await applyLayoutChange((now) =>
          reorderSections(
            now,
            placedOrder(
              now.sections.map((section) => section.id),
              entry,
              after,
            ),
            entry,
          ),
        );
      }
      setDrafts(undefined);
      setPlaces({});
      go(DONE);
    };
    setApplying(true);
    await save().catch((failure) =>
      notify({ title: t.pagesNotSaved, description: errorMessage(failure), tone: "error" }),
    );
    setApplying(false);
  }

  /** Comptes d’un onglet ajouté : ceux choisis pour ses besoins (un compte par défaut n’a rien à écrire). */
  function accountsFor(template: { module: string; needs: string[] }): Pick<NewTab, "accounts"> {
    if (!snapshot || !setup) return {};
    const accounts: Record<string, string> = {};
    for (const need of template.needs) {
      const key = need.includes("/") ? need : `${template.module}/${need}`;
      const found = flow?.needs.find((candidate) => candidate.key === key);
      if (!found) continue;
      const value = currentOption(needPlan(snapshot, setup, found), options(key), chosen[key])?.value;
      if (value) accounts[need] = value;
    }
    return Object.keys(accounts).length > 0 ? { accounts } : {};
  }

  const stepTitle = (id: string): string => {
    if (id === SKILLS) return t.stepSkills;
    if (id === SETTINGS) return t.stepSettings;
    if (id === PAGES) return t.stepPages;
    if (id === DONE) return t.stepDone;
    return t.account(flow.needs.find((candidate) => accountStep(candidate.key) === id)?.label ?? "");
  };
  const stepDone = (id: string): boolean => {
    if (id === SKILLS) return flow.skills.every((item) => item.state === "ready");
    if (id === SETTINGS) return settingsDone(flow);
    const need = flow.needs.find((candidate) => accountStep(candidate.key) === id);
    if (need) return needDone(needPlan(snapshot, setup, need), options(need.key), chosen[need.key]);
    return false;
  };

  const stepper = (
    <ProgressIndicator
      label={t.steps(setup.name)}
      steps={ids.map((id) => ({
        id,
        title: stepTitle(id),
        ...(id === PAGES || id === DONE ? {} : { description: stepDone(id) ? t.ready : t.toDo }),
      }))}
      current={shown}
      onSelect={go}
    />
  );

  /**
   * Choix d’un compte : un bouton radio par compte du bon type (son adresse, son état), puis « Connecter un nouveau
   * compte ». Un compte en échec, ou choisi mais pas prêt, a son encart sous le groupe.
   */
  const cards = (need: NeedPlan, list: AccountOption[], selected: AccountOption | undefined) => {
    const rows = list.map((option) => {
      const key = keyOf(option);
      const state = accountState(option.instance);
      // Un échec d’avant la reprise se lit dans le dernier test du compte.
      const failure =
        failures[key] ??
        (state === "failed" && option.instance.lastTest
          ? { reason: reasonOf(option.instance.lastTest), message: option.instance.lastTest.message }
          : undefined);
      const badge = checking === key ? t.checking : t.cardStates[state];
      const name =
        option.instance.label || (option.client.simple ? t.yourAccount(option.client.label) : option.instance.id);
      const detail = [
        hostOf(option.instance.effectiveUrl),
        option.shared ? t.alreadyUsedBy(option.client.label) : "",
        badge,
      ]
        .filter(Boolean)
        .join(" · ");
      return { option, key, state, failure, name, detail };
    });
    const selectedKey = selected ? keyOf(selected) : null;
    const picked = rows.find((row) => row.key === selectedKey);
    const pending = picked && !picked.failure && checking !== picked.key ? pendingAction(t, picked.state) : undefined;
    return (
      <Stack gap="sm">
        <RadioButtonGroup
          label={t.account(need.label)}
          hideLabel
          isRequired={!need.optional}
          value={selectedKey}
          isDisabled={checking !== undefined}
          onChange={(value) => {
            const row = rows.find((candidate) => candidate.key === value);
            if (row) void pick(need, row.option);
          }}
        >
          {rows.map((row) => (
            <RadioButtonGroup.Option key={row.key} value={row.key} description={row.detail}>
              {row.name}
            </RadioButtonGroup.Option>
          ))}
        </RadioButtonGroup>
        {rows
          .filter((row) => row.failure && checking !== row.key)
          .map((row) => (
            <Alert
              key={row.key}
              tone="danger"
              title={row.name}
              action={{
                label: t.editAccount,
                onPress: () => setSub({ view: "wizard", need: need.key, editing: row.option }),
              }}
            >
              {failureText(
                row.failure?.reason,
                row.option.instance.authType ?? undefined,
                hostOf(row.option.instance.effectiveUrl),
                row.failure?.message ?? "",
              )}
            </Alert>
          ))}
        {picked && pending ? (
          <Alert
            tone="warning"
            title={picked.name}
            action={{ label: pending.action, onPress: () => void pick(need, picked.option) }}
          >
            {pending.text}
          </Alert>
        ) : null}
        <Row>
          <Button
            icon={<Plus size={16} aria-hidden="true" />}
            isDisabled={checking !== undefined}
            onPress={() => setSub({ view: "wizard", need: need.key })}
          >
            {t.connectNew}
          </Button>
        </Row>
      </Stack>
    );
  };

  const helpOf = (key: string) => {
    const [owner, id] = key.split("/");
    return modules.find((item) => item.id === owner)?.clients.find((item) => item.id === id)?.help || undefined;
  };

  /** Étape d’un compte : le choisir (ou en connecter un nouveau), et le tester. */
  const accountView = (need: NeedPlan) => {
    const list = options(need.key);
    // Un compte demandé par un autre module que celui qu’on configure : dire lequel s’en sert.
    const purpose =
      need.module === setup.module
        ? undefined
        : t.dependencyPurpose(modules.find((item) => item.id === need.module)?.name ?? need.module, setup.name);
    if (view.view === "wizard") {
      const editing = view.editing;
      return (
        <PageSection title={editing ? t.yourAccount(need.label) : t.connectYours(need.label)} hint={purpose}>
          <AccountWizard
            key={`${need.key}:${editing ? keyOf(editing) : "nouveau"}`}
            plan={need}
            modules={modules}
            services={services}
            client={editing?.client ?? ownClient(overview, need.key)}
            editing={editing?.instance}
            help={helpOf(need.key)}
            onSaved={async (client: ClientItem, instance: string) => {
              // L’assistant ouvert de lui-même (aucun compte encore) reste ouvert : un test raté s’y corrige.
              if (sub.view === "choose") setSub({ view: "wizard", need: need.key });
              const own = ownClient(overview, need.key);
              const value = client.simple ? "" : !own || own.id === client.id ? instance : `${client.id}/${instance}`;
              await assign(need, value);
            }}
            onConnected={() => {
              notify({ title: t.connected(need.label), tone: "success" });
              setSub({ view: "choose" });
            }}
            onBack={list.length > 0 || editing ? () => setSub({ view: "choose" }) : undefined}
          />
        </PageSection>
      );
    }
    return (
      <PageSection title={t.whichToUse(need.label)} hint={purpose ?? helpOf(need.key)}>
        {cards(need, list, currentOption(need, list, chosen[need.key]))}
      </PageSection>
    );
  };

  // Pied de l’étape : un seul bouton principal.
  const entries = entriesOf(snapshot, setup.module);
  const firstEntry = entries.find((entry) => !entry.hidden) ?? entries[0];
  const skillsToInstall = missingSkills.filter((name) => skillSources.sources.has(name) || !skillSources.loading);
  let action: ReactNode;
  if (shown === SKILLS) {
    action =
      missingSkills.length === 0 ? (
        <Button variant="primary" onPress={next}>
          {t.continue}
        </Button>
      ) : (
        <>
          <Button isDisabled={installingSkills} onPress={next}>
            {t.skip}
          </Button>
          <Button
            variant="primary"
            isPending={installingSkills}
            isDisabled={skillsToInstall.length === 0}
            onPress={() => void installMissingSkills()}
          >
            {t.installSkills(missingSkills.length)}
          </Button>
        </>
      );
  } else if (shown === PAGES) {
    action = (
      <Button variant="primary" isPending={applying} onPress={() => void applyPages()}>
        {t.continue}
      </Button>
    );
  } else if (shown === DONE) {
    action = firstEntry ? (
      <>
        <Button onPress={onClose}>{t.close}</Button>
        <Button variant="primary" onPress={() => onOpenSection(firstEntry.id)}>
          {t.open(setup.name)}
        </Button>
      </>
    ) : (
      <Button variant="primary" onPress={onClose}>
        {t.finish}
      </Button>
    );
  } else if (plan && view.view === "wizard") {
    // L’assistant d’un compte a ses propres boutons ; le pied permet seulement de passer l’étape.
    action = (
      <Button onPress={next} isDisabled={checking !== undefined}>
        {plan.optional ? t.skipOptional : t.skip}
      </Button>
    );
  } else {
    const ready = plan ? needDone(plan, options(plan.key), chosen[plan.key]) : settingsDone(flow);
    action = (
      <Button variant={ready ? "primary" : "secondary"} onPress={next}>
        {ready ? t.continue : plan?.optional ? t.skipOptional : t.skip}
      </Button>
    );
  }

  let body: ReactNode = null;
  if (shown === SKILLS)
    body = (
      <SkillsStep
        moduleName={setup.name}
        steps={flow.skills}
        sources={skillSources.sources}
        loading={skillSources.loading}
        failure={skillSources.failure}
        error={skillError}
        onOpenSkills={() => {
          onClose();
          openModules({ tab: "skills" });
        }}
      />
    );
  else if (plan) body = accountView(plan);
  else if (shown === SETTINGS)
    body = (
      <SettingsStep
        module={setup.module}
        moduleName={setup.name}
        models={flow.models}
        tools={flow.tools}
        onSetupChanged={onSetupChanged}
      />
    );
  else if (shown === PAGES)
    body = drafts ? (
      <PagesStep
        snapshot={snapshot}
        drafts={drafts}
        places={places}
        disabled={applying}
        onDrafts={setDrafts}
        onPlaces={setPlaces}
      />
    ) : (
      <ProgressBar label={t.loadingPages} />
    );
  else if (shown === DONE)
    body = (
      <SummaryStep
        setup={setup}
        flow={flow}
        snapshot={snapshot}
        overview={overview}
        chosen={chosen}
        grants={grants}
        grantFailure={grantFailure}
        givenSkill={givenSkill}
        onRetryGrant={() => setGrantRun((run) => run + 1)}
        onGo={go}
      />
    );

  return frame(
    <Stack gap="lg">
      {stepper}
      {body}
    </Stack>,
    <>
      {shown === DONE ? null : (
        <Button variant="subtle" onPress={onClose}>
          {t.later}
        </Button>
      )}
      {index > 0 ? <Button onPress={previous}>{t.previous}</Button> : null}
      {action}
    </>,
    t.stepOf(index + 1, ids.length),
  );
}
