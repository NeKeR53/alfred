/** Ouvrir la page Réunions, ou y lancer un enregistrement (palette de commandes). */
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { api } from "./api";
import { useMeetingsPage } from "./store";

export function openMeetings(id?: string) {
  if (id) useMeetingsPage.setState({ selected: id });
  useShell.getState().setView({ kind: "meetings" });
}

/** Ouvre la page tout de suite, puis lance l’enregistrement et choisit la nouvelle réunion. */
export async function recordMeeting() {
  openMeetings();
  try {
    const row = await api.start();
    useMeetingsPage.setState({ selected: row.id });
  } catch (error) {
    notify({
      title: "Enregistrement impossible",
      description: error instanceof Error ? error.message : String(error),
      tone: "error",
    });
  }
}
