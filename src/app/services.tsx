/**
 * Demandes que le backend adresse à l’interface : exécuter une fonction (agent, webhook, planification), rapporter
 * les erreurs des pages affichées, et faire accorder un accès par l’utilisateur.
 */

import { useEffect, useState } from "react";
import { Button, Modal } from "socle-ui";
import { bindAgentApp } from "../features/agent/agentApp";
import { isAgentsWindow } from "../features/agent/agentsWindow";
import { answerViewRequest, bindConversationViews, type ViewRequest } from "../features/agent/conversationViews";
import { watchMemoryAnnounce } from "../features/memory/announce";
import { SecretRevealHost } from "../features/vault/SecretReveal";
import { watchMeetingMic } from "../features/voice/meetingMic";
import { messages, useT } from "../i18n";
import { errorMessage } from "../lib/errors";
import { catchUpRequests, inTauri, invoke, noteRequest, notifySystem, onNativeEvent } from "../lib/native";
import { answerThemeRequest } from "../shell/agentThemes";
import { onCoreCatchUp } from "../shell/coreLag";
import { frameErrors } from "../shell/frameErrors";
import { type FrameLogQuery, readFrameLogs } from "../shell/frameLogs";
import {
  callFunction,
  cancelAgentCode,
  cancelPassage,
  receiveStatesChanged,
  rereadStates,
  runAgentCode,
} from "../shell/functionHost";
import type { MockupRequest } from "../shell/mockups";
import { type NotificationInput, notify } from "../shell/notifications";
import {
  capturePage,
  pressPrimaryAction,
  reviewPages,
  SnapshotFrames,
  screenshotMockup,
  screenshotPage,
} from "../shell/pageSnapshot";
import { pageWindowReference } from "../shell/pageWindowMode";
import { useShell } from "../shell/store";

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
  return invoke("ui.resolve", { requestId, error: errorMessage(error) }).catch(() => undefined);
}

/**
 * Réserve une demande diffusée à toutes les interfaces ouvertes : `true` pour la seule qui l’exécute. Un cœur qui ne
 * répond pas la laisse à une autre fenêtre (ou au délai du cœur), qui en rendra l’erreur.
 */
function claim(requestId: string): Promise<boolean> {
  return invoke<boolean>("ui.claim", { requestId }).catch(() => false);
}

/**
 * Une fenêtre masquée ou réduite peut ne plus dessiner ses cadres : la capture y est essayée quand même (la webview
 * n’est pas suspendue, `backgroundThrottling: "disabled"`), mais bornée, pour ne pas faire attendre l’agent jusqu’au
 * délai du cœur (25 s, 90 s pour l’examen de `check`).
 */
export const HIDDEN_WINDOW =
  "La fenêtre d’Alfred est masquée ou réduite et la page ne s’y est pas dessinée à temps : capture impossible. Continue sans capture et dis-le à l’utilisateur ; ne réessaie pas.";

const isHidden = () => document.visibilityState === "hidden";

/** Seule attente de la capture : laisser passer une fenêtre visible, ou borner celle d’une fenêtre masquée. */
const pause = (ms: number) => new Promise<void>((done) => setTimeout(done, ms));

/**
 * Prend une demande de capture. Une fenêtre masquée laisse d’abord sa chance à une fenêtre visible, puis la traite
 * elle-même : sa capture passe par `withinHidden`. `true` : la demande est à traiter ici.
 */
export async function claimCapture(requestId: string, hidden = isHidden) {
  if (hidden()) await pause(1500);
  return claim(requestId);
}

/** Dans une fenêtre masquée, le travail a `ms` pour aboutir ; au-delà, il échoue avec `HIDDEN_WINDOW`. */
export function withinHidden<T>(work: Promise<T>, ms = 12_000, hidden = isHidden): Promise<T> {
  if (!hidden()) return work;
  const late = pause(ms).then((): never => {
    throw new Error(HIDDEN_WINDOW);
  });
  return Promise.race([work, late]);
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
      quiet?: boolean;
      /** Écoute « En continu » qui appelle (A-35). */
      passage?: string;
    };
    // La demande est diffusée à toutes les interfaces ouvertes : seule celle qui la réserve l’exécute.
    const claimed = await claim(call.requestId);
    if (!claimed) return;
    callFunction(
      call.function,
      call.input,
      call.caller,
      call.examples === true,
      {},
      { fed: call.fed === true, passage: call.passage, quiet: call.quiet === true },
    ).then(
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
  onNativeEvent("function:cancel", cancelPassage);
  bindAgentApp();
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
    withinHidden(
      capturePage(request.page, undefined, { examples: request.examples === true, selection: chosen(request) }),
    ).then(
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
      withinHidden(screenshotMockup(request.mockup, chosen(request))).then(
        (image) => resolve(request.requestId, image),
        (error) => reject(request.requestId, error),
      );
      return;
    }
    withinHidden(
      screenshotPage(request.page, {
        fullPage: request.fullPage === true,
        examples: request.examples === true,
        selection: chosen(request),
      }),
    ).then(
      (image) => resolve(request.requestId, image),
      (error) => reject(request.requestId, error),
    );
  });
  // Essai de l’action principale pour `verify` : la page, dans un cadre d’essai invisible, appuie son bouton plein.
  onNativeEvent("agent:pagePress", async (payload) => {
    const request = payload as { requestId: string; page: string; examples?: boolean; selection?: unknown };
    if (!(await claimCapture(request.requestId))) return;
    withinHidden(
      pressPrimaryAction(request.page, { examples: request.examples === true, selection: chosen(request) }),
    ).then(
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
    withinHidden(reviewPages(Array.isArray(request.pages) ? request.pages : []), 60_000).then(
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
  // Micro de réunion en panne (AP-13) : la réunion n’entend plus l’utilisateur ; dit une fois, par la fenêtre principale.
  if (!pageWindowReference() && !isAgentsWindow()) watchMeetingMic();
  // La mémoire est activée d’office (AP-131) : dit une fois, par la fenêtre principale.
  if (!pageWindowReference() && !isAgentsWindow()) watchMemoryAnnounce();
  // Toutes les fenêtres reçoivent ces nouvelles. La surimpression paraît dans la fenêtre que l’utilisateur regarde ; la
  // cloche et le système reviennent à la fenêtre principale, une seule fois.
  const isMain = () => !pageWindowReference() && !isAgentsWindow();
  const tellOnce = (notification: NotificationInput) => {
    const watched = document.hasFocus();
    if (isMain() || watched) notify({ ...notification, ...(watched ? {} : { quiet: true }) });
  };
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
    tellOnce({ title: message.title, description, tone: message.tone ?? "info", source: module ?? message.module });
    if (isMain()) void notifySystem(message.title, description).catch(() => false);
  });
  // Une tâche de fond se termine pendant que l’utilisateur fait autre chose : il en est prévenu.
  onNativeEvent("jobs:finished", (payload) => {
    const job = payload as { title: string; status: "done" | "failed"; error?: string; module: string };
    const module = useShell.getState().snapshot?.modules.find((candidate) => candidate.id === job.module)?.name;
    const text = messages().shell.services;
    tellOnce({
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
