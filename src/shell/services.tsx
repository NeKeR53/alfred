/**
 * Demandes que le backend adresse à l’interface : exécuter une fonction (agent, webhook, planification), rapporter
 * les erreurs des pages affichées, et faire accorder un accès par l’utilisateur.
 */

import { useEffect, useState } from "react";
import { Button, Modal } from "socle-ui";
import { isAgentsWindow } from "../features/agent/agentsWindow";
import { SecretRevealHost } from "../features/vault/SecretReveal";
import { messages, useT } from "../i18n";
import { catchUpRequests, inTauri, invoke, noteRequest, notifySystem, onNativeEvent } from "../lib/native";
import { answerViewRequest, bindConversationViews, type ViewRequest } from "../features/agent/conversationViews";
import { answerThemeRequest } from "./agentThemes";
import { onCoreCatchUp } from "./coreLag";
import { frameErrors } from "./frameErrors";
import { type FrameLogQuery, readFrameLogs } from "./frameLogs";
import { callFunction, cancelAgentCode, receiveStatesChanged, rereadStates, runAgentCode } from "./functionHost";
import type { MockupRequest } from "./mockups";
import { notify } from "./notifications";
import {
  capturePage,
  pressPrimaryAction,
  reviewPages,
  SnapshotFrames,
  screenshotMockup,
  screenshotPage,
} from "./pageSnapshot";
import { pageWindowReference } from "./pageWindowMode";
import { useShell } from "./store";

interface PermissionRequest {
  requestId: string;
  subject: { kind: string; module: string; reference: string };
  resource: string;
  label: string;
}

/** Relance Alfred sur sa nouvelle version (commande Tauri `alfred_restart`). */
async function relaunch() {
  if (!inTauri) return;
  const { invoke: tauriInvoke } = await import("@tauri-apps/api/core");
  await tauriInvoke("alfred_restart").catch(() => undefined);
}

function resolve(requestId: string, result: unknown) {
  return invoke("ui.resolve", { requestId, result }).catch(() => undefined);
}

/** Élément choisi pour la capture d’un panneau : présent seulement si l’agent l’a donné (même `null`). */
function chosen(request: { selection?: unknown }): { value: unknown } | undefined {
  return "selection" in request && request.selection !== undefined ? { value: request.selection } : undefined;
}

function reject(requestId: string, error: unknown) {
  return invoke("ui.resolve", { requestId, error: error instanceof Error ? error.message : String(error) }).catch(
    () => undefined,
  );
}

/**
 * Réserve une demande diffusée à toutes les interfaces ouvertes : `true` pour la seule qui l’exécute. Un cœur qui ne
 * répond pas la laisse à une autre fenêtre (ou au délai du cœur), qui en rendra l’erreur.
 */
function claim(requestId: string): Promise<boolean> {
  return invoke<boolean>("ui.claim", { requestId }).catch(() => false);
}

/** Une fenêtre masquée ou réduite ne dessine pas ses cadres : une capture y attendrait jusqu’au délai du cœur. */
export const HIDDEN_WINDOW =
  "La fenêtre d’Alfred est masquée ou réduite : aucune page ne s’y dessine, la capture est impossible. Continue sans capture et dis-le à l’utilisateur ; ne réessaie pas.";

/**
 * Prend une demande de capture. Une fenêtre masquée laisse d’abord sa chance à une fenêtre visible ; si elle la prend
 * quand même, elle répond tout de suite par `HIDDEN_WINDOW` au lieu de faire attendre l’agent 25 s (capture) ou 90 s
 * (examen de `check`) pour rien. `true` : la demande est à traiter ici.
 */
export async function claimCapture(requestId: string, hidden = () => document.visibilityState === "hidden") {
  if (hidden()) await new Promise((done) => setTimeout(done, 1500));
  const claimed = await claim(requestId);
  if (!claimed) return false;
  if (!hidden()) return true;
  await reject(requestId, new Error(HIDDEN_WINDOW));
  return false;
}

