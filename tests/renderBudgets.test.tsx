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
import { afterAll, beforeEach, expect, it, vi } from "vitest";
import { App } from "../src/App";
import { useHarnesses } from "../src/features/agent/harness";
import { resetModules } from "../src/features/modules/store";
import { useBadges } from "../src/shell/badges";
import { resetOpenViews } from "../src/shell/openViews";
import { clearPageMemory } from "../src/shell/pageMemory";
import { collectRenderedComponents } from "../src/shell/performance/reactRenderTracker";
import { useShell } from "../src/shell/store";
import { type Call, FakeBackend } from "./support/fakeBackend";
import { builtModules } from "./support/fixtures";
import { onReactCommit } from "./support/reactCommits";
import { findNavigation } from "./support/shell";

configure({ asyncUtilTimeout: 10_000 });
vi.setConfig({ testTimeout: 60_000 });

type Budget = { montés: number; rendus: number };
const baselineFile = join(import.meta.dirname, "renderBudgets.baseline.json");
const baseline: Record<string, Budget> = existsSync(baselineFile) ? JSON.parse(readFileSync(baselineFile, "utf8")) : {};
const measured: Record<string, Budget> = {};

type Fiber = Parameters<typeof collectRenderedComponents>[0] & { tag: number };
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
let lastRoot: Fiber | undefined;
const stop = onReactCommit((root) => {
  lastRoot = root.current as Fiber;
  rendered += collectRenderedComponents(lastRoot).length;
});

const settled = (ms = 400) => act(() => new Promise<void>((resolve) => setTimeout(resolve, ms)));

/** Mesure une étape : de l’action jusqu’au calme. */
async function step(name: string, action: () => Promise<unknown>) {
  rendered = 0;
  await action();
  await settled();
  measured[name] = { montés: lastRoot ? mountedComponents(lastRoot) : 0, rendus: rendered };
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
  useShell.setState(useShell.getInitialState(), true);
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
    await user.click(footer().getByRole("row", { name: "Plugins" }));
    expect(await screen.findByRole("tab", { name: "Modules (2)" })).toBeVisible();
    // La vue est chargée à part (lazy) : l’étape attend son contenu, pas seulement les onglets de la barre.
    expect(await screen.findByRole("heading", { name: "Modules" })).toBeVisible();
  });
  await step("Modules, onglet Catalogue", async () => {
    await user.click(screen.getByRole("tab", { name: /Marketplaces/ }));
    expect(await screen.findByRole("tab", { name: /Marketplaces/, selected: true })).toBeVisible();
    expect(await screen.findByRole("heading", { name: "Marketplaces" })).toBeVisible();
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

  const over = Object.entries(measured).flatMap(([name, { montés, rendus }]) => {
    const budget = baseline[name];
    if (!budget) return [`${name} : pas de budget (RENDER_BUDGETS=write l’ajoute).`];
    return [
      ...(montés > budget.montés ? [`${name} : ${montés} composants montés (au plus ${budget.montés})`] : []),
      ...(rendus > budget.rendus ? [`${name} : ${rendus} rendus (au plus ${budget.rendus})`] : []),
    ];
  });
  expect(over, JSON.stringify(measured, null, 2)).toEqual([]);
});
