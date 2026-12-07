/**
 * Parcours de chargement des pièces partagées : états suivis par les pages, stores de domaine, cadre des fonctions,
 * brouillons, page d’attente d’un service lent. Le cœur ou le service est muet, lent ou en échec.
 */
import { act, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

vi.mock("../src/lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../src/lib/native")>()),
  invoke: vi.fn(),
  onNativeEvent: vi.fn(() => () => undefined),
  inTauri: true,
}));

import { resetComposerDrafts, useComposerDrafts } from "../src/features/agent/drafts";
import { SetupGate, VERIFY_WAIT_MS } from "../src/features/setup/SetupGate";
import { invoke, onNativeEvent } from "../src/lib/native";
import type { Snapshot } from "../src/lib/types";
import { createDomainStore } from "../src/shell/domainStore";
import { callFunction, HOST_READY_MS } from "../src/shell/functionHost";
import { createStateHub, type StatePush, type StateRead } from "../src/shell/sharedStates";
import { useShell } from "../src/shell/store";

vi.setConfig({ testTimeout: 30_000 });

const never = () => new Promise<never>(() => undefined);
const flush = (ms = 0) => act(() => vi.advanceTimersByTimeAsync(ms));

beforeEach(() => {
  vi.useFakeTimers();
  vi.mocked(invoke).mockReset();
  useShell.setState(useShell.getInitialState(), true);
});
afterEach(() => {
  resetComposerDrafts();
  vi.useRealTimers();
});

it("états suivis : un refus se voit et se redemande, un changement n’est pas perdu, un muet ne retient personne", async () => {
  let value = 1;
  let refuse = true;
  let held: (() => void) | undefined;
  const reads: string[] = [];
  const services = {
    get: vi.fn(async (_owner: string, { name }: { name: string }): Promise<StateRead> => {
      reads.push(name);
      const read = value;
      if (name === "a" && reads.length === 1) await new Promise<void>((resolve) => (held = resolve));
      return { value: read, empty: false, deps: [name] };
    }),
    subscribe: vi.fn((_owner: string, { name }: { name: string }): Promise<string> => {
      if (name === "muet") return never();
      return refuse && name === "refus" ? Promise.reject(new Error("module absent")) : Promise.resolve(`id-${name}`);
    }),
    unsubscribe: vi.fn(async () => null),
    renew: vi.fn(async (ids: string[]): Promise<unknown> => ({ renewed: ids.length })),
    refresh: vi.fn(async (): Promise<unknown> => {
      throw new Error("service injoignable");
    }),
  };
  const hub = createStateHub<string>(services);
  const last = new Map<string, StatePush>();
  const follow = (name: string) => hub.watch("page", { name }, (state) => void last.set(name, state));
  const id = follow("a");
  // Le changement arrive pendant la première lecture, partie avant lui : elle se refait.
  value = 2;
  hub.changed(["a"]);
  held?.();
  await flush();
  expect(last.get("a")?.data).toBe(2);

  follow("muet");
  follow("refus");
  await flush();
  expect(last.get("refus")).toMatchObject({ data: 2, error: { message: "module absent" } });

  // « Actualiser » refusé : la valeur reste, l’échec se voit.
  await hub.refresh(id);
  expect(last.get("a")).toMatchObject({ data: 2, refreshing: false, error: { message: "service injoignable" } });

  // Renouveler ne dépend pas de l’abonnement muet ; le refusé se redemande.
  refuse = false;
  await hub.renew();
  await flush();
  expect(services.renew).toHaveBeenCalledWith(["id-a"]);
  expect(last.get("refus")?.error).toBeUndefined();

  // Poste en veille : le cœur a oublié les abonnements, ils se reprennent.
  services.renew.mockResolvedValueOnce({ renewed: 0 });
  const before = services.subscribe.mock.calls.length;
  await hub.renew();
  await flush();
  expect(services.subscribe.mock.calls.length).toBe(before + 2);

  // Une rafale de cent annonces pendant une lecture : deux lectures, pas cent.
  reads.length = 0;
  for (let index = 0; index < 100; index++) hub.changed(["a"]);
  await flush();
  expect(reads.filter((name) => name === "a").length).toBeLessThanOrEqual(2);
});

