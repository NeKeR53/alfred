/**
 * « Reprendre avec <agent> » (A-31) et alertes des passages (A-32) : le fil du responsable s’ouvre avec le compte rendu
 * en contexte ; un échec prévient avec « Ouvrir » et « Reprendre avec » ; un cœur muet n’ouvre rien et ne bloque pas.
 */
import { beforeEach, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(),
  notifySystem: vi.fn(async () => true),
  ensureThread: vi.fn(async (agent: string) => `fil-${agent}`),
  openThread: vi.fn(async () => undefined),
  setComposerDraft: vi.fn(),
  openActivity: vi.fn(),
}));
vi.mock("../../lib/native", () => ({
  invoke: mocks.invoke,
  notifySystem: mocks.notifySystem,
  onNativeEvent: vi.fn(() => () => undefined),
}));
vi.mock("../agent/threadActions", () => ({ ensureThread: mocks.ensureThread, openThread: mocks.openThread }));
vi.mock("../agent/drafts", () => ({ setComposerDraft: mocks.setComposerDraft }));
vi.mock("../../shell/openActivity", () => ({ openActivity: mocks.openActivity }));

import { useNotifications } from "../../shell/notifications";
import { resumeWithAgent, sayStopped, showAlert } from "./supervision";

const report = {
  automation: "tickets",
  name: "Tickets depuis les mails",
  owner: "jira",
  ownerName: "Jira",
  report: 12,
  at: "2026-12-20T10:00:00Z",
  status: "error",
  text: "Passage de l’automatisation « Tickets depuis les mails » (tickets) : échec : Jira ne répond pas.",
};

beforeEach(() => {
  vi.clearAllMocks();
  useNotifications.setState({ items: [], toasts: [] });
  mocks.invoke.mockImplementation(async (command: string) => (command === "automations.report" ? report : null));
});

it("« Reprendre avec » ouvre le fil du responsable avec le compte rendu du passage en contexte", async () => {
  await resumeWithAgent("tickets", 12);
  expect(mocks.invoke).toHaveBeenCalledWith("automations.report", { id: "tickets", report: 12 });
  expect(mocks.ensureThread).toHaveBeenCalledWith("jira", { name: "Jira" });
  expect(mocks.setComposerDraft).toHaveBeenCalledWith("fil-jira", {
    contexts: [{ id: "automation-tickets-12", title: "Passage de « Tickets depuis les mails »", text: report.text }],
  });
  expect(mocks.openThread).toHaveBeenCalledWith("jira");
  // Reprendre vaut avoir vu l’échec : le compteur de l’entrée de Jira s’efface.
  expect(mocks.invoke).toHaveBeenCalledWith("automations.seen", { owner: "jira" });
});

it("un cœur qui refuse : rien ne s’ouvre, l’erreur se dit", async () => {
  mocks.invoke.mockRejectedValue(new Error("L’automatisation « tickets » n’existe pas."));
  await resumeWithAgent("tickets");
  expect(mocks.openThread).not.toHaveBeenCalled();
  expect(useNotifications.getState().items[0]).toMatchObject({
    title: "Impossible de reprendre ce passage",
    tone: "error",
  });
});

it("un cœur qui ne répond jamais : la reprise attend sans rien bloquer ni ouvrir", async () => {
  mocks.invoke.mockImplementation(() => new Promise(() => undefined));
  void resumeWithAgent("tickets");
  await new Promise((resolve) => setTimeout(resolve, 20));
  expect(mocks.ensureThread).not.toHaveBeenCalled();
  expect(useNotifications.getState().items).toHaveLength(0);
});

it("un échec prévient : « Ouvrir » mène à son Historique, « Reprendre avec Jira » au fil de Jira", async () => {
  showAlert({
    kind: "failure",
    automation: "tickets",
    name: "Tickets depuis les mails",
    owner: "jira",
    ownerName: "Jira",
    error: "Jira ne répond pas.",
    report: 12,
  });
  const [shown] = useNotifications.getState().items;
  expect(shown).toMatchObject({ title: "« Tickets depuis les mails » a échoué", tone: "error", source: "Jira" });
  // Alfred le dit dans la pastille (AP-51) : le système ne le répète pas.
  expect(mocks.notifySystem).not.toHaveBeenCalled();
  expect(useNotifications.getState().toasts).toEqual([]);
  shown?.action?.run();
  expect(mocks.openActivity).toHaveBeenCalledWith({ history: { kind: "automation", subject: "tickets" } });
  expect(shown?.actions?.[0]?.label).toBe("Reprendre avec Jira");
  shown?.actions?.[0]?.run();
  await vi.waitFor(() => expect(mocks.openThread).toHaveBeenCalledWith("jira"));
});

it("« Me prévenir quand elle agit » : une notification d’information", () => {
  showAlert({ kind: "acted", automation: "echo", name: "Écho", owner: "alfred", ownerName: "Alfred", report: 3 });
  expect(useNotifications.getState().items[0]).toMatchObject({ title: "« Écho » a agi", tone: "info" });
});

it("une écoute qui reprend : une notification d’information, qui mène à son Historique", () => {
  showAlert({
    kind: "recovered",
    automation: "ecouter",
    name: "Écouter",
    owner: "alfred",
    ownerName: "Alfred",
    report: 4,
  });
  const [shown] = useNotifications.getState().items;
  expect(shown).toMatchObject({ title: "« Écouter » a repris", tone: "info" });
  shown?.action?.run();
  expect(mocks.openActivity).toHaveBeenCalledWith({ history: { kind: "automation", subject: "ecouter" } });
});

it("un travail qui n’est plus fait (AP-185) : une erreur qui dit depuis quand", () => {
  showAlert({
    kind: "stuck",
    automation: "releve",
    name: "Relevé",
    owner: "alfred",
    ownerName: "Alfred",
    report: null,
    since: "2026-12-29T09:07:00Z",
  });
  const [shown] = useNotifications.getState().items;
  expect(shown?.tone).toBe("error");
  expect(shown?.title).toMatch(/^« Relevé » n’a pas été fait depuis .*\d/);
});

it("les automatisations arrêtées se disent avec leurs noms, et se confient à Alfred (A-36)", async () => {
  mocks.invoke.mockResolvedValue({ names: ["Mails", "Disque"] });
  await sayStopped();
  expect(mocks.invoke).toHaveBeenCalledWith("automations.stoppedNotice");
  const [told] = useNotifications.getState().items;
  expect(told).toMatchObject({
    title: "2 automatisations arrêtées",
    description:
      "Elles lançaient un agent directement : Mails, Disque. Rien n’est effacé. Alfred peut les convertir en scripts.",
  });
  expect(mocks.openThread).not.toHaveBeenCalled();
  told?.action?.run();
  await vi.waitFor(() => expect(mocks.openThread).toHaveBeenCalled());
  expect(mocks.setComposerDraft).toHaveBeenCalledWith(expect.any(String), {
    text: "Ces automatisations lancent un agent directement : Mails, Disque. Convertis-les en scripts, sans changer leurs id.",
  });
});

it("rien d’arrêté, ou un cœur qui refuse : aucune notification", async () => {
  mocks.invoke.mockResolvedValue(null);
  await sayStopped();
  mocks.invoke.mockRejectedValue(new Error("Aucun espace ouvert."));
  await sayStopped();
  expect(useNotifications.getState().items).toHaveLength(0);
});
