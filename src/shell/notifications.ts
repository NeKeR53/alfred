import type { NotificationTone as SocleTone } from "socle-ui";
import { create } from "zustand";
import { notifications } from "./socle";

/**
 * Notifications d’Alfred : la file de socle-ui (toasts et centre de notifications de la barre du haut) les affiche.
 * Elle décide seule des durées et du temps visible (D-820), des répétitions (D-821) et des actions gardées (D-822).
 * Alfred garde ici l’API de ses modules (`notify`, ton `error`, `persistent`) et une copie de l’historique.
 */
export type NotificationTone = "info" | "success" | "warning" | "error";

interface AppNotification {
  id: number;
  /** Sa ligne dans la file de socle-ui. */
  socleId: string;
  title: string;
  description?: string;
  tone: NotificationTone;
  at: number;
  read: boolean;
  /** Origine affichée : page, fonction, webhook ou agent. */
  source?: string;
  /** Action proposée dans la surimpression, par exemple « Annuler » après un archivage. */
  action?: NotificationAction;
  /** Actions supplémentaires (deux au plus en tout), aussi dans la cloche : « Journal », « Ouvrir ». */
  actions?: NotificationAction[];
  /** Reste dans la surimpression jusqu’à ce qu’on la ferme ou qu’on choisisse une action. */
  persistent?: boolean;
  dedupeKey?: string;
  /** Sa carte dans la pile de la pastille : un contenu, une nouvelle ou une question. Lue là-bas, elle est lue ici. */
  card?: string;
  /** La voir ici suffit : elle n’a rien à ouvrir. */
  isPlain?: boolean;
}

export interface NotificationAction {
  label: string;
  run: () => void;
}

export interface NotificationInput {
  title: string;
  description?: string;
  tone?: NotificationTone;
  source?: string;
  action?: NotificationAction;
  /** Actions proposées (deux au plus, avec `action`) : la surimpression montre la première, la cloche garde les deux. */
  actions?: NotificationAction[];
  /** Durée d’affichage en millisecondes ; `null` : jusqu’à ce qu’on la ferme. Par défaut selon le ton (D-820). */
  duration?: number | null;
  /** Reste affichée jusqu’à ce qu’on la ferme (un agent qui attend une réponse) ; équivaut à `duration: null`. */
  persistent?: boolean;
  /** Une notification identique (même clé, ton, titre et texte) remplace la précédente ; une alerte compte ses fois. */
  dedupeKey?: string;
  /** Une ligne dans la cloche, sans surimpression : la pastille, ou le système, l’a déjà dit. */
  quiet?: boolean;
  /** Sa carte dans la pile de la pastille (AP-130). */
  card?: string;
  isPlain?: boolean;
}

/** Surimpressions visibles en même temps (D-154 de socle-ui). */
const maximumVisibleNotifications = 3;

interface NotificationState {
  items: AppNotification[];
  /** Notifications encore affichées en surimpression, de la plus ancienne à la plus récente. */
  toasts: number[];
  notify: (notification: NotificationInput) => number;
  dismissToast: (id: number) => void;
  /** Ces cartes sont lues ou fermées dans la pastille : leurs lignes le sont aussi. */
  markCardsRead: (cards: readonly string[]) => void;
  /** Ces lignes quittent la cloche d’elles-mêmes : leur durée est passée (AP-176). */
  forget: (socleIds: readonly string[]) => void;
  markAllRead: () => void;
  clear: () => void;
}

let nextId = 1;
const socleTones: Readonly<Record<NotificationTone, SocleTone>> = {
  info: "info",
  success: "success",
  warning: "warning",
  error: "danger",
};
/** Le ton vient aussi d’une page ou d’un agent, sans contrôle de type : un ton inconnu viderait la fenêtre au rendu. */
const knownTone = (tone: unknown): NotificationTone =>
  tone === "danger" ? "error" : Object.hasOwn(socleTones, String(tone)) ? (tone as NotificationTone) : "info";

export const useNotifications = create<NotificationState>((set, get) => {
  const dismissToast = (id: number) => {
    set((state) => ({ toasts: state.toasts.filter((toast) => toast !== id) }));
    const item = get().items.find((known) => known.id === id);
    if (item) notifications.dismiss(item.socleId);
  };
  return {
    items: [],
    toasts: [],
    notify({
      title,
      description,
      tone: asked = "info",
      source,
      action: single,
      actions: more,
      duration,
      persistent,
      dedupeKey,
      quiet,
      card,
      isPlain,
    }) {
      const tone = knownTone(asked);
      const actions = [...(single ? [single] : []), ...(more ?? [])].slice(0, 2);
      const [action, second] = actions;
      const socleId = notifications.notify({
        title,
        description,
        tone: socleTones[tone],
        source,
        action: action && { label: action.label, onAction: action.run },
        secondaryAction: second && { label: second.label, onAction: second.run },
        duration: persistent ? null : duration,
        dedupeKey,
        ...(quiet ? { toast: false } : {}),
      });
      const { items, toasts } = get();
      // Socle rend le même identifiant pour une notification répétée : la ligne d’Alfred est la même aussi.
      const id = items.find((item) => item.socleId === socleId)?.id ?? nextId++;
      const item: AppNotification = {
        id,
        socleId,
        title,
        description,
        tone,
        source,
        action,
        ...(second ? { actions: [second] } : {}),
        ...(persistent ? { persistent: true } : {}),
        dedupeKey,
        ...(card ? { card } : {}),
        ...(isPlain ? { isPlain } : {}),
        at: Date.now(),
        read: false,
      };
      set({
        items: [item, ...items.filter((known) => known.id !== id)].slice(0, 200),
        toasts: quiet ? toasts : [...toasts.filter((toast) => toast !== id), id].slice(-maximumVisibleNotifications),
      });
      return id;
    },
    dismissToast,
    markCardsRead: (cards) => {
      const lines = get().items.filter((item) => !item.read && item.card && cards.includes(item.card));
      if (!lines.length) return;
      notifications.markRead(...lines.map((item) => item.socleId));
      set((state) => ({
        items: state.items.map((item) => (lines.includes(item) ? { ...item, read: true } : item)),
        toasts: state.toasts.filter((toast) => !lines.some((item) => item.id === toast)),
      }));
    },
    forget: (socleIds) => {
      for (const id of socleIds) notifications.remove(id);
      set((state) => ({ items: state.items.filter((item) => !socleIds.includes(item.socleId)) }));
    },
    markAllRead: () => {
      notifications.markAllRead();
      set((state) => ({ items: state.items.map((item) => ({ ...item, read: true })) }));
    },
    clear: () => {
      for (const id of get().toasts) dismissToast(id);
      notifications.clear();
      set({ items: [], toasts: [] });
    },
  };
});

export const notify = (notification: NotificationInput) => useNotifications.getState().notify(notification);
