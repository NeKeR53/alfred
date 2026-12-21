/**
 * Calque « Montre-moi » (AP-4) : plein écran, le système floute ce qui est derrière (effet natif de la fenêtre) ; la
 * feuille montre le contenu préparé par l’agent, ses passages repris de la mémoire surlignés (`Mark`) et leurs
 * sources ; la pastille d’action en bas : l’action de l’élément (« Envoyer »), Modifier, Annuler. Échap revient à la
 * carte. Pendant une dictée, la pastille du calque écoute. Une maquette ou une capture (`image`, AP-57) se lit en
 * arrière-plan : la feuille et ses boutons s’affichent sans l’attendre.
 */
import { type ReactNode, useEffect } from "react";
import {
  FloatingPill,
  type FloatingPillState,
  formatShortcut,
  Mark,
  PreviewOverlay,
  Stack,
  Text,
  useSocle,
} from "socle-ui";
import { useT } from "../../i18n";
import { soclePlatform } from "../../shell/socle";
import { loadConversationImage } from "../agent/lib/chatImages";
import { useLoadedImages } from "../agent/transcript/LoadedImage";
import { type PillShow, previewAction, sendDictation } from "./api";
import { ALFRED_FACE, FormattedText } from "./MessageSurface";
import { usePill } from "./store";

/** « Envoyer » pendant la dictée mains libres (AP-34). */
const SEND = "send";

/** Une ligne du corps, découpée autour des passages surlignés qu’elle contient et qui n’ont pas encore servi. */
function markedLine(line: string, marks: NonNullable<PillShow["marks"]>, used: Set<string>, key: number): ReactNode[] {
  const found = marks
    .filter((mark) => !used.has(mark.text))
    .map((mark) => ({ ...mark, at: line.indexOf(mark.text) }))
    .filter((mark) => mark.at >= 0)
    .sort((a, b) => a.at - b.at);
  const parts: ReactNode[] = [];
  let cursor = 0;
  for (const mark of found) {
    if (mark.at < cursor) continue;
    used.add(mark.text);
    if (mark.at > cursor) parts.push(line.slice(cursor, mark.at));
    parts.push(
      <Mark key={`${key}-${mark.at}`} {...(mark.source ? { source: mark.source } : {})}>
        {mark.text}
      </Mark>,
    );
    cursor = mark.at + mark.text.length;
  }
  if (cursor < line.length) parts.push(line.slice(cursor));
  return parts;
}

/** Le corps, un paragraphe par ligne non vide, chaque passage repris d’une source surligné à sa première place. */
export function markedBody(show: PillShow): ReactNode[][] {
  const used = new Set<string>();
  return show.body
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line.length > 0)
    .map((line, index) => markedLine(line, show.marks ?? [], used, index));
}

/** Une image se cite par son chemin complet : aucun dossier de départ. */
const loadImage = (path: string) => loadConversationImage("", path);

export function OverlayWindow() {
  const p = useT().pill;
  const { messages: names } = useSocle();
  const view = usePill((state) => state.view);
  const levels = usePill((state) => state.levels);
  const transcript = usePill((state) => state.transcript);

  useEffect(() => usePill.getState().bind(), []);

  const preview = view.preview;
  const item =
    preview && view.question?.id === preview.question
      ? view.question.items.find((candidate) => candidate.id === preview.item)
      : undefined;
  const show = item?.show;
  const image = show?.image;
  const { source } = useLoadedImages(image ? [image] : [], loadImage);
  if (!show) return null;
  const action = show.action;
  const shortcut = view.shortcut ? formatShortcut(view.shortcut, soclePlatform() === "macos", names) : "";
  const state: FloatingPillState =
    view.phase.kind === "listening"
      ? {
          kind: "listening",
          levels,
          transcript,
          placeholder: p.listening,
          ...(shortcut ? { shortcut } : {}),
          ...(view.handsFree ? { actions: [{ id: SEND, label: p.send }] } : {}),
        }
      : view.phase.kind === "thinking"
        ? { kind: "thinking", label: p.thinking }
        : {
            kind: "ask",
            message: action ? p.preview.ask(action.label) : p.preview.noAction,
            actions: [
              ...(action ? [{ id: "approve", label: action.label, isPrimary: true }] : []),
              { id: "change", label: p.preview.change },
              { id: "decline", label: action ? p.preview.cancel : p.close },
            ],
            ...(action ? { hint: p.preview.hint(action.label) } : {}),
          };
  const onAction = (id: string) => {
    if (id === SEND) void sendDictation();
    else if (id === "decline" && !action) void previewAction("close");
    else void previewAction(id as "approve" | "change" | "decline");
  };
  return (
    <PreviewOverlay
      label={show.label}
      {...(show.fields?.length ? { fields: show.fields } : {})}
      {...(image ? { image: { alt: show.label, ...source(image) } } : {})}
      {...(show.sources?.length ? { sources: { label: p.preview.sources, items: show.sources } } : {})}
      pill={
        <FloatingPill
          name={p.name}
          state={{ ...ALFRED_FACE, ...state }}
          onAction={onAction}
          onDismiss={() => void previewAction("close")}
        />
      }
      onDismiss={() => void previewAction("close")}
    >
      {/* Passages surlignés : du texte simple (un mail). Sinon, mis en forme : un plan, un ticket (AP-56). */}
      {show.marks?.length ? (
        <Stack gap={8}>
          {markedBody(show).map((line, index) => (
            // Les lignes ne bougent pas pendant que le calque est ouvert : leur rang suffit.
            // biome-ignore lint/suspicious/noArrayIndexKey: contenu figé, sans réordonnancement.
            <Text key={index}>{line}</Text>
          ))}
        </Stack>
      ) : show.body ? (
        <FormattedText text={show.body.replace(/([^\n])\n(?=[^\n])/g, "$1  \n")} />
      ) : null}
    </PreviewOverlay>
  );
}
