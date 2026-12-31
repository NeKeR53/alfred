/** Lecture d’une conversation enregistrée : ce qui est mal formé n’est pas ouvert. */

import { messages } from "../../i18n";
import {
  type Conversation,
  type ConversationHeader,
  type ConversationView,
  MAX_QUEUED_MESSAGES,
  type Turn,
} from "./model";

/* Validation de ce qui est relu sur le disque : une conversation mal formée n’est pas ouverte, comme dans OneApp. */

const PROVIDERS = new Set(["claude", "codex", "opencode"]);
const AUTONOMIES = new Set(["ask", "auto", "strict", "workspace"]);
const TURN_STATUSES = new Set(["running", "done", "error", "cancelled"]);
const ACTIVITY_STATUSES = new Set(["running", "completed", "failed", "cancelled", "stopped"]);

const isObject = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);
const isTime = (value: unknown) => typeof value === "number" && Number.isFinite(value);
const optional = (value: unknown, check: (value: unknown) => boolean) => value === undefined || check(value);
const isString = (value: unknown) => typeof value === "string";
const isText = (value: unknown) => typeof value === "string" && Boolean(value.trim());
const stringList = (value: unknown) => Array.isArray(value) && value.every(isString);

function validHeader(value: unknown): boolean {
  if (!isObject(value)) return false;
  return (
    isText(value.id) &&
    isText(value.title) &&
    PROVIDERS.has(String(value.provider)) &&
    isString(value.cwd) &&
    AUTONOMIES.has(String(value.autonomy)) &&
    isTime(value.createdAt) &&
    isTime(value.updatedAt) &&
    typeof value.archived === "boolean" &&
    typeof value.unread === "boolean" &&
    typeof value.started === "boolean" &&
    optional(value.autonomyOwn, (flag) => typeof flag === "boolean") &&
    optional(value.model, isString) &&
    optional(value.effort, isString) &&
    optional(value.card, isObject) &&
    optional(value.sessionId, isString) &&
    optional(
      value.launched,
      (launched) =>
        isObject(launched) &&
        PROVIDERS.has(String(launched.provider)) &&
        isText(launched.model) &&
        optional(launched.asked, isString),
    ) &&
    optional(value.preview, isString) &&
    optional(value.archivedAt, isTime) &&
    optional(value.autoTitle, (flag) => typeof flag === "boolean") &&
    optional(
      value.origin,
      (origin) =>
        isObject(origin) &&
        isString(origin.reference) &&
        isString(origin.title) &&
        optional(origin.agent, (flag) => typeof flag === "boolean") &&
        optional(origin.cwd, isString) &&
        optional(origin.suggestions, (list) => Array.isArray(list) && list.every(isString)) &&
        optional(origin.document, (document) => isObject(document) && isText(document.id) && isString(document.title)),
    ) &&
    optional(value.lastStatus, (status) => TURN_STATUSES.has(String(status))) &&
    optional(value.pendingQuestion, isString) &&
    optional(value.queued, validQueue) &&
    optional(value.forkedFrom, (source) => isObject(source) && isString(source.id) && isString(source.title)) &&
    optional(value.thread, (flag) => typeof flag === "boolean") &&
    optional(
      value.session,
      (session) =>
        isObject(session) &&
        isString(session.turn) &&
        isTime(session.startedAt) &&
        ["stale", "long", "fresh"].includes(String(session.reason)) &&
        optional(session.topic, isString),
    ) &&
    optional(value.archivedUntil, isTime) &&
    optional(
      value.archive,
      (archive) => isObject(archive) && isText(archive.of) && isText(archive.month) && isTime(archive.part),
    ) &&
    optional(value.freshStart, (fresh) => isObject(fresh) && isString(fresh.reason) && isTime(fresh.at))
  );
}

function validUserMessage(value: unknown): boolean {
  if (!isObject(value)) return false;
  return (
    isString(value.text) &&
    Array.isArray(value.attachments) &&
    value.attachments.every((file) => isObject(file) && isString(file.path) && isString(file.name)) &&
    Array.isArray(value.contexts) &&
    value.contexts.every((context) => isObject(context) && isString(context.title) && isString(context.text)) &&
    optional(value.references, Array.isArray) &&
    optional(value.spoken, (flag) => typeof flag === "boolean") &&
    optional(value.action, isString) &&
    optional(
      value.mission,
      (mission) =>
        isObject(mission) &&
        [mission.task, mission.coordinator, mission.from, mission.to].every((field) => isString(field)),
    )
  );
}

