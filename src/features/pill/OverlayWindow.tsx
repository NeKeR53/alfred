/**
 * Calque des contenus (AP-4, AP-90, AP-124) : plein écran, le système floute ce qui est derrière (effet natif de la
 * fenêtre). Rien à presser : le contenu se lit, l’utilisateur dit ou écrit la suite ; la vraie pastille reste, nette,
 * par-dessus. Un contenu a sa feuille ; une réponse à juger garde le mail d’origine sur une ligne ; une suite de textes a
 * sa liste à gauche ; un fichier, une image ou une suite de tout type passe en présentation (`reading/arrange.ts`,
 * `reading/useFiles.tsx`). Alfred peut raconter ce qu’il montre : le cœur dit où il en est (`tale.rs`, AP-129).
 * La fenêtre s’ouvre sans fond et se ferme en fondu : la page dit quand elle a son contenu (`reading/veil.ts`), et garde
 * le dernier pendant la fermeture.
 * Seul ce qui est à l’écran se lit en entier ; une image (`image`, AP-57) se charge en arrière-plan.
 */
import { useEffect, useState } from "react";
import { PreviewOverlay, type PreviewSheet } from "socle-ui";
import { messages } from "../../i18n";
import { loadConversationImage } from "../agent/lib/chatImages";
import { useLoadedImages } from "../agent/transcript/LoadedImage";
import { useMeetingSheets } from "../meetings/bigMeeting";
import { CLOSED_VIEW, closePreview, type PillView, reduceMeeting, showInFront } from "./api";
import { arrangementOf, isFile } from "./reading/arrange";
import { askOf, contentsOf } from "./reading/ask";
import { useFiles } from "./reading/useFiles";
import { type Content, useSheets } from "./reading/useSheets";
import { giveUp, useVeil } from "./reading/veil";
import { usePill } from "./store";

/** Une image se cite par son chemin complet : aucun dossier de départ. */
const loadImage = (path: string) => loadConversationImage("", path);

/** Images lues : celles des 13 vignettes de la bande, autour de celle de devant ; les autres quand on s’en approche. */
const STRIP = 13;

/** La première vignette de la bande, comme socle-ui la place. */
const stripStart = (count: number, front: number) =>
  Math.max(0, Math.min(front - Math.floor(STRIP / 2), count - STRIP));

const refused = (error: unknown) => console.warn("Calque inchangé :", error);
const close = () => void closePreview().catch(refused);
const closeMeeting = () => void reduceMeeting().catch(refused);
const bringToFront = (item: string) => void showInFront(item).catch(refused);

/** La réunion en grand : la transcription en direct, avec le compte rendu à côté quand il existe. */
function BigMeeting({
  meeting,
  side,
  isLeaving,
}: {
  meeting: NonNullable<PillView["meeting"]>;
  side: "top" | "bottom";
  isLeaving: boolean;
}) {
  const sheets = useMeetingSheets(meeting.id, meeting.view);
  const [front] = sheets;
  if (!front) return null;
  return (
    <PreviewOverlay
      sheets={sheets}
      frontId={front.id}
      arrangement={sheets.length > 1 ? "row" : "stack"}
      clearEdge={side}
      onBrowse={() => undefined}
      onDismiss={closeMeeting}
      isLeaving={isLeaving}
    />
  );
}

export function OverlayWindow() {
  const now = usePill((state) => state.view);
  // À la fermeture, le contenu parti reste à l’écran, le temps du fondu : la fenêtre ne se vide pas avant de disparaître.
  const isShowing = Boolean(now.preview || now.meeting);
  const [last, setLast] = useState(now);
  if (isShowing && last !== now) setLast(now);
  const view = isShowing ? now : last;
  const place = usePill((state) => state.place);

  useEffect(() => usePill.getState().bind(), []);

  const { preview, question } = view;
  const contents = preview && question?.id === preview.question ? contentsOf(question, preview.item) : [];
  const frontIndex = Math.max(
    0,
    contents.findIndex(({ id }) => id === preview?.item),
  );
  const { source } = useLoadedImages(
    contents
      .slice(stripStart(contents.length, frontIndex), stripStart(contents.length, frontIndex) + STRIP)
      .flatMap(({ show }) => (show.image ? [show.image] : [])),
    loadImage,
  );
  useVeil(isShowing && (contents.length > 0 || Boolean(view.meeting)), preview?.question);
  // Le cœur demande un contenu sans le donner : la vue ne reste pas vide devant l’utilisateur.
  const isEmpty = isShowing && Boolean(preview) && contents.length === 0;
  useEffect(() => {
    if (isEmpty) giveUp("empty");
  }, [isEmpty]);
  const isUnread = usePill((state) => state.error !== null && state.view === CLOSED_VIEW);
  useEffect(() => {
    if (isUnread) giveUp("state");
  }, [isUnread]);
  const { arrangement, mainId } = arrangementOf(contents, question?.together === true);
  const read = useSheets(contents, (id) => arrangement === "row" || arrangement === "recall" || id === preview?.item);
  const withFile = useFiles(preview, contents);
  if (view.meeting && !preview)
    return <BigMeeting meeting={view.meeting} side={place?.side ?? "bottom"} isLeaving={!isShowing} />;
  if (!preview || contents.length === 0) return null;
  const sheets = read.map((given, index): PreviewSheet => {
    const { id, show } = contents[index] as Content;
    const sheet = isFile(show) ? withFile(id, show, given) : given;
    const { image: path, label } = show;
    if (!path) return sheet;
    // La feuille n’a pas de légende d’image : la raison d’un échec de lecture se lit dans la petite ligne.
    const { caption: failure, ...image } = source(path);
    const caption = [sheet.caption, failure].filter(Boolean).join(" · ");
    return { ...sheet, ...(caption ? { caption } : {}), image: { alt: label, ...image } };
  });
  const { tale } = preview;
  // Un récit dit avec une autre voix que la principale la nomme, sous le titre de ce qui est devant (AP-169).
  const { with: spokenWith, failed } = messages().voice.library;
  const told = tale?.voice ? (tale.voiceFailed ? failed : spokenWith)(tale.voice) : undefined;
  const named = told
    ? sheets.map((sheet) =>
        sheet.id === preview.item ? { ...sheet, caption: [sheet.caption, told].filter(Boolean).join(" · ") } : sheet,
      )
    : sheets;
  return (
    <PreviewOverlay
      sheets={named}
      frontId={preview.item}
      arrangement={arrangement}
      {...(tale
        ? {
            narration: {
              text: tale.text,
              said: tale.said,
              lasts: tale.lasts,
              state: tale.state,
              isMuted: tale.muted,
            },
          }
        : {})}
      {...(mainId ? { mainId } : {})}
      clearEdge={place?.side ?? "bottom"}
      ask={tale ? undefined : askOf(question)}
      onBrowse={bringToFront}
      onDismiss={close}
      isLeaving={!isShowing}
    />
  );
}
