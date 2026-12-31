/**
 * La mémoire est activée d’office (AP-131) : l’utilisateur l’apprend une fois, par une notification qui reste jusqu’à ce
 * qu’il la ferme. Le cœur la demande (`memory:announce`) tant que `announced` n’est pas écrit ; l’accueil, qui montre
 * déjà ce réglage, l’écrit lui-même.
 */

import { messages } from "../../i18n";
import { notify } from "../../shell/notifications";
import { openSettings } from "../../shell/openSettings";
import { useWelcome } from "../../shell/welcomeStore";
import { coreEvents, markMemoryAnnounced } from "./core";

export function watchMemoryAnnounce() {
  let isShown = false;
  coreEvents.memoryAnnounce((payload) => {
    if (useWelcome.getState().active) return;
    // Pas encore noté comme dit (base occupée) : le cœur redemande, la notification ne se répète pas.
    if (!isShown) {
      isShown = true;
      const text = messages().memory.announce;
      notify({
        title: text.title,
        description: text.description((payload as { folder: string }).folder),
        tone: "info",
        persistent: true,
        dedupeKey: "memory:announce",
        action: { label: text.adjust, run: () => openSettings("memoire") },
      });
    }
    markMemoryAnnounced();
  });
}