function validQueue(value: unknown): boolean {
  return (
    Array.isArray(value) &&
    value.length <= MAX_QUEUED_MESSAGES &&
    value.every((item) => isObject(item) && isText(item.id) && validUserMessage(item.message))
  );
}

function validItem(value: unknown): boolean {
  if (!isObject(value) || !isString(value.id) || !optional(value.occurredAt, isTime)) return false;
  if (value.kind === "message") return isString(value.content);
  return (
    value.kind === "activity" &&
    isString(value.activityKind) &&
    isString(value.title) &&
    ACTIVITY_STATUSES.has(String(value.status)) &&
    optional(value.detail, isString) &&
    optional(value.content, isString) &&
    optional(value.images, stringList) &&
    optional(value.files, stringList) &&
    optional(value.actions, Array.isArray)
  );
}

function validSnapshot(value: unknown): boolean {
  return isObject(value) && isString(value.before) && optional(value.after, isString);
}

function validTurn(value: unknown): boolean {
  if (!isObject(value)) return false;
  return (
    isText(value.id) &&
    validUserMessage(value.user) &&
    Array.isArray(value.items) &&
    value.items.every(validItem) &&
    TURN_STATUSES.has(String(value.status)) &&
    isTime(value.startedAt) &&
    optional(value.endedAt, isTime) &&
    optional(value.error, isString) &&
    optional(value.commit, isString) &&
    optional(value.snapshot, validSnapshot) &&
    optional(value.undoUnavailable, isString) &&
    optional(value.changedFiles, stringList) &&
    optional(value.changedLines, isObject) &&
    optional(value.retryOf, isString) &&
    optional(value.usage, (usage) => isObject(usage) && Number.isFinite(usage.input) && Number.isFinite(usage.output))
  );
}

/** Historique ou conversation enregistrée illisible : son message se montre tel quel. */
export class InvalidConversationError extends Error {}

/**
 * Conversation enregistrée avec une seule vue (`view`, avant les onglets) : elle devient le premier élément de `views`,
 * sous la clé de sa vue.
 */
function withViews<T extends ConversationHeader>(conversation: T): T {
  const old = (conversation as T & { view?: Omit<ConversationView, "key"> & { closed?: boolean } }).view;
  if (!old || !isObject(old)) return conversation;
  const { view: _view, ...rest } = conversation as T & { view?: unknown };
  if (rest.views || !isString(old.view)) return rest as T;
  const item: ConversationView = {
    key: old.view,
    view: old.view,
    title: isString(old.title) ? old.title : old.view,
    data: old.data ?? null,
    at: typeof old.at === "number" ? old.at : 0,
  };
  return { ...rest, views: [item], tab: item.key, ...(old.closed ? { viewsHidden: true } : {}) } as T;
}

/** Liste des en-têtes relue au chargement : une seule entrée invalide refuse tout, comme l’historique de OneApp. */
export function validateHeaders(value: unknown): ConversationHeader[] {
  if (!Array.isArray(value) || !value.every(validHeader))
    throw new InvalidConversationError(messages().agent.invalidHistory);
  const ids = new Set(value.map((header) => (header as ConversationHeader).id));
  if (ids.size !== value.length) throw new InvalidConversationError(messages().agent.invalidHistory);
  return (value as ConversationHeader[]).map(withViews);
}

const PLAN_STATUSES = new Set(["pending", "inProgress", "completed"]);

function validPlan(value: unknown): boolean {
  return (
    Array.isArray(value) &&
    value.every((step) => isObject(step) && isString(step.text) && PLAN_STATUSES.has(String(step.status)))
  );
}

/** Conversation complète relue sur le disque. Un plan illisible est oublié : il ne ferme pas la conversation. */
export function validateConversation(value: unknown): Conversation {
  if (!validHeader(value) || !Array.isArray((value as Record<string, unknown>).turns))
    throw new InvalidConversationError(messages().agent.invalidConversation);
  const turns = (value as { turns: unknown[] }).turns;
  if (!turns.every(validTurn) || new Set(turns.map((turn) => (turn as Turn).id)).size !== turns.length)
    throw new InvalidConversationError(messages().agent.invalidConversation);
  const conversation = withViews(value as Conversation);
  if (conversation.plan !== undefined && !validPlan(conversation.plan)) {
    const { plan: _plan, ...rest } = conversation;
    return rest;
  }
  return conversation;
}
