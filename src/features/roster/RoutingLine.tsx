/**
 * Ce que Laya, l’aiguilleur, a fait d’une demande, sous elle, dans le fil d’Alfred (AP-91, AP-120) : une ligne, et le
 * détail au clic. Son début dit tout : « Aiguillé vers Mails », « Geste compris », ou « Laissé à Alfred » et pourquoi.
 * Elle ne porte aucune action : c’est Alfred qui corrige l’aiguilleur.
 */
import { Hand, Route, RouteOff, Undo2 } from "lucide-react";
import { Button, DescriptionList, Popover, Stack, Text } from "socle-ui";
import type { AlfredMessages } from "../../i18n";
import { useT } from "../../i18n";
import { formatList, formatNumber } from "../../i18n/format";
import { type Routing, routingStore } from "./routing";

type Texts = AlfredMessages["roster"]["routing"];
type Model = NonNullable<ReturnType<typeof routingStore.useStore.getState>["data"]>["model"];
type Told = {
  icon: typeof Route;
  byLaya?: boolean;
  text: string;
  title: string;
  rows: [string, string][];
  note: string;
};

/** Un exemple de correction pèse au moins trois fois plus. */
const TRIPLE = 3;
/** Demandes vérifiées à partir desquelles le taux est un pourcentage, sur les dernières. */
const ENOUGH = 50;

const names = (agents: Routing["chosen"]) => formatList(agents.map((agent) => agent.name));
const megabytes = (bytes: number) => formatNumber(bytes / 1_000_000, { maximumFractionDigits: 0 });

/** « 14 fois sur 17 », puis « 88 % (44 sur les 50 derniers) ». */
function rateOf({ rate }: Routing, t: Texts): string {
  return rate.of >= ENOUGH
    ? t.percent(formatNumber(rate.same / rate.of, { style: "percent", maximumFractionDigits: 0 }), rate.same, rate.of)
    : t.times(rate.same, rate.of);
}

/** Pourquoi la demande est restée à Alfred, en trois mots. `now` : l’état du modèle en ce moment. */
function whyLeft(entry: Routing, now: Model | undefined, t: Texts): string {
  switch (entry.status) {
    case "alfred":
      return entry.follows ? t.follows : entry.chosen.length ? "" : t.why.sure;
    case "training":
      return entry.examples !== null && entry.minExamples !== null
        ? t.why.trainingCount(entry.examples, entry.minExamples)
        : t.why.training;
    case "missing":
    case "downloading":
      return now?.status === "downloading"
        ? t.joined(t.why.downloading, now.total ? t.progress(megabytes(now.received ?? 0), megabytes(now.total)) : "")
        : t.why.missing;
    case "cold":
      return t.why.cold;
    case "slow":
      return t.why.slow;
    case "failed":
      return t.why.failed;
    default:
      return t.why.doubt;
  }
}

/** Pourquoi l’aiguilleur n’a pas confié la demande. */
function routerSaid(entry: Routing, t: Texts): string {
  const { status, proposed } = entry;
  if (status === "failed") return t.routerFailed(entry.error ?? "");
  if (status === "missing" || status === "downloading") return t.routerNoModel;
  if (status === "alfred") return entry.follows ? t.followedAlfred : t.routerLeft;
  if (status === "training") {
    const { examples, minExamples } = entry;
    return examples !== null && minExamples !== null ? t.examplesNeeded(examples, minExamples) : t.trainingTitle;
  }
  const why = status === "cold" ? t.routerCold : status === "slow" ? t.routerSlow : t.routerDoubt;
  return proposed ? t.leaning(why, proposed.name) : why;
}

