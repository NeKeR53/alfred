/**
 * Page d’attente d’une page à qui il manque un service : tant qu’un service non facultatif de ses `uses.clients`
 * n’est pas prêt, la coquille montre cette page à la place du cadre, qui n’est pas chargé. Dès que tout est prêt
 * (onboarding terminé, compte ajouté ailleurs), la vraie page s’affiche d’elle-même, même si d’autres services du
 * module attendent encore. Elle ne nomme que les comptes qui manquent à cette page. Un service facultatif qui manque
 * ne retient pas la page. Un module en mode « données d’exemple » n’attend rien : sa page s’affiche avec les
 * exemples de ses fonctions, et la page d’attente propose d’entrer dans ce mode.
 *
 * Un skill dont le module dépend (`skill`, `skills`) et qui manque retient toujours la page, données d’exemple
 * comprises : le module n’est pas utilisable sans lui. La page d’attente rouvre l’onboarding à l’étape des skills :
 * il les télécharge depuis le marketplace de skills et les installe tels quels, sans jamais les écrire.
 */
import { type ReactNode, useEffect, useRef, useState } from "react";
import { Button, EmptyState } from "socle-ui";
import { messages, useT } from "../../i18n";
import { Row } from "../../kit";
import type { Snapshot, Uses } from "../../lib/types";
import { setExampleMode, useExampleMode } from "../../shell/examples";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { listClients, testClient } from "../clients/api";
import type { SetupStep, SetupStepState } from "./api";
import { openOnboarding } from "./Onboarding";
import { stepsOfPage, useModuleSetup } from "./useModuleSetup";

/** Ce qu’il reste à faire pour un compte (`setup.gate.alone` à l’impératif, `setup.gate.listed` dans une liste). */
type Todo = Exclude<SetupStepState, "ready">;
const todoOf = (step: SetupStep) => step.state as Todo;

/** « votre compte Jira », et le module qui s’en sert quand c’est une dépendance de celui de la page. */
function account(step: SetupStep, module: string): string {
  const t = messages().setup.gate;
  const owner = step.module !== module ? t.usedBy(step.moduleName) : "";
  const after = todoOf(step) === "failed" ? t.failedAfter : "";
  return `${t.yourAccount(step.label)}${owner}${after}`;
}

/** « A », « A et B », « A, B et C ». */
function joined(items: string[], last = messages().setup.and): string {
  return items.length < 2 ? (items[0] ?? "") : `${items.slice(0, -1).join(", ")}${last}${items.at(-1)}`;
}

/**
 * Ce qu’il faut faire pour afficher la page, compte par compte : « Pour l’afficher, ajoutez votre compte Jira. »,
 * ou « Pour l’afficher, il reste à connecter votre compte Gmail et à tester votre compte Slack. ». Les comptes qui
 * attendent la même chose sont regroupés sous un seul verbe.
 */
export function pageNeeds(steps: SetupStep[], module: string): string {
  const t = messages().setup;
  const [only] = steps;
  if (steps.length === 1 && only) return t.gate.one(t.gate.alone[todoOf(only)](account(only, module)));
  const groups = new Map<Todo, string[]>();
  for (const step of steps) groups.set(todoOf(step), [...(groups.get(todoOf(step)) ?? []), account(step, module)]);
  const items = [...groups].map(([todo, accounts]) => t.gate.listed[todo](joined(accounts)));
  return t.gate.many(joined(items, groups.size > 1 && steps.length > groups.size ? t.andComma : t.and));
}

/**
 * Teste les comptes prêts des services qui manquent : ceux jamais testés, et, avec `again`, ceux dont le test a
 * échoué. Alfred garde le résultat.
 */
export async function verify(steps: SetupStep[], again = false) {
  const states = again ? ["untested", "failed"] : ["untested"];
  const wanted = new Set(steps.filter((step) => states.includes(step.state)).map((step) => step.client));
  const { clients } = await listClients();
  const targets = clients
    .filter((candidate) => wanted.has(candidate.id))
    .flatMap((client) =>
      client.instances
        .filter((item) => item.status === "ready" && (!item.lastTest || (again && !item.lastTest.ok)))
        .map((instance) => ({ client: client.id, instance: client.simple ? undefined : instance.id })),
    );
  // Quelques tests à la fois ; un compte qui ne répond pas ne retient pas les autres.
  const queue = [...targets];
  const failures: unknown[] = [];
  const worker = async () => {
    for (let target = queue.shift(); target; target = queue.shift()) {
      try {
        await testOnce(target.client, target.instance);
      } catch (error) {
        failures.push(error);
      }
    }
  };
  await Promise.all(Array.from({ length: Math.min(PARALLEL_TESTS, targets.length) }, worker));
  if (failures.length > 0) throw failures[0];
}

const PARALLEL_TESTS = 4;
/** Tests en cours : deux pages qui attendent le même compte partagent son test. */
const testing = new Map<string, ReturnType<typeof testClient>>();

function testOnce(client: string, instance: string | undefined) {
  const key = `${client}#${instance ?? ""}`;
  const running = testing.get(key);
  if (running) return running;
  const started = testClient(client, instance).finally(() => testing.delete(key));
  testing.set(key, started);
  return started;
}

