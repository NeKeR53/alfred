/**
 * Réglages › Mémoire, « Ce que je retiens de vous » : les faits durables qu’Alfred a retenus des conversations
 * (`src-tauri/src/memory/facts.rs`), du plus récent au plus ancien. Un fait contredit reste, marqué « Ancienne ».
 * « Supprimer » agit tout de suite ; « Annuler » remet la ligne à sa place.
 */
import { List, Trash2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { Alert, type SettingsSection } from "socle-ui";
import { messages, useT } from "../../i18n";
import { localDateTime } from "../../i18n/format";
import { errorMessage } from "../../lib/errors";
import { invoke, onNativeEvent } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";

export interface RememberedFact {
  id: string;
  text: string;
  /** Jours AAAA-MM-JJ ; absents d’une ligne écrite à la main dans `vous.md`. */
  since: string | null;
  until: string | null;
  /** Contredit depuis : gardé, mais Alfred ne s’en sert plus. */
  old: boolean;
}

/** La ligne retirée et sa place, pour « Annuler ». */
interface RemovedFact {
  line: string;
  index: number;
}

const FACTS_CHANGED = "memory:facts";
/** Les plus récents d’abord ; le reste à la demande. */
const FIRST = 8;

const short = localDateTime({ day: "numeric", month: "short" });
const long = localDateTime({ day: "numeric", month: "short", year: "numeric" });

/** « 22 déc. », avec l’année quand ce n’est pas celle en cours. Le jour est local : jamais décalé par le fuseau. */
function dayLabel(day: string): string {
  const [year = 0, month = 1, date = 1] = day.split("-").map(Number);
  return (year === new Date().getFullYear() ? short : long).format(new Date(year, month - 1, date));
}

async function undo(removed: RemovedFact) {
  try {
    await invoke("memory.facts.restore", { ...removed });
  } catch (failure) {
    notify({ title: messages().memory.facts.notRestored, description: errorMessage(failure), tone: "error" });
  }
}

/** La section, ou `null` s’il n’y a aucun souvenir. */
export function useRememberedFacts(): SettingsSection | null {
  const [facts, setFacts] = useLastKnown<RememberedFact[] | undefined>("memoire/souvenirs", undefined);
  const [error, setError] = useState<string>();
  const [isFull, setFull] = useState(false);
  const strings = useT();
  const t = strings.memory.facts;

  const load = useCallback(async () => {
    try {
      const answer = await invoke<{ facts: RememberedFact[] }>("memory.facts");
      setFacts(answer.facts);
      setError(undefined);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  }, [setFacts]);

  useEffect(() => {
    void load();
    const stops = [onNativeEvent(FACTS_CHANGED, () => void load()), onCoreCatchUp(load)];
    return () => {
      for (const stop of stops) stop?.();
    };
  }, [load]);

  const remove = async (fact: RememberedFact) => {
    // La ligne part tout de suite ; un refus du cœur la remet.
    setFacts((current) => current?.filter((known) => known.id !== fact.id));
    try {
      const { removed } = await invoke<{ removed: RemovedFact | null }>("memory.facts.forget", { id: fact.id });
      notify({
        title: t.removed,
        tone: "success",
        ...(removed ? { action: { label: strings.common.undo, run: () => void undo(removed) } } : {}),
      });
    } catch (failure) {
      notify({ title: t.notRemoved, description: errorMessage(failure), tone: "error" });
      await load();
    }
  };

  if (facts?.length === 0 && !error) return null;
  const all = facts ?? [];
  const shown = isFull ? all : all.slice(0, FIRST);
  return {
    id: "facts",
    title: t.title,
    hint: t.hint,
    isLoading: !facts && !error,
    content: error ? (
      <Alert announce tone="danger" title={t.readFailed}>
        {error}
      </Alert>
    ) : undefined,
    actions: [
      {
        id: "all",
        label: strings.common.seeAll(String(all.length)),
        icon: <List size={16} aria-hidden="true" />,
        primary: true,
        isHidden: shown.length === all.length,
        onPress: () => setFull(true),
      },
    ],
    settings: shown.map((fact) => ({
      id: `fact-${fact.id}`,
      type: "item",
      label: fact.text,
      ...(fact.old && fact.until ? { detail: t.until(dayLabel(fact.until)) } : {}),
      ...(fact.old ? { status: { text: t.old } } : fact.since ? { status: { text: dayLabel(fact.since) } } : {}),
      actions: [
        {
          id: "remove",
          label: t.remove,
          icon: <Trash2 size={16} aria-hidden="true" />,
          onPress: () => remove(fact),
        },
      ],
    })),
  };
}