function tell(entry: Routing, model: Model | undefined, t: Texts): Told {
  const { status, proposed, chosen, example, correction, rate, solo } = entry;
  const rateRow: [string, string][] = rate.of ? [[t.sameLabel, rateOf(entry, t)]] : [];
  const exampleRow: [string, string][] = example
    ? [[t.exampleLabel, (entry.weight ?? 0) >= TRIPLE ? t.triple(t.exampleState(example)) : t.exampleState(example)]]
    : [];
  const note = t.note;

  if (status === "gesture") {
    const what = t.gestures[entry.gesture?.id ?? ""] ?? entry.gesture?.id ?? "";
    const agent = entry.gesture?.agent?.name;
    return {
      icon: entry.refused ? Undo2 : Hand,
      byLaya: !entry.refused,
      text: t.joined(entry.refused ? t.gestureUndone(what) : t.gesture(what), agent ?? ""),
      title: t.gesture(what),
      rows: [
        [t.requestLabel, t.gestureDone],
        ...(agent ? ([[t.gestureFor, agent]] as [string, string][]) : []),
        ...(entry.refused ? ([[t.checkLabel, t.gestureRefused]] as [string, string][]) : []),
      ],
      note: t.gestureNote,
    };
  }
  if (correction && proposed)
    return {
      icon: Undo2,
      text: t.joined(
        t.corrected(names(chosen) || "Alfred", proposed.name),
        rate.of ? t.sameShort(rateOf(entry, t)) : "",
      ),
      title: t.correctedTitle,
      rows: [
        [t.routerLabel, t.hadSent(proposed.name)],
        ["Alfred", chosen.length ? t.tookTo(names(chosen)) : t.tookHimself],
        ...exampleRow,
        ...rateRow,
      ],
      note,
    };
  if (status === "solo" && proposed) {
    // Rendue et pas encore choisie par Alfred : c’est lui qui l’a.
    const back = entry.refused && !entry.same;
    const title = back ? t.returned(proposed.name) : t.sentTo(proposed.name);
    return {
      icon: back ? Undo2 : Route,
      byLaya: !back,
      text: t.joined(title, back ? "" : entry.follows ? t.follows : rate.of ? t.same(rateOf(entry, t)) : ""),
      title,
      rows: [
        [t.requestLabel, entry.follows ? t.followed(proposed.name) : t.sentAlone(proposed.name)],
        [t.checkLabel, entry.same ? t.confirmed : entry.refused ? t.returned(proposed.name) : t.neverCorrected],
        ...rateRow,
        [t.aloneLabel, t.alone(solo.count, solo.corrected)],
      ],
      note,
    };
  }
  // Un taux seulement si cette demande y est entrée.
  const compared = entry.same !== null && rate.of > 0;
  const absent = status === "missing" || status === "downloading";
  const lead = chosen.length ? t.chose(names(chosen)) : t.left;
  return {
    icon: RouteOff,
    text: t.joined(lead, whyLeft(entry, model, t)),
    title: lead,
    rows: [
      [t.routerLabel, routerSaid(entry, t)],
      ...(absent && example === "kept" ? ([[t.exampleLabel, t.keptUntilModel]] as [string, string][]) : exampleRow),
      ...(compared ? rateRow : []),
    ],
    note: absent ? t.noModelNote : note,
  };
}

export function RoutingLine({ entry }: { entry: Routing }) {
  const t = useT().roster.routing;
  // L’avancement du téléchargement ne redessine que les lignes qui le montrent.
  const waits = entry.example !== "learned" && (entry.status === "missing" || entry.status === "downloading");
  const model = routingStore.useStore((state) => (waits ? state.data?.model : undefined));
  const { icon: Icon, byLaya, text, title, rows, note } = tell(entry, model, t);
  return (
    <Stack direction="row" justify="end">
      <Popover
        title={title}
        width="md"
        placement="bottom end"
        trigger={
          // Ce que Laya a fait elle-même se voit sans lire : bouton plein. Le reste est discret.
          <Button variant={byLaya ? "secondary" : "subtle"} size="sm" icon={<Icon size={14} aria-hidden />}>
            {text}
          </Button>
        }
      >
        <Stack gap={12}>
          <DescriptionList items={rows.map(([label, value]) => ({ label, value }))} />
          <Text size="meta" tone="muted">
            {note}
          </Text>
        </Stack>
      </Popover>
    </Stack>
  );
}