/** Au-delà, la page s’affiche sans attendre l’état de ses comptes : il la remplacera s’il lui en manque un. */
export const SETUP_WAIT_MS = 1_000;
/** Au-delà, la page s’affiche pendant qu’un service lent est encore vérifié. */
export const VERIFY_WAIT_MS = 3_000;

/**
 * Vrai si ni le module ni ceux dont il dépend ne demandent de compte ni de skill : sa page n’a aucun état à attendre.
 */
export function needsNoAccount(snapshot: Snapshot | null | undefined, module: string): boolean {
  const modules = new Map((snapshot?.modules ?? []).map((item) => [item.id, item]));
  const seen = new Set<string>();
  const queue = [module];
  for (let id = queue.shift(); id !== undefined; id = queue.shift()) {
    if (seen.has(id)) continue;
    seen.add(id);
    const item = modules.get(id);
    if (!item || (item.clients ?? []).length > 0 || (item.skills ?? []).length > 0) return false;
    queue.push(...(item.requires ?? []).map((need) => need.module));
  }
  return true;
}

/** Vrai une fois `active` depuis plus de `ms`. */
function useOverdue(active: boolean, ms: number): boolean {
  const [overdue, setOverdue] = useState(false);
  useEffect(() => {
    if (!active) {
      setOverdue(false);
      return;
    }
    const timer = setTimeout(() => setOverdue(true), ms);
    return () => clearTimeout(timer);
  }, [active, ms]);
  return overdue;
}

export function SetupGate({
  module,
  uses,
  compact = false,
  children,
}: {
  module: string;
  uses?: Uses;
  /** Dans un panneau : la page d’attente se fait plus petite. */
  compact?: boolean;
  children: ReactNode;
}) {
  const { modules, of, load } = useModuleSetup();
  const examples = useExampleMode(module);
  const [entering, setEntering] = useState(false);
  const t = useT().setup.gate;
  const setup = of(module);
  const skills = (setup?.skillSteps ?? []).filter((step) => step.state !== "ready").map((step) => step.skill);
  const left = examples
    ? []
    : setup
      ? stepsOfPage(setup, module, uses).filter((step) => !step.optional && step.state !== "ready")
      : [];
  // Seul un test manque (module construit par l’agent, compte modifié) : je vérifie moi-même, une fois.
  const onlyUntested = left.length > 0 && left.every((step) => step.state === "untested");
  const verified = useRef(false);
  const [checking, setChecking] = useState(false);
  useEffect(() => {
    if (!onlyUntested || verified.current) return;
    verified.current = true;
    setChecking(true);
    void verify(left)
      // Un test qui n’a pas pu partir laisse le compte « à tester » : la page d’attente le dit et le propose.
      .catch((error: unknown) => console.warn("Vérification des comptes :", error))
      .finally(() => {
        setChecking(false);
        void load();
      });
  }, [onlyUntested, left, load]);

  const free = useShell((state) => needsNoAccount(state.snapshot, module));
  const unread = modules === undefined;
  const unreadTooLong = useOverdue(unread && !free && !examples, SETUP_WAIT_MS);
  const checkingTooLong = useOverdue(checking, VERIFY_WAIT_MS);

  const size = compact ? "compact" : "default";
  if (skills.length > 0) {
    return (
      <EmptyState
        size={size}
        title={skills.length === 1 ? t.skillOne : t.skillMany}
        description={t.installSkills(joined(skills.map(t.skillName)))}
        action={
          <Button variant="primary" onPress={() => openOnboarding(module, "resume")}>
            {t.installNow}
          </Button>
        }
      />
    );
  }
  if (examples || free) return <>{children}</>;
  // L’état n’est pas encore lu : rien un instant, plutôt qu’une page qui céderait aussitôt la place à celle d’attente.
  if (unread) return unreadTooLong ? children : null;
  // Un service lent ne retient pas la page : ses comptes sont prêts, seul leur test est en cours.
  if (checking && checkingTooLong) return <>{children}</>;
  if (left.length === 0) return <>{children}</>;
  if (checking) {
    return <EmptyState size={size} title={t.checking(joined(left.map((step) => step.label)))} />;
  }
  return (
    <EmptyState
      size={size}
      title={left.length === 1 ? t.missingOne : t.missingMany}
      description={pageNeeds(left, module)}
      action={
        <Row gap="sm" wrap justify="end">
          {/* Le parcours s’ouvre directement sur le premier compte qui manque à cette page, pas sur la présentation. */}
          <Button variant="primary" onPress={() => openOnboarding(module, "resume", left[0]?.key)}>
            {t.configure}
          </Button>
          <Button
            isPending={entering}
            onPress={() => {
              setEntering(true);
              setExampleMode(module, true)
                .catch((error: unknown) =>
                  notify({
                    title: t.examplesFailed,
                    description: error instanceof Error ? error.message : String(error),
                    tone: "error",
                  }),
                )
                .finally(() => setEntering(false));
            }}
          >
            {t.seeExamples}
          </Button>
        </Row>
      }
    />
  );
}