let bound = false;
const permissionListeners = new Set<(request: PermissionRequest) => void>();
const waitingPermissions: PermissionRequest[] = [];

function bind() {
  if (bound) return;
  bound = true;
  // Événements perdus : les demandes qui attendent toujours arrivent quand même, et les états affichés se relisent.
  onCoreCatchUp(catchUpRequests);
  onCoreCatchUp(rereadStates);
  onNativeEvent("function:call", async (payload) => {
    const call = payload as {
      requestId: string;
      function: string;
      input: unknown;
      caller: string;
      examples?: boolean;
      /** Le cœur alimente lui-même les états avec la sortie (`functions::call_in`). */
      fed?: boolean;
    };
    // La demande est diffusée à toutes les interfaces ouvertes : seule celle qui la réserve l’exécute.
    const claimed = await claim(call.requestId);
    if (!claimed) return;
    callFunction(call.function, call.input, call.caller, call.examples === true, {}, { fed: call.fed === true }).then(
      (output) => resolve(call.requestId, output),
      (error) => reject(call.requestId, error),
    );
  });
  // Code Mode (`alfred run`) : une seule interface exécute le code de l’agent, dans un cadre neuf.
  onNativeEvent("agent:code", async (payload) => {
    const request = payload as { requestId: string; run: string; key: string; input: unknown; timeoutMs: number };
    const claimed = await claim(request.requestId);
    if (!claimed) return;
    runAgentCode(request).then(
      (result) => resolve(request.requestId, result),
      (error) => reject(request.requestId, error),
    );
  });
  onNativeEvent("agent:codeCancel", cancelAgentCode);
  // Thèmes de l’agent : une seule interface lit, vérifie, enregistre ou active ; les autres fenêtres suivent.
  onNativeEvent("agent:theme", async (payload) => {
    const request = payload as Parameters<typeof answerThemeRequest>[0] & { requestId: string };
    const claimed = await claim(request.requestId);
    if (!claimed) return;
    answerThemeRequest(request).then(
      (result) => resolve(request.requestId, result),
      (error) => reject(request.requestId, error),
    );
  });
  // Vue de conversation ouverte par l’agent (`alfred view open`) : une seule interface l’enregistre avec la conversation.
  bindConversationViews();
  onNativeEvent("agent:view", async (payload) => {
    const request = payload as ViewRequest & { requestId: string };
    const claimed = await claim(request.requestId);
    if (!claimed) return;
    answerViewRequest(request).then(
      (result) => resolve(request.requestId, result),
      (error) => reject(request.requestId, error),
    );
  });
  // Un état ou une entité a changé dans le cœur : les pages abonnées qui en dépendent se relisent, sans requête.
  onNativeEvent("states:changed", receiveStatesChanged);
  onNativeEvent("agent:frameErrors", (payload) => {
    const request = payload as { requestId: string; module?: string | null };
    const errors = [...frameErrors.entries()]
      .filter(([reference]) => !request.module || reference.startsWith(`${request.module}/`))
      .map(([page, error]) => ({ page, ...error }));
    void resolve(request.requestId, errors);
  });
  onNativeEvent("agent:pageLogs", (payload) => {
    const request = payload as FrameLogQuery & { requestId: string };
    void resolve(request.requestId, readFrameLogs(request));
  });
  onNativeEvent("agent:pageSnapshot", async (payload) => {
    const request = payload as { requestId: string; page: string; examples?: boolean; selection?: unknown };
    // Une seule interface capture la page, même si plusieurs fenêtres sont ouvertes.
    if (!(await claimCapture(request.requestId))) return;
    capturePage(request.page, undefined, { examples: request.examples === true, selection: chosen(request) }).then(
      (snapshot) => resolve(request.requestId, snapshot),
      (error) => reject(request.requestId, error),
    );
  });
  onNativeEvent("agent:pageScreenshot", async (payload) => {
    const request = payload as {
      requestId: string;
      page: string;
      fullPage?: boolean;
      examples?: boolean;
      selection?: unknown;
      mockup?: MockupRequest;
    };
    if (!(await claimCapture(request.requestId))) return;
    if (request.mockup) {
      screenshotMockup(request.mockup, chosen(request)).then(
        (image) => resolve(request.requestId, image),
        (error) => reject(request.requestId, error),
      );
      return;
    }
    screenshotPage(request.page, {
      fullPage: request.fullPage === true,
      examples: request.examples === true,
      selection: chosen(request),
    }).then(
      (image) => resolve(request.requestId, image),
      (error) => reject(request.requestId, error),
    );
  });
  // Essai de l’action principale pour `verify` : la page, dans un cadre d’essai invisible, appuie son bouton plein.
  onNativeEvent("agent:pagePress", async (payload) => {
    const request = payload as { requestId: string; page: string; examples?: boolean; selection?: unknown };
    if (!(await claimCapture(request.requestId))) return;
    pressPrimaryAction(request.page, { examples: request.examples === true, selection: chosen(request) }).then(
      (result) => resolve(request.requestId, result),
      (error) => reject(request.requestId, error),
    );
  });
  // Examen des pages pour `check` : chaque page mesurée dans des cadres invisibles, une page après l’autre.
  onNativeEvent("agent:pageReview", async (payload) => {
    const request = payload as {
      requestId: string;
      pages?: { page: string; examples?: boolean; panel?: boolean }[];
    };
    if (!(await claimCapture(request.requestId))) return;
    reviewPages(Array.isArray(request.pages) ? request.pages : []).then(
      (reviews) => resolve(request.requestId, reviews),
      (error) => reject(request.requestId, error),
    );
  });
  // Réglages faits par l’agent (coffre, validation d’un client, accord d’accès) : l’utilisateur en est informé.
  onNativeEvent("agent:notice", (payload) => {
    const notice = payload as { title: string; description?: string };
    notify({ title: notice.title, description: notice.description, tone: "info", source: messages().shell.agent });
  });
  // Nouvelle version d’Alfred déposée pendant qu’il tourne (socle-ui republié, redéploiement) : la fenêtre
  // principale propose de relancer ; la notification reste jusqu’au choix.
  onNativeEvent("app:updated", () => {
    if (pageWindowReference() || isAgentsWindow()) return;
    const text = messages().shell.services;
    notify({
      title: text.updateReady,
      description: text.updateDescription,
      tone: "info",
      persistent: true,
      dedupeKey: "app:updated",
      action: { label: text.relaunch, run: () => void relaunch() },
    });
  });
  // Notification venue du code d’un module hors page (`alfred.notify` en Python, script) : comme `shell.notify`.
  onNativeEvent("module:notify", (payload) => {
    const message = payload as {
      module: string;
      title: string;
      description?: string | null;
      tone?: "info" | "success" | "warning" | "error";
    };
    const module = useShell.getState().snapshot?.modules.find((candidate) => candidate.id === message.module)?.name;
    const description = message.description ?? undefined;
    notify({ title: message.title, description, tone: message.tone ?? "info", source: module ?? message.module });
    void notifySystem(message.title, description).catch(() => false);
  });
  // Une tâche de fond se termine pendant que l’utilisateur fait autre chose : il en est prévenu.
  onNativeEvent("jobs:finished", (payload) => {
    const job = payload as { title: string; status: "done" | "failed"; error?: string; module: string };
    const module = useShell.getState().snapshot?.modules.find((candidate) => candidate.id === job.module)?.name;
    const text = messages().shell.services;
    notify({
      title: job.status === "done" ? text.jobDone(job.title) : text.jobFailed(job.title),
      description: job.status === "done" ? module : job.error,
      tone: job.status === "done" ? "success" : "error",
      source: module ?? job.module,
    });
  });
  onNativeEvent("permission:ask", (payload) => {
    const request = payload as PermissionRequest;
    if (permissionListeners.size === 0) waitingPermissions.push(request);
    for (const listener of permissionListeners) listener(request);
  });
}

