/**
 * Ce que l’aiguilleur a fait d’une demande, sous elle, dans le fil d’Alfred (AP-91, maquette
 * `docs/maquettes/aiguilleur-fil/`) : une ligne, et le détail au clic. Elle ne porte aucune action : c’est Alfred qui
 * corrige l’aiguilleur.
 */
import { Download, GraduationCap, Route, Undo2 } from "lucide-react";
import { Button, DescriptionList, Popover, Stack, Text } from "socle-ui";
import type { AlfredMessages } from "../../i18n";
import { useT } from "../../i18n";
import { formatList, formatNumber } from "../../i18n/format";
import { type Routing, routingStore } from "./routing";

type Texts = AlfredMessages["roster"]["routing"];
type Model = NonNullable<ReturnType<typeof routingStore.useStore.getState>["data"]>["model"];
type Told = { icon: typeof Route; text: string; title: string; rows: [string, string][]; note: string };

/** Un exemple de correction pèse au moins trois fois plus. */
const TRIPLE = 3;
/** Demandes vérifiées à partir desquelles le taux est un pourcentage, sur les dernières. */
const ENOUGH = 50;

const names = (agents: Routing["chosen"]) => formatList(agents.map((agent) => agent.name));
const megabytes = (bytes: number) => formatNumber(bytes / 1024 / 1024, { maximumFractionDigits: 0 });

/** « 14 fois sur 17 », puis « 88 % (44 sur les 50 derniers) ». */
function rateOf({ rate }: Routing, t: Texts): string {
  return rate.of >= ENOUGH
    ? t.percent(formatNumber(rate.same / rate.of, { style: "percent", maximumFractionDigits: 0 }), rate.same, rate.of)
    : t.times(rate.same, rate.of);
}

/** Pourquoi l’aiguilleur n’a pas confié la demande. */
function routerSaid(entry: Routing, t: Texts): string {
  const { status, proposed } = entry;
  if (status === "failed") return t.routerFailed(entry.error ?? "");
  if (status === "missing" || status === "downloading") return t.routerNoModel;
  if (status === "alfred") return t.routerLeft;
  const why = status === "cold" ? t.routerCold : status === "slow" ? t.routerSlow : t.routerDoubt;
  return proposed ? t.leaning(why, proposed.name) : why;
}

function tell(entry: Routing, model: Model | undefined, t: Texts): Told {
  const { status, proposed, chosen, example, correction, rate, solo } = entry;
  const exampleText = example === "learned" ? t.learned : t.kept;
  const rateRow: [string, string][] = rate.of ? [[t.sameLabel, rateOf(entry, t)]] : [];
  const exampleRow: [string, string][] = example
    ? [[t.exampleLabel, (entry.weight ?? 0) >= TRIPLE ? t.triple(t.exampleState(example)) : t.exampleState(example)]]
    : [];
  const note = t.note;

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
    const title = t.sentTo(proposed.name);
    return {
      icon: Route,
      text: t.joined(title, rate.of ? t.same(rateOf(entry, t)) : ""),
      title,
      rows: [
        [t.requestLabel, t.sentAlone(proposed.name)],
        [t.checkLabel, entry.same ? t.confirmed : entry.refused ? t.returned(proposed.name) : t.neverCorrected],
        ...rateRow,
        [t.aloneLabel, t.alone(solo.count, solo.corrected)],
      ],
      note,
    };
  }
  if (example === "kept" && (status === "missing" || status === "downloading")) {
    const now = model?.status ?? status;
    const title = now === "downloading" ? t.modelDownloading : now === "ready" ? t.modelReady : t.modelMissing;
    const progress =
      now === "downloading" && model?.total ? t.progress(megabytes(model.received ?? 0), megabytes(model.total)) : "";
    return {
      icon: Download,
      text: t.joined(t.exampleKept, [t.lower(title), progress].filter(Boolean).join(", ")),
      title,
      rows: [[t.exampleLabel, t.keptUntilModel]],
      note: t.noModelNote,
    };
  }
  const chose = chosen.length ? t.chose(names(chosen)) : t.himself;
  if (example && status === "training") {
    const { examples, minExamples } = entry;
    const counted = examples !== null && minExamples !== null;
    return {
      icon: GraduationCap,
      text: t.joined(
        example === "learned" ? t.exampleLearned : t.exampleKept,
        counted ? t.trainingCount(examples, minExamples) : t.training,
      ),
      title: t.trainingTitle,
      rows: [
        ["Alfred", chosen.length ? t.choseRow(names(chosen)) : t.himselfRow],
        ...(counted
          ? ([[t.examplesLabel, t.examplesNeeded(examples, minExamples)]] as [string, string][])
          : exampleRow),
        ...rateRow,
      ],
      note,
    };
  }
  // Un taux seulement si cette demande y est entrée.
  const compared = entry.same !== null && rate.of > 0;
  return {
    icon: GraduationCap,
    text: t.joined(
      example ? `${chose}, ${exampleText}` : chose,
      compared ? t.sameShort(rateOf(entry, t)) : status === "failed" ? t.broken : "",
    ),
    title: chose,
    rows: [[t.routerLabel, routerSaid(entry, t)], ...exampleRow, ...(compared ? rateRow : [])],
    note: status === "missing" || status === "downloading" ? t.noModelNote : note,
  };
}

export function RoutingLine({ entry }: { entry: Routing }) {
  const t = useT().roster.routing;
  // L’avancement du téléchargement ne redessine que les lignes qui le montrent.
  const waits = entry.example === "kept" && (entry.status === "missing" || entry.status === "downloading");
  const model = routingStore.useStore((state) => (waits ? state.data?.model : undefined));
  const { icon: Icon, text, title, rows, note } = tell(entry, model, t);
  return (
    <Stack direction="row" justify="end">
      <Popover
        title={title}
        width="md"
        placement="bottom end"
        trigger={
          <Button variant="subtle" size="sm" icon={<Icon size={14} aria-hidden />}>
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