it("store de domaine : lecture plus lente que la rafale, affichée quand même ; réponse dépassée écartée", async () => {
  let emit: () => void = () => undefined;
  vi.mocked(onNativeEvent).mockImplementation((_name, handler) => {
    emit = () => handler(null);
    return () => undefined;
  });
  let reads = 0;
  let answer = () => new Promise<number>((resolve) => setTimeout(() => resolve(++reads), 600));
  let started = 0;
  const store = createDomainStore<number>({
    name: "essai",
    read: () => {
      started++;
      return answer();
    },
    events: ["x"],
  });
  const release = store.retain();
  for (let index = 0; index < 60; index++) {
    emit();
    await flush(50);
  }
  // Trois secondes de rafale : la valeur a avancé, sans empiler une lecture par événement.
  expect(store.useStore.getState().data).toBeGreaterThanOrEqual(2);
  expect(started).toBeLessThanOrEqual(5);
  await flush(5_000);

  // Une lecture muette ne retient pas la suivante demandée, et sa réponse tardive ne remplace rien.
  let late: (value: number) => void = () => undefined;
  answer = () => new Promise((resolve) => (late = resolve));
  void store.refresh();
  const slow = late;
  answer = async () => 100;
  await act(() => store.refresh());
  slow(1);
  await flush();
  expect(store.useStore.getState().data).toBe(100);
  release();
});

it("cadre des fonctions muet : l’appel échoue à temps, et quarante appels perdus ne bloquent pas les suivants", async () => {
  useShell.setState({
    info: { pageBase: "http://pages.test" } as never,
    snapshot: {
      path: "/e",
      modules: [],
      functions: [{ reference: "outils/lire", module: "outils", id: "lire", uses: {}, runtime: "ts", missing: false }],
    } as unknown as Snapshot,
  });
  vi.mocked(invoke).mockImplementation(async (command) => (command === "pages.frameKey" ? { key: "k" } : null));
  const outcomes: string[] = [];
  const call = () =>
    void callFunction("outils/lire", {}, "test").catch((error: Error) => void outcomes.push(error.message));
  for (let index = 0; index < 40; index++) call();
  await flush(HOST_READY_MS + 10);
  expect(outcomes).toHaveLength(40);
  expect(outcomes[0]).toContain("ne se sont pas chargées");
  expect(document.querySelector("iframe")).toBeNull();
  outcomes.length = 0;
  call();
  await flush(HOST_READY_MS + 10);
  expect(outcomes[0]).toContain("ne se sont pas chargées");
});

it("brouillons : la saisie est prête sans attendre le disque, et un fichier non vérifié n’est pas un fichier absent", async () => {
  const draft = (path: string) => ({
    version: 1,
    text: `Texte ${path}`,
    attachments: [{ path, name: path }],
    pastes: [],
    references: [],
  });
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "settings.get")
      return Object.fromEntries(["muet", "erreur", "absent", "present"].map((id) => [id, draft(id)]));
    if (command !== "files.stat") return null;
    if (args?.path === "muet") return never();
    if (args?.path === "erreur") throw new Error("partage réseau injoignable");
    return { exists: args?.path === "present" };
  });
  await act(() => useComposerDrafts.getState().load());
  expect(useComposerDrafts.getState().ready).toBe(true);
  await flush();
  const kept = (id: string) => useComposerDrafts.getState().read(id).attachments.length;
  expect([kept("muet"), kept("erreur"), kept("absent"), kept("present")]).toEqual([1, 1, 0, 1]);
});

it("page dont le service ne répond pas à son test : elle s’affiche, les comptes se testent ensemble", async () => {
  const client = (id: string) => ({
    id,
    label: id,
    simple: true,
    instances: [{ id, label: id, status: "ready", lastTest: null }],
  });
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "clients.test") return never();
    if (command === "clients.list") return { clients: [client("a"), client("b")], needs: [], redirectUri: null };
    if (command === "modules.setup")
      return {
        modules: [
          {
            module: "boite",
            steps: ["a", "b"].map((id) => ({
              key: `boite/${id}`,
              module: "boite",
              moduleName: "Boîte",
              label: id,
              client: id,
              optional: false,
              state: "untested",
            })),
          },
        ],
      };
    return null;
  });
  render(
    <>
      <SetupGate module="boite">
        <p>Page</p>
      </SetupGate>
      <SetupGate module="boite">
        <p>Seconde page</p>
      </SetupGate>
    </>,
  );
  await flush(10);
  // Deux comptes, deux pages : deux tests, en même temps.
  expect(vi.mocked(invoke).mock.calls.filter(([command]) => command === "clients.test")).toHaveLength(2);
  await flush(VERIFY_WAIT_MS + 10);
  expect(screen.getByText("Page")).toBeInTheDocument();
  expect(screen.getByText("Seconde page")).toBeInTheDocument();
});
