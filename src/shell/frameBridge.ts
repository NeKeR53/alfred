/**
 * Traite les demandes d’un cadre isolé. L’identité du demandeur (module, page) est fixée par la coquille à partir
 * du cadre qui a émis le message, jamais par le contenu du message : une page ne peut pas se faire passer pour une
 * autre.
 */

import { messages } from "../i18n";
import { errorMessage } from "../lib/errors";
import {
  AlfredError,
  invoke,
  notifySystem,
  openExternal,
  openPageWindow,
  pickFiles,
  pickFolder,
  pickSaveFile,
} from "../lib/native";
import { acceptFileDrops, refuseFileDrops } from "./fileDrop";
import { frameContext } from "./frameContext";
import { DRY_RUN_READS, dryRunOf, readsOnly } from "./frameDryRun";
import {
  declaredReference,
  type FrameIdentity,
  type FramePush,
  holderOf,
  ownPageId,
  type Params,
} from "./frameIdentity";
import { notificationActions } from "./frameNotifications";
import { selectionListeners, selections } from "./frameSelection";
import { frameServices, peers, type StateWatch } from "./frameServices";
import {
  badgeTarget,
  badgeValue,
  lastFixedTab,
  MENU_TARGET,
  pageTitle,
  viewSection,
  viewTarget,
  windowOptions,
} from "./frameTargets";
import { sectionZone, takePendingEntryActions } from "./menuZones";
import { answerMockup, MOCKUP_MODULE } from "./mockups";
import { notify } from "./notifications";
import { cleanView, closeView, type OpenedView, openView, useOpenViews, viewKey } from "./openViews";
import { openedPageMemory, rememberPageValue } from "./pageMemory";
import { slots } from "./slots";
import { useShell } from "./store";
import { setTopBarActions } from "./topBarActions";
import { declareTopBarSearch, removeTopBarSearch, setTopBarQuery, topBarQueryOf } from "./topBarSearchStore";

/** Enregistrements qu’une page de réunions peut importer. */
const MEETING_AUDIO = ["wav", "mp3", "m4a", "mp4", "aac", "flac", "ogg", "oga", "mov"];

/** Champs d’un appel de compte, communs à la requête, au téléchargement et au flux. */
const CLIENT_CALL = [
  "client",
  "instance",
  "method",
  "path",
  "query",
  "headers",
  "body",
  "form",
  "multipart",
  "file",
] as const;

/** Garde de `params` les seuls champs nommés, et seulement ceux qui sont présents. */
function pick(params: Params, names: readonly string[]): Params {
  const picked: Params = {};
  for (const name of names) if (Object.hasOwn(params, name)) picked[name] = params[name];
  return picked;
}

/** Types qu’une page accepte au dépôt (`useFileDrop({ accept })`) : des extensions, sans point ; `null` : tous. */
function dropExtensions(value: unknown): string[] | null {
  if (value === undefined || value === null) return null;
  if (!Array.isArray(value) || value.some((item) => typeof item !== "string"))
    throw new AlfredError({
      message: 'Les types acceptés sont des extensions : useFileDrop({ accept: ["pdf"], onFiles }).',
    });
  const extensions = value.map((item: string) => item.trim().replace(/^\./, "").toLowerCase()).filter(Boolean);
  return extensions.length ? extensions : null;
}

/** Paramètres d’un état passés par le cadre : un objet, sinon rien. */
function objectParams(value: unknown): { params?: Record<string, unknown> } {
  return value && typeof value === "object" && !Array.isArray(value)
    ? { params: value as Record<string, unknown> }
    : {};
}

/** États suivis par chaque cadre (`useAlfredState`), par identifiant choisi par le cadre. */
const watches = new WeakMap<FrameIdentity, Map<string, StateWatch>>();
const MAX_WATCHES = 200;