/** « à » suivi du libellé de la ressource, contracté : « au client Jira », « à la fonction notes/compter ». */
export function toResource(label: string): string {
  if (label.startsWith("le ")) return `au ${label.slice(3)}`;
  if (label.startsWith("les ")) return `aux ${label.slice(4)}`;
  return `à ${label}`;
}

/** Qui demande : le titre est écrit par l’agent, la référence (module/page) dit d’où vient vraiment la demande. */
export function subjectLabel(request: Pick<PermissionRequest, "subject">): string {
  const snapshot = useShell.getState().snapshot;
  const text = messages().shell.services;
  if (request.subject.kind === "function") {
    const module = snapshot?.modules.find((candidate) => candidate.id === request.subject.module);
    return module && module.name !== request.subject.module
      ? text.moduleFunctions(module.name, request.subject.module)
      : text.moduleFunctionsId(request.subject.module);
  }
  const pages = [
    ...(snapshot?.sections.flatMap((section) =>
      section.pages.flatMap((page) => [page, ...(page.panel ? [page.panel] : [])]),
    ) ?? []),
    ...(snapshot?.settingsPages ?? []),
  ];
  const page = pages.find((candidate) => candidate.reference === request.subject.reference);
  return page && page.title !== request.subject.reference
    ? text.pageSubject(page.title, request.subject.reference)
    : text.pageSubjectId(request.subject.reference);
}

