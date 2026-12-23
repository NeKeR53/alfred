/**
 * Budgets de rendu (AGENTS.md, « Performance ») : l’application entière contre le faux backend, page par page. Pour
 * chaque étape du parcours, deux comptes : les composants montés à la fin de l’étape, et les rendus de composants
 * pendant l’étape. Ils ne montent jamais : un écart se corrige dans le code. `RENDER_BUDGETS=write` réécrit la
 * référence, seulement pour la resserrer (un compte plus haut que la référence n’y entre pas).
 */
import "./support/dom";
import { existsSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { act, configure, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterAll, beforeAll, beforeEach, expect, it, vi } from "vitest";
import { App } from "../src/App";
import { useHarnesses } from "../src/features/agent/harness";
import { resetModules } from "../src/features/modules/store";
import { useBadges } from "../src/shell/badges";
import { resetOpenViews } from "../src/shell/openViews";
import { clearPageMemory } from "../src/shell/pageMemory";
import { collectRenderedComponents, componentName } from "../src/shell/performance/reactRenderTracker";
import { useShell } from "../src/shell/store";
import { type Call, FakeBackend } from "./support/fakeBackend";
import { builtModules } from "./support/fixtures";
import { onReactCommit } from "./support/reactCommits";
import { compileRubrics } from "./support/settings";
import { findNavigation } from "./support/shell";

beforeAll(compileRubrics, 60_000);

configure({ asyncUtilTimeout: 10_000 });
vi.setConfig({ testTimeout: 60_000 });

type Budget = { montés: number; rendus: number };
const baselineFile = join(import.meta.dirname, "renderBudgets.baseline.json");
const baseline: Record<string, Budget> = existsSync(baselineFile) ? JSON.parse(readFileSync(baselineFile, "utf8")) : {};
const measured: Record<string, Budget> = {};

type Fiber = Parameters<typeof collectRenderedComponents>[0] & {
  tag: number;
  type: unknown;
  flags: number;
  alternate: Fiber | null;
  return?: Fiber | null;
  actualDuration?: number;
  memoizedProps?: unknown;
};
/** Composants fonction, classe, `forwardRef` et `memo` simple, comme le moniteur de performance. */
const componentTags = new Set([0, 1, 11, 15]);

function mountedComponents(root: Fiber) {
  let count = 0;
  const stack: Fiber[] = [root];
  while (stack.length) {
    const fiber = stack.pop() as Fiber;
    if (componentTags.has(fiber.tag)) count += 1;
    for (let child = fiber.child; child; child = child.sibling) stack.push(child as Fiber);
  }
  return count;
}

let rendered = 0;
let commits = 0;
/** Rendus de l’étape en cours, par composant : le rapport d’un dépassement dit qui rend trop. */
let byComponent = new Map<string, number>();
const reports: Record<string, { commits: number; composants: Record<string, number> }> = {};
/**
 * Origines d’une validation : les composants rendus dont aucun composant parent ne s’est rendu, avec leurs ancêtres
 * nommés et la raison visible (montage, props changées, ou props identiques : état, contexte ou store). C’est ce qui a
 * déclenché la validation ; le rapport d’un dépassement les donne commit par commit.
 */
function commitOrigins(root: Fiber) {
  const origins: string[] = [];
  const stack: Array<{ fiber: Fiber; parentRendered: boolean }> = [];
  for (let child = root.child as Fiber | null; child; child = child.sibling as Fiber | null)
    stack.push({ fiber: child, parentRendered: false });
  while (stack.length && origins.length < 30) {
    const { fiber, parentRendered } = stack.pop() as { fiber: Fiber; parentRendered: boolean };
    let renderedHere = parentRendered;
    if (componentTags.has(fiber.tag)) {
      renderedHere = (fiber.flags & 1) !== 0;
      if (renderedHere && !parentRendered) {
        const path: string[] = [];
        for (let up = fiber.return; up && path.length < 4; up = up.return) {
          const name = componentTags.has(up.tag) ? componentName(up) : undefined;
          if (name && !name.startsWith("$")) path.unshift(name);
        }
        const why =
          fiber.alternate === null
            ? "montage"
            : fiber.memoizedProps === fiber.alternate.memoizedProps
              ? "props identiques"
              : "props changées";
        origins.push(`${[...path, componentName(fiber) ?? "?"].join(" > ")} (${why})`);
      }
    }
    const touched =
      (fiber.actualDuration === undefined || fiber.actualDuration !== 0) &&
      (fiber.alternate === null || fiber.alternate.child !== fiber.child);
    if (!touched) continue;
    for (let child = fiber.child as Fiber | null; child; child = child.sibling as Fiber | null)
      stack.push({ fiber: child, parentRendered: renderedHere });
  }
  return origins;
}

let commitLog: Array<{ rendus: number; origines: string[] }> = [];
const reportsByCommit: Record<string, typeof commitLog> = {};
let lastRoot: Fiber | undefined;
const stop = onReactCommit((root) => {
  lastRoot = root.current as Fiber;
  const components = collectRenderedComponents(lastRoot);
  rendered += components.length;
  commits += 1;
  for (const { name } of components) byComponent.set(name, (byComponent.get(name) ?? 0) + 1);
  commitLog.push({ rendus: components.length, origines: commitOrigins(lastRoot) });
});

const settled = (ms = 400) => act(() => new Promise<void>((resolve) => setTimeout(resolve, ms)));

/** Mesure une étape : de l’action jusqu’au calme. */
async function step(name: string, action: () => Promise<unknown>) {
  rendered = 0;
  commits = 0;
  byComponent = new Map();
  commitLog = [];
  await action();
  await settled();
  measured[name] = { montés: lastRoot ? mountedComponents(lastRoot) : 0, rendus: rendered };
  const top = [...byComponent].sort((a, b) => b[1] - a[1]).slice(0, 40);
  reports[name] = { commits, composants: Object.fromEntries(top) };
  reportsByCommit[name] = commitLog;
}

afterAll(() => {
  stop();
  if (process.env.RENDER_BUDGETS !== "write") return;
  const tightened = Object.fromEntries(
    Object.entries(measured).map(([name, budget]) => {
      const before = baseline[name];
      return [
        name,
        before
          ? { montés: Math.min(before.montés, budget.montés), rendus: Math.min(before.rendus, budget.rendus) }
          : budget,
      ];
    }),
  );
  writeFileSync(baselineFile, `${JSON.stringify({ ...baseline, ...tightened }, null, 2)}\n`);
});

beforeEach(() => {
  resetModules();
  resetOpenViews();
  clearPageMemory();
  useShell.setState({ ...useShell.getInitialState(), profile: "creator" }, true);
  useBadges.setState({ counts: {} });
});

it("chaque page monte et rend au plus son budget de composants", async () => {
  // Muet : ce qui joint un service ou lance un processus. Le parcours ne dépend ni du réseau ni des agents.
  const mute = ({ command, args }: Call) =>
    (command === "marketplace.updates" && args.refresh === true) ||
    ["agents.probe", "clients.test", "python.envs", "marketplace.publications", "modules.setup"].includes(command);
  const backend = new FakeBackend().install().withSpace("/Users/lea/Maison", "Maison", builtModules());
  const answer = backend.invoke.bind(backend);
  backend.invoke = async (command, args) => {
    if (mute({ command, args })) return new Promise(() => undefined);
    return answer(command, args);
  };
  useHarnesses.setState({ probes: {} });
  localStorage.setItem("alfred.agents.installed", JSON.stringify(["claude"]));
  const user = userEvent.setup();
  const footer = () => within(screen.getByRole("treegrid", { name: "Navigation du bas" }));

  await step("démarrage", async () => {
    render(<App />);
    expect(await screen.findByText("Que puis-je faire pour vous ?")).toBeVisible();
  });
  const navigation = await findNavigation();
  await step("page Suivi", async () => {
    await user.click(await within(navigation).findByRole("row", { name: "Suivi" }));
    expect(await screen.findByTitle("Tâches")).toBeVisible();
  });
  await step("Modules", async () => {
    await user.click(footer().getByRole("row", { name: "Création" }));
    // La vue est chargée à part (lazy) : l’étape attend son contenu.
    expect(
      await within(await screen.findByRole("grid", { name: "Modules développés ici" })).findByRole("row", {
        name: "Suivi",
      }),
    ).toBeVisible();
  });
  await step("Activité", async () => {
    await user.click(footer().getByRole("row", { name: "Activité" }));
    expect(await screen.findByRole("button", { name: "Nouvelle automatisation" })).toBeVisible();
  });
  await step("Réglages", async () => {
    await user.click(screen.getByRole("button", { name: "Réglages" }));
    expect(await screen.findByRole("dialog", { name: /Réglages/ })).toBeVisible();
  });
  await step("Réglages fermés", async () => {
    await user.keyboard("{Escape}");
  });
  // Les marketplaces sont dans Réglages › Modules › Découvrir : la liste, sans fenêtre ni panneau tant que rien n’est choisi.
  // Mesurée à part, après les autres étapes, pour qu’elles gardent leur point de départ.
  await user.click(screen.getByRole("button", { name: "Réglages" }));
  expect(await screen.findByRole("dialog", { name: /Réglages/ })).toBeVisible();
  await user.click(screen.getByRole("button", { name: "Modules" }));
  await settled();
  await step("Réglages, Marketplaces", async () => {
    await user.click(screen.getByRole("tab", { name: "Découvrir" }));
    expect(await screen.findByRole("heading", { name: "Marketplaces de modules" })).toBeVisible();
  });

  const over = Object.entries(measured).flatMap(([name, { montés, rendus }]) => {
    const budget = baseline[name];
    if (!budget) return [`${name} : pas de budget (RENDER_BUDGETS=write l’ajoute).`];
    return [
      ...(montés > budget.montés ? [`${name} : ${montés} composants montés (au plus ${budget.montés})`] : []),
      ...(rendus > budget.rendus ? [`${name} : ${rendus} rendus (au plus ${budget.rendus})`] : []),
    ];
  });
  // Un dépassement montre, pour chaque étape en cause, le nombre de commits de React et les composants qui rendent
  // le plus : la cause se lit dans la sortie du test (CI comprise), sans relancer.
  const failing = Object.fromEntries(
    Object.keys(measured)
      .filter((name) => over.some((line) => line.startsWith(`${name} :`)))
      .map((name) => [name, reports[name]]),
  );
  if (over.length) console.error(`Rendus par composant, étapes en dépassement :\n${JSON.stringify(failing, null, 2)}`);
  const failingCommits = Object.fromEntries(Object.keys(failing).map((name) => [name, reportsByCommit[name]]));
  if (over.length)
    console.error(`Commit par commit, étapes en dépassement :\n${JSON.stringify(failingCommits, null, 2)}`);
  if (process.env.RENDER_BUDGETS_REPORT)
    writeFileSync(process.env.RENDER_BUDGETS_REPORT, JSON.stringify({ reports, reportsByCommit }, null, 2));
  expect(over, JSON.stringify(measured, null, 2)).toEqual([]);
});