/** Un cadre qui disparaît (changement d’onglet, fermeture) ne laisse pas le micro ouvert derrière lui. */
export function releaseFrame(identity: FrameIdentity, presentation = true) {
  // Ses abonnements aux états partagés se ferment avec lui.
  for (const watch of watches.get(identity)?.values() ?? []) watch.unsubscribe();
  watches.delete(identity);
  // `presentation` faux : un autre cadre de la même page, affiché, garde la barre du haut.
  if (identity.kind === "page" && !identity.capture && presentation) {
    removeTopBarSearch(identity.reference);
    setTopBarActions(identity.reference, []);
  }
  // Son écoute et ses transcriptions de fichiers s’arrêtent : personne n’en lirait le texte.
  for (const method of ["voice.cancelListening", "voice.cancelTranscription"]) {
    void handleFrameRequest(identity, method, {}).catch(() => undefined);
  }
  // Les flux et WebSocket que ce cadre était seul à lire se ferment avec lui.
  if (identity.kind !== "function") void handleFrameRequest(identity, "channels.release", {}).catch(() => undefined);
  // Les objets Python que ce cadre a créés sont libérés avec lui.
  if (identity.kind !== "function") void handleFrameRequest(identity, "python.release", {}).catch(() => undefined);
}

export async function handleFrameRequest(
  identity: FrameIdentity,
  method: string,
  params: Params,
  /** Pousse un événement vers ce cadre (états partagés) ; absent, ces demandes sont refusées. */
  push?: FramePush,
): Promise<unknown> {
  if (identity.module === MOCKUP_MODULE) return answerMockup(method, () => frameContext(identity));
  // Cadre d’essai : rien ne change chez l’utilisateur. Une notification d’erreur est l’échec de l’action essayée.
  if (identity.dryRun && !DRY_RUN_READS.has(method) && !(method === "functions.call" && readsOnly(identity, params))) {
    const record = dryRunOf(identity.reference);
    if (method === "shell.notify" && params.tone === "error") {
      record.errors.push([params.title, params.description].filter(Boolean).map(String).join(" : ").slice(0, 300));
    } else if (record.intercepted.length < 20) {
      record.intercepted.push(method);
    }
    return null;
  }
  // Le backend reçoit la page déclarée (les accords valent pour toutes ses instances) et, à part, son instance.
  const subject = {
    kind: identity.kind,
    module: identity.module,
    reference: declaredReference(identity),
    ...(identity.instance ? { instance: identity.instance } : {}),
    ...(identity.accounts && Object.keys(identity.accounts).length > 0 ? { accounts: identity.accounts } : {}),
    ...(identity.examples ? { examples: true } : {}),
    ...(identity.passage ? { passage: identity.passage } : {}),
  };
  switch (method) {
    case "shell.context":
      return frameContext(identity);
    // État retenu de la page (`usePageState`) : par page affichée, instance comprise.
    case "shell.state.get":
      return openedPageMemory(identity.reference);
    case "shell.state.set":
      rememberPageValue(identity.reference, params.key, params.value);
      return null;
    case "shell.notify": {
      const title = String(params.title ?? "");
      const description = params.description ? String(params.description) : undefined;
      const actions = notificationActions(identity, params.actions);
      notify({
        title,
        description,
        tone: (params.tone as "info" | "success" | "warning" | "error") ?? "info",
        source: identity.reference,
        ...(actions.length ? { actions } : {}),
        ...(params.persistent ? { persistent: true } : {}),
      });
      // Alfred en arrière-plan : la notification part aussi au système (Rust vérifie le focus des fenêtres).
      await notifySystem(title, description).catch(() => false);
      return null;
    }
    // Recherche de la barre du haut (`useTopBarSearch`) : une par page affichée, jamais pour un panneau.
    case "shell.search.declare":
      if (identity.kind !== "page")
        throw new AlfredError({
          message: "La recherche de la barre du haut est réservée à une page : un panneau de droite n’en a pas.",
        });
      if (identity.capture) return { query: topBarQueryOf(identity.reference) };
      return declareTopBarSearch(identity.reference, params);
    case "shell.search.set":
      if (identity.kind === "page" && !identity.capture) setTopBarQuery(identity.reference, params.query, "page");
      return null;
    // Résumé de la barre du haut (`useTopBarSummary`) : retiré de Socle (D-253). Le message d’une page plus ancienne
    // reste accepté et ignoré.
    case "shell.summary.set":
      return null;
    // Actions de la barre du haut (`useTopBarActions`) : leur description seule ; une page, jamais un panneau.
    case "shell.actions.set":
      if (identity.kind === "page" && !identity.capture) setTopBarActions(identity.reference, params.actions);
      return null;
    case "shell.search.remove":
      if (identity.kind === "page" && !identity.capture) removeTopBarSearch(identity.reference);
      return null;
    case "badge.update":
      return invoke("frame.badges.update", {
        subject,
        page: badgeTarget(identity, params.page),
        op: params.op === "increment" ? "increment" : "set",
        value: badgeValue(params.value),
      });
    // Zone du menu de la page (`menu.*`) : Rust vérifie chaque entrée et la garde pour l’espace.
    case "menu.update":
      return invoke("frame.menuZones.update", {
        ...pick(params, ["op", "title", "order", "visible", "entries", "id", "patch"]),
        subject,
        // Les entrées d’une section créée par le module (`{ section }`) sont la zone de cette section.
        page:
          params.section !== undefined && params.section !== null
            ? sectionZone(identity.module, String(params.section))
            : badgeTarget(identity, params.page, MENU_TARGET),
      });
    // Sections créées par le module (`menu.addSection`…) : Rust les écrit dans l’espace, sans commit.
    case "menu.sections": {
      if (identity.capture) return params.op === "list" ? [] : null;
      const page =
        params.page !== undefined && params.page !== null
          ? String(params.page)
          : params.op === "add" && identity.kind !== "function"
            ? ownPageId(identity)
            : undefined;
      return invoke("frame.menuSections.update", {
        ...pick(params, ["op", "id", "title"]),
        ...(page ? { page } : {}),
        subject,
      });
    }
    // Onglets ouverts sur un élément (`views.*`, D-021) : une page ou son panneau, jamais une fonction.
    case "views.open": {
      if (identity.kind === "function" || identity.capture)
        throw new AlfredError({ message: "Seule une page affichée ouvre un onglet." });
      const page = viewTarget(identity, params.page);
      let view: OpenedView;
      try {
        view = cleanView(params, page);
      } catch (error) {
        throw new AlfredError({ message: errorMessage(error) });
      }
      openView(viewSection(identity), view);
      return null;
    }
    case "views.close": {
      if (identity.kind === "function" || identity.capture) return false;
      const section = viewSection(identity);
      if (params.id === undefined || params.id === null) {
        // Sans identifiant : l’onglet que montre le cadre.
        if (!identity.view) return false;
        return closeView(section, viewKey(identity.view), lastFixedTab(section));
      }
      const id = String(params.id);
      const page = params.page === undefined || params.page === null ? null : viewTarget(identity, params.page);
      // L’onglet de cet élément ouvert par une page du module, dans cette section.
      const match = (useOpenViews.getState().views[section] ?? []).find(
        (view) => view.id === id && (page ? view.page === page : view.page.startsWith(`${identity.module}/`)),
      );
      return match ? closeView(section, viewKey(match), lastFixedTab(section)) : false;
    }
    case "menu.takeActions":
      if (identity.kind !== "page" || identity.capture) return [];
      return takePendingEntryActions(identity.reference);
    case "shell.navigate":
      useShell.getState().openPage(String(params.reference ?? ""));
      return null;
    case "shell.openWindow": {
      // Sans référence, la page s’ouvre elle-même dans sa fenêtre ; une page inconnue est refusée par Rust.
      // Une page inconnue est refusée par Rust ; « journal » désigne une page du module du cadre.
      const named = params.reference ? String(params.reference) : "";
      const reference = named
        ? named.includes("/")
          ? named
          : `${identity.module}/${named}`
        : (identity.host ?? identity.reference);
      await openPageWindow(reference, windowOptions(params));
      return null;
    }
    case "shell.setPanelVisible":
      useShell.getState().setPanelVisible(identity.host ?? identity.reference, Boolean(params.visible));
      return null;
    case "conversation.send": {
      // Une vue de conversation seulement, et sur un geste de l’utilisateur : le message part en son nom, marqué.
      if (!identity.conversation || identity.kind !== "panel")
        throw new AlfredError({ message: "conversation.send est réservé à une vue de conversation." });
      const text = String(params.text ?? "").trim();
      if (!text) throw new AlfredError({ message: "conversation.send attend un texte." });
      if (text.length > 20_000) throw new AlfredError({ message: "Message trop long : 20 000 caractères au plus." });
      if (!frameServices.sendFromView) throw new AlfredError({ message: "La conversation n’est pas prête." });
      await frameServices.sendFromView(identity, text);
      return null;
    }
    case "shell.publish": {
      const page = identity.host ?? identity.reference;
      selections.set(page, params.selection ?? null);
      for (const listener of selectionListeners) listener(page);
      return null;
    }
    case "shell.openExternal": {
      // Une sortie vers le réseau : l’utilisateur accorde chaque hôte à la page, une fois (Rust pose la question).
      const { url } = await invoke<{ url: string }>("frame.shell.openExternal", {
        subject,
        url: String(params.url ?? ""),
      });
      await openExternal(url);
      return null;
    }
    case "shell.send": {
      // De la page vers son panneau, ou du panneau vers sa page : jamais vers un cadre du même rôle.
      for (const frame of peers.get(identity.host ?? identity.reference) ?? [])
        if (frame.kind !== identity.kind) frame.deliver(params.message ?? null);
      return null;
    }
    case "functions.call": {
      if (!frameServices.callFunction) throw new AlfredError({ message: "L’exécution des fonctions n’est pas prête." });
      const name = String(params.function ?? "");
      const reference = name.includes("/") ? name : `${identity.module}/${name}`;
      // Une fonction d’un autre module demande l’accord de l’utilisateur, mémorisé ensuite.
      await invoke("frame.functions.authorize", { subject, function: reference });
      return frameServices.callFunction(identity, reference, params.input ?? {});
    }
    // État partagé (`useAlfredState`) : la page reçoit la valeur courante tout de suite, puis chaque changement.
    case "states.watch": {
      if (!frameServices.watchState || !push)
        throw new AlfredError({ message: "Les états partagés ne sont pas prêts." });
      const watch = String(params.watch ?? "");
      const name = String(params.name ?? "");
      if (!watch || !name) throw new AlfredError({ message: "Abonnement sans identifiant ou sans nom d’état." });
      const held = watches.get(identity) ?? new Map<string, StateWatch>();
      if (!held.has(watch) && held.size >= MAX_WATCHES)
        throw new AlfredError({ message: `Une page suit au plus ${MAX_WATCHES} états à la fois.` });
      held.get(watch)?.unsubscribe();
      watches.set(identity, held);
      const text = (value: unknown) =>
        typeof value === "string" || typeof value === "number" ? String(value) : undefined;
      held.set(
        watch,
        frameServices.watchState(
          identity,
          { name, key: text(params.key), instance: text(params.instance), ...objectParams(params.params) },
          (state) => push("state", { watch, state }),
        ),
      );
      return null;
    }
    case "states.refresh": {
      const held = watches.get(identity)?.get(String(params.watch ?? ""));
      if (!held) return null;
      await held.refresh();
      return null;
    }
    case "states.unwatch": {
      const held = watches.get(identity);
      const watch = String(params.watch ?? "");
      held?.get(watch)?.unsubscribe();
      held?.delete(watch);
      return null;
    }
    // Le cœur vérifie que l’état est celui du module ou d’une dépendance, et le compte du demandeur.
    case "states.get":
      return invoke("frame.states.get", { ...pick(params, ["name", "key", "params", "instance"]), subject });
    case "states.publish":
      return invoke("frame.states.publish", {
        ...pick(params, ["name", "key", "params", "instance", "value"]),
        subject,
      });
    // Abonnement au cœur : le fournisseur tient l’état à jour tant qu’il a un abonné (une page : renouvelé par la
    // coquille ; une fonction : pour `seconds` secondes).
    case "states.subscribe":
      return invoke("frame.states.subscribe", {
        ...pick(params, ["name", "key", "params", "instance", "seconds"]),
        subject,
      });
    case "states.unsubscribe":
      return invoke("frame.states.unsubscribe", { ...pick(params, ["id"]) });
    // « Actualiser » : le fournisseur relit l’état maintenant.
    case "states.reload":
      return invoke("frame.states.refresh", { ...pick(params, ["name", "key", "params", "instance"]), subject });
    case "ai.oneShot":
      if (!frameServices.oneShot) throw new AlfredError({ message: "L’IA n’est pas prête." });
      return frameServices.oneShot(identity, params);
    case "agents.create":
      if (!frameServices.createAgentConversation) throw new AlfredError({ message: "Les agents ne sont pas prêts." });
      return frameServices.createAgentConversation(identity, params);
    case "agents.list":
      if (!frameServices.listAgentConversations) throw new AlfredError({ message: "Les agents ne sont pas prêts." });
      return frameServices.listAgentConversations(identity, params);
    case "agents.open":
      if (!frameServices.openAgentConversation) throw new AlfredError({ message: "Les agents ne sont pas prêts." });
      return frameServices.openAgentConversation(identity, params);
    case "ai.startAgent":
      if (!frameServices.startAgent) throw new AlfredError({ message: "Les agents ne sont pas prêts." });
      return frameServices.startAgent(identity, params);
    case "ai.sendToAgent":
      if (!frameServices.sendToAgent) throw new AlfredError({ message: "Les agents ne sont pas prêts." });
      return frameServices.sendToAgent(identity, params);
    case "ai.watch":
      return invoke("frame.agents.watch", {
        ...pick(params, ["conversationId", "event", "match", "timeoutMinutes", "label"]),
        subject,
      });
    case "ai.cancelWatch":
      return invoke("frame.agents.cancelWatch", { ...pick(params, ["id"]), subject });
    case "voice.speak":
      return invoke("frame.voice.speak", { text: String(params.text ?? ""), subject });
    case "voice.stopSpeaking":
      return invoke("frame.voice.speak.stop", { subject });
    case "voice.startListening":
      return invoke("frame.voice.listen.start", { subject });
    case "voice.stopListening":
      return invoke("frame.voice.listen.stop", { subject });
    case "voice.cancelListening":
      return invoke("frame.voice.listen.cancel", { subject });
    case "voice.transcribe":
      return invoke("frame.voice.transcribe", { ...pick(params, ["id"]), holder: holderOf(identity), subject });
    case "voice.cancelTranscription":
      return invoke("frame.voice.transcribe.cancel", { ...pick(params, ["id"]), holder: holderOf(identity), subject });
    // Les arguments sont recopiés un par un : un champ du message (`subject` en particulier) ne doit jamais
    // pouvoir remplacer ce que la coquille a fixé.
    case "db.query":
    case "db.execute":
      return invoke(`frame.${method}`, { ...pick(params, ["sql", "params"]), subject });
    case "clients.request":
      return invoke("frame.clients.request", {
        ...pick(params, [...CLIENT_CALL, "responseType", "cache", "sealed"]),
        subject,
      });
    case "clients.download":
      return invoke("frame.clients.download", {
        ...pick(params, [...CLIENT_CALL, "name", "temporary", "maxSize"]),
        subject,
      });
    case "clients.stream":
      return invoke("frame.clients.stream", { ...pick(params, [...CLIENT_CALL, "format"]), subject });
    case "clients.socket":
      return invoke("frame.clients.socket", {
        ...pick(params, ["client", "instance", "path", "query", "headers"]),
        subject,
      });
    // Canaux ouverts par une fonction du connecteur : la page du même module les lit et les écrit.
    // `holder` : le cadre lui-même (copie de page comprise), pour fermer ses canaux quand il disparaît.
    case "channels.read":
      return invoke("frame.channels.read", {
        ...pick(params, ["channel", "after", "wait"]),
        holder: holderOf(identity),
        subject,
      });
    case "channels.release":
      return invoke("frame.channels.release", { holder: holderOf(identity), subject });
    case "channels.write":
      return invoke("frame.channels.write", { ...pick(params, ["channel", "text", "data"]), subject });
    case "channels.close":
      return invoke("frame.channels.close", { ...pick(params, ["channel"]), subject });
    // Outils en ligne de commande du module : sans shell, seulement ceux qu’il déclare (`module_cli`).
    case "cli.run":
      return invoke("frame.cli.run", {
        ...pick(params, ["name", "args", "stdin", "json", "timeout", "stopAfter", "account", "skipEnv", "cwd"]),
        subject,
      });
    // Noyau Python du module : objets créés et appelés par la page, libérés quand son cadre se ferme (`holder`).
    case "python.create":
      return invoke("frame.python.create", {
        ...pick(params, ["class", "args", "timeout"]),
        holder: holderOf(identity),
        subject,
      });
    case "python.call":
      return invoke("frame.python.call", {
        ...pick(params, ["handle", "method", "args", "timeout", "channel"]),
        subject,
      });
    case "python.run":
      return invoke("frame.python.run", { ...pick(params, ["function", "args", "timeout", "channel"]), subject });
    case "python.dispose":
      return invoke("frame.python.dispose", { ...pick(params, ["handle"]), subject });
    case "python.channel":
      return invoke("frame.python.channel", { subject });
    case "python.status":
      return invoke("frame.python.status", { subject });
    case "python.release":
      return invoke("frame.python.release", { holder: holderOf(identity), subject });
    case "files.save":
      return invoke("frame.files.save", { ...pick(params, ["name", "data", "text", "mime"]), subject });
    case "files.list":
      return invoke("frame.files.list", { ...pick(params, ["prefix", "limit"]), subject });
    case "files.get":
    case "files.read":
    case "files.readText":
    case "files.remove":
    case "files.open":
    case "files.dataUrl":
      return invoke(`frame.${method}`, { ...pick(params, ["id"]), subject });
    case "history.list":
      return invoke("frame.history.list", { ...pick(params, ["table", "key", "limit"]), subject });
    case "history.revert":
      return invoke("frame.history.revert", { ...pick(params, ["id"]), subject });
    case "events.publish":
      return invoke("frame.events.publish", { ...pick(params, ["event", "payload", "occurrence"]), subject });
    case "memory.note":
      return invoke("frame.memory.note", {
        ...pick(params, ["title", "text", "kind", "people", "project", "raw"]),
        subject,
      });
    case "memory.addFile":
      return invoke("frame.memory.addFile", {
        ...pick(params, ["name", "text", "file", "title", "people", "project"]),
        subject,
      });
    case "commands.run":
      return invoke("frame.commands.run", { ...pick(params, ["program", "args", "input", "timeout", "cwd"]), subject });
    case "semantic.search":
      return invoke("frame.semantic.search", { ...pick(params, ["index", "text", "limit"]), subject });
    case "semantic.status":
      return invoke("frame.semantic.status", { ...pick(params, ["index"]), subject });
    case "vision.describe":
      return invoke("frame.vision.describe", { ...pick(params, ["id"]), subject });
    case "vision.ask":
      return invoke("frame.vision.ask", { ...pick(params, ["id", "question"]), subject });
    case "vision.status":
      return invoke("frame.vision.status", { subject });
    case "ai.decide":
      return invoke("frame.ai.decide", {
        ...pick(params, ["text", "question", "type", "choices", "questions", "preset", "decision"]),
        subject,
      });
    case "ai.learnedDecisions":
      return invoke("frame.ai.learnedDecisions", { subject });
    case "search.query":
      return invoke("frame.search.query", {
        ...pick(params, ["index", "text", "limit", "offset", "raw", "prefix"]),
        subject,
      });
    case "jobs.start":
      return invoke("frame.jobs.start", { ...pick(params, ["function", "input", "title"]), subject });
    case "jobs.list":
      return invoke("frame.jobs.list", { ...pick(params, ["status", "limit"]), subject });
    case "jobs.get":
    case "jobs.cancel":
    case "jobs.resume":
      return invoke(`frame.${method}`, { ...pick(params, ["id"]), subject });
    case "automations.trigger":
      return invoke("frame.automations.trigger", { ...pick(params, ["id", "event"]), subject });
    case "meetings.list":
    case "meetings.recording":
    case "meetings.stop":
    case "meetings.voices":
    case "meetings.models":
    case "meetings.downloadDiarization":
      return invoke(`frame.${method}`, { subject });
    case "meetings.get":
    case "meetings.remove":
    case "meetings.diarize":
      return invoke(`frame.${method}`, { ...pick(params, ["id"]), subject });
    case "meetings.search":
      return invoke("frame.meetings.search", { ...pick(params, ["text", "limit"]), subject });
    case "meetings.start":
      return invoke("frame.meetings.start", { ...pick(params, ["title", "participants", "people"]), subject });
    case "meetings.setParticipants":
      return invoke("frame.meetings.setParticipants", { ...pick(params, ["id", "count"]), subject });
    case "meetings.setPeople":
      return invoke("frame.meetings.setPeople", { ...pick(params, ["id", "people"]), subject });
    case "meetings.pick": {
      // Le sélecteur est montré par la coquille : un enregistrement peut dépasser la taille d’un fichier du module.
      if (identity.kind === "function")
        throw new AlfredError({ message: "Une fonction ne peut pas ouvrir de fenêtre : faites-le depuis une page." });
      const paths = await pickFiles(messages().shell.page.importRecording, {
        multiple: true,
        extensions: MEETING_AUDIO,
      });
      if (paths.length === 0) return [];
      return invoke("frame.meetings.importPaths", { paths, subject });
    }
    case "meetings.import":
      return invoke("frame.meetings.import", { ...pick(params, ["file", "title"]), subject });
    case "meetings.rename":
      return invoke("frame.meetings.rename", { ...pick(params, ["id", "title"]), subject });
    case "meetings.nameSpeaker":
      return invoke("frame.meetings.nameSpeaker", { ...pick(params, ["id", "speaker", "name", "remember"]), subject });
    case "meetings.audio":
      return invoke("frame.meetings.audio", { ...pick(params, ["id", "startMs", "endMs"]), subject });
    case "meetings.voiceSample":
      return invoke("frame.meetings.voiceSample", { ...pick(params, ["id", "speaker"]), subject });
    case "meetings.forgetVoice":
      return invoke("frame.meetings.forgetVoice", { ...pick(params, ["voice"]), subject });
    case "meetings.knownVoiceSample":
      return invoke("frame.meetings.knownVoiceSample", { ...pick(params, ["voice"]), subject });
    case "meetings.renameVoice":
      return invoke("frame.meetings.renameVoice", { ...pick(params, ["voice", "name"]), subject });
    case "meetings.followup":
      return invoke("frame.meetings.followup", { ...pick(params, ["id"]), subject });
    case "meetings.setSummary":
      return invoke("frame.meetings.setSummary", { ...pick(params, ["id", "summary"]), subject });
    case "meetings.export":
      return invoke("frame.meetings.export", { ...pick(params, ["id", "format"]), subject });
    case "meetings.saveSettings":
      return invoke("frame.meetings.saveSettings", { ...pick(params, ["settings"]), subject });
    case "meetings.downloadModel":
      return invoke("frame.meetings.downloadModel", { ...pick(params, ["level"]), subject });
    case "meetings.watch":
      return invoke("frame.meetings.watch", { ...pick(params, ["after", "wait"]), subject });
    case "documents.pdf":
      return invoke("frame.documents.pdf", { ...pick(params, ["name", "title", "blocks"]), subject });
    case "documents.csv":
      return invoke("frame.documents.csv", { ...pick(params, ["name", "columns", "rows", "separator"]), subject });
    case "documents.xlsx":
      return invoke("frame.documents.xlsx", { ...pick(params, ["name", "sheets"]), subject });
    case "documents.docx":
      return invoke("frame.documents.docx", { ...pick(params, ["name", "title", "blocks"]), subject });
    case "documents.pptx":
      return invoke("frame.documents.pptx", { ...pick(params, ["name", "title", "slides"]), subject });
    case "documents.extractText":
      return invoke("frame.documents.extractText", { ...pick(params, ["id"]), subject });
    case "documents.ocr":
      return invoke("frame.documents.ocr", { ...pick(params, ["id"]), subject });
    // Fichiers déposés depuis le système sur la page (`useFileDrop`) : la page dit les types qu’elle accepte ; la
    // coquille lui signale le survol, copie les fichiers déposés dans ceux du module et les lui remet (`fileDrop.ts`).
    // Les chemins viennent du geste de l’utilisateur, jamais du cadre.
    case "files.acceptDrops":
      if (identity.kind === "function")
        throw new AlfredError({
          message: "Une fonction ne reçoit pas de fichiers déposés : sa page appelle useFileDrop.",
        });
      if (identity.capture || !push) return null;
      acceptFileDrops(identity, {
        accept: dropExtensions(params.accept),
        push,
        subject,
        source: identity.reference,
      });
      return null;
    case "files.refuseDrops":
      refuseFileDrops(identity);
      return null;
    case "files.pick": {
      // Le sélecteur est montré par la coquille : la page ne nomme jamais un chemin du disque.
      if (identity.kind === "function")
        throw new AlfredError({ message: "Une fonction ne peut pas ouvrir de fenêtre : faites-le depuis une page." });
      const extensions = Array.isArray(params.accept)
        ? params.accept.map((item) => String(item).replace(/^\./, "")).filter(Boolean)
        : undefined;
      const paths = await pickFiles(messages().shell.page.chooseFile, {
        multiple: Boolean(params.multiple),
        extensions,
      });
      if (paths.length === 0) return [];
      return invoke("frame.files.importPaths", { paths, subject });
    }
    case "files.export": {
      if (identity.kind === "function")
        throw new AlfredError({ message: "Une fonction ne peut pas ouvrir de fenêtre : faites-le depuis une page." });
      const info = await invoke<{ name: string }>("frame.files.get", { ...pick(params, ["id"]), subject });
      const path = await pickSaveFile(messages().shell.page.saveFile, info.name);
      if (!path) return false;
      await invoke("frame.files.exportTo", { ...pick(params, ["id"]), path, subject });
      return true;
    }
    case "clients.clearCache":
      return invoke("frame.clients.clearCache", { ...pick(params, ["client"]), subject });
    case "folders.pick": {
      // Le sélecteur est montré par la coquille : choisir le dossier, c’est l’accorder au module.
      if (identity.kind === "function")
        throw new AlfredError({ message: "Une fonction ne peut pas ouvrir de fenêtre : faites-le depuis une page." });
      const path = await pickFolder(
        typeof params.title === "string" ? params.title : messages().shell.page.chooseFolder,
      );
      if (!path) return null;
      return invoke("frame.folders.grantPicked", { path, ...pick(params, ["label"]), subject });
    }
    case "folders.list":
      return invoke("frame.folders.list", { subject });
    case "folders.get":
    case "folders.forget":
    case "folders.watch":
      return invoke(`frame.${method}`, { ...pick(params, ["folder"]), subject });
    case "folders.entries":
      return invoke("frame.folders.entries", { ...pick(params, ["folder", "path", "recursive", "glob"]), subject });
    case "folders.stat":
    case "folders.readText":
    case "folders.readFile":
    case "folders.mkdir":
    case "folders.remove":
      return invoke(`frame.${method}`, { ...pick(params, ["folder", "path"]), subject });
    case "folders.writeText":
      return invoke("frame.folders.writeText", { ...pick(params, ["folder", "path", "text"]), subject });
    case "folders.writeFile":
      return invoke("frame.folders.writeFile", { ...pick(params, ["folder", "path", "data"]), subject });
    case "folders.rename":
      return invoke("frame.folders.rename", { ...pick(params, ["folder", "path", "to"]), subject });
    case "folders.open":
      return invoke("frame.folders.open", { ...pick(params, ["folder", "path", "app"]), subject });
    case "git.repositories":
    case "git.status":
    case "git.branches":
    case "git.tags":
    case "git.log":
    case "git.compare":
    case "git.diff":
    case "git.show":
    case "git.fetch":
    case "git.pull":
    case "git.push":
    case "git.commit":
    case "git.switch":
    case "git.createTag":
    case "git.clone":
      return invoke(`frame.${method}`, {
        ...pick(params, [
          "folder",
          "repo",
          "ref",
          "file",
          "since",
          "limit",
          "base",
          "head",
          "from",
          "to",
          "staged",
          "remote",
          "rebase",
          "branch",
          "tag",
          "message",
          "paths",
          "create",
          "start",
          "name",
          "url",
          "path",
        ]),
        subject,
      });
    case "clients.instances":
      return invoke("frame.clients.instances", { ...pick(params, ["client"]), subject });
    case "clients.params":
      return invoke("frame.clients.params", { ...pick(params, ["client", "instance"]), subject });
    // Valeurs scellées : la page ne reçoit jamais la valeur. La coquille l’affiche dans sa propre boîte, ou fait
    // choisir où écrire le `.env` ; une fonction n’a ni l’une ni l’autre.
    case "secrets.reveal": {
      if (identity.kind === "function")
        throw new AlfredError({ message: "Une fonction n’affiche pas de secret : sa page appelle secrets.reveal." });
      const shown = await slots.reveal({
        subject,
        ref: String(params.ref ?? ""),
        label: typeof params.label === "string" ? params.label : undefined,
        from: pageTitle(identity),
      });
      return { shown };
    }
    case "secrets.writeEnvFile": {
      if (identity.kind === "function")
        throw new AlfredError({ message: "Une fonction n’écrit pas de .env : sa page appelle secrets.writeEnvFile." });
      const name = typeof params.name === "string" && params.name ? params.name : ".env";
      const path = await pickSaveFile(messages().shell.page.saveEnvFile, name);
      if (!path) return { saved: false };
      const result = await invoke<{ written: number }>("secrets.writeEnvFile", {
        subject,
        path,
        entries: params.entries,
      });
      return { saved: true, written: result.written };
    }
    default:
      throw new AlfredError({ message: `Appel inconnu : ${method}` });
  }
}