/**
 * Demande d’accord : la première fois qu’une page ou les fonctions d’un module utilisent un client ou une fonction
 * d’un autre module, l’utilisateur décide. La réponse est mémorisée par Alfred, hors de l’espace.
 */
export function ShellServices() {
  const t = useT();
  const [queue, setQueue] = useState<PermissionRequest[]>([]);

  useEffect(() => {
    bind();
    const listener = (request: PermissionRequest) => setQueue((current) => [...current, request]);
    permissionListeners.add(listener);
    if (waitingPermissions.length) setQueue((current) => [...current, ...waitingPermissions.splice(0)]);
    // Une fenêtre ouverte pendant qu’une question attend (fenêtre de page) l’affiche aussi : la réponse donnée
    // ici ou ailleurs la retire partout.
    void invoke<PermissionRequest[]>("ui.waiting", { name: "permission:ask" }).then(
      (answer) => {
        const waiting = Array.isArray(answer) ? answer : [];
        for (const request of waiting) noteRequest(request.requestId);
        setQueue((current) => [
          ...current,
          ...waiting.filter((request) => !current.some((known) => known.requestId === request.requestId)),
        ]);
      },
      () => undefined,
    );
    // Tranchée ailleurs (une autre fenêtre, ou un délai dépassé) : la demande ne reste pas affichée ici.
    const stopResolved = onNativeEvent("ui:resolved", (payload) => {
      const { requestId } = payload as { requestId: string };
      setQueue((current) => current.filter((item) => item.requestId !== requestId));
    });
    return () => {
      permissionListeners.delete(listener);
      stopResolved();
    };
  }, []);

  const request = queue[0];
  const answer = (granted: boolean) => {
    if (!request) return;
    void resolve(request.requestId, { granted });
    setQueue((current) => current.slice(1));
  };

  return (
    <>
      <SnapshotFrames />
      <SecretRevealHost />
      {request ? (
        <Modal
          isOpen
          size="sm"
          title={t.shell.services.accessTitle(request.label, toResource(request.label))}
          description={t.shell.services.accessDescription(subjectLabel(request), request.label)}
          onOpenChange={(open) => {
            if (!open) answer(false);
          }}
          footer={
            <>
              <Button onPress={() => answer(false)}>{t.shell.services.refuse}</Button>
              <Button variant="primary" autoFocus onPress={() => answer(true)}>
                {t.shell.services.allow}
              </Button>
            </>
          }
        />
      ) : null}
    </>
  );
}
