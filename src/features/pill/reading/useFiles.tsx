/**
 * Un fichier montré tel quel dans la grande vue (AP-124) : son type choisit l’affichage de socle-ui ; un format inconnu,
 * absent, abîmé ou protégé a sa fiche. Chargement : le cadre, le nom et la bande tout de suite ; puis le fichier de
 * devant, que le cœur prépare (`pill.file`) ; son lecteur se charge à la demande. Un fichier qui ne répond pas garde son
 * cadre d’attente, sans retenir les autres.
 */
import {
  AppWindow,
  AudioLines,
  Copy,
  FileCode,
  FileImage,
  FileSpreadsheet,
  FileText,
  File as FileUnknown,
  FolderOpen,
  Globe,
  Presentation,
  Video,
} from "lucide-react";
import { type ReactNode, useEffect, useState } from "react";
import { Code, type PreviewSheet, type SheetFileView, type SheetGesture } from "socle-ui";
import { messages, useT } from "../../../i18n";
import { loadOffice, loadPdf } from "../../../lib/documentEngines";
import { errorMessage } from "../../../lib/errors";
import { formatSize } from "../../../lib/formatSize";
import { isLocalImageReference, loadConversationImage } from "../../agent/lib/chatImages";
import {
  type FileGesture,
  type MediaReport,
  onFile,
  type PillFile,
  type PillMedia,
  type PillShow,
  prepareFile,
  type ReadyFile,
  reportMedia,
  tellPages,
  turnTo,
} from "../api";
import { openLink } from "../openLink";
import type { Content } from "./useSheets";

/** Le fichier prêt, ou la raison de son échec. */
type Read = ReadyFile | { failure: string };

const refused = (error: unknown) => console.warn("Grande vue inchangée :", error);

const ICONS: Record<NonNullable<PillFile["kind"]>, ReactNode> = {
  image: <FileImage />,
  pdf: <FileText />,
  markdown: <FileText />,
  text: <FileText />,
  code: <FileCode />,
  table: <FileSpreadsheet />,
  html: <Globe />,
  word: <FileText />,
  sheet: <FileSpreadsheet />,
  deck: <Presentation />,
  audio: <AudioLines />,
  video: <Video />,
};

/** Le dossier et le nom d’un chemin de Mac ou de Windows. */
const folderOf = (path: string) => path.replace(/[\\/][^\\/]*$/, "");
const nameOf = (path: string) => path.split(/[\\/]/).at(-1) ?? path;

/** « Ouvrir avec l’application », « Montrer dans le dossier », « Copier ». Un refus du système se dit dans sa fiche. */
function gesturesFor(question: string, item: string, onRefused: (reason: string) => void): SheetGesture[] {
  const { openWith, reveal, copy } = messages().pill.preview.file;
  const gesture = (id: FileGesture, label: string, icon: ReactNode): SheetGesture => ({
    id,
    label,
    icon,
    onPress: () => void onFile(question, item, id).catch((error) => onRefused(errorMessage(error))),
  });
  return [
    gesture("open", openWith, <AppWindow size={16} />),
    gesture("reveal", reveal, <FolderOpen size={16} />),
    gesture("copy", copy, <Copy size={16} />),
  ];
}

/**
 * Une page HTML du disque, pour la vue du socle : isolée, sans script ni réseau (AP-168). Ses images se cherchent dans
 * son dossier ; celle d’Internet reste vide.
 */
const pageOf = (path: string, html: string): SheetFileView["page"] => ({
  html,
  onLink: openLink,
  onLocalLink: openLink,
  resolveImage: (src) => (isLocalImageReference(src) ? loadConversationImage(folderOf(path), src) : null),
});

/** Ce que le type d’un fichier ajoute à sa feuille, une fois lu. */
function viewOf(
  { kind, path }: PillFile,
  title: string,
  read: ReadyFile | undefined,
  pages: Pages,
  player?: Player,
): { view: Partial<SheetFileView>; children?: ReactNode } {
  // Son extension choisit le lecteur, même si l’agent lui donne un autre titre.
  const name = nameOf(path);
  // Pas encore prêt : le cadre d’attente du socle.
  if (!read) return { view: { document: { name } } };
  if (kind === "audio" || kind === "video")
    return { view: { media: { kind, src: read.src ?? "", ...(player ? playerOf(player) : {}) } } };
  if (kind === "html") return { view: { page: pageOf(path, read.text ?? "") } };
  if (read.text !== undefined)
    return {
      view: { isWide: kind === "code" },
      children: (
        <Code block wrap={kind !== "code"} label={title}>
          {read.text}
        </Code>
      ),
    };
  const { src = "", type } = read;
  return { view: { document: { name, src, ...(type ? { type } : {}), loadPdf, loadOffice, ...pages } } };
}

/** Le lecteur de devant : ce que le cœur en veut, et où lui dire où il en est. */
interface Player {
  wanted: PillMedia;
  tell: (report: Omit<MediaReport, "question" | "item" | "serial">) => void;
}

/** Le cœur décide, le lecteur joue et rend compte (AP-179). */
const playerOf = ({ wanted, tell }: Player): Partial<NonNullable<SheetFileView["media"]>> => ({
  isPlaying: wanted.playing,
  ...(wanted.seek ? { position: wanted.seek } : {}),
  onPlayingChange: (playing) => tell({ playing }),
  onProgress: (progress) => tell(progress),
  onEnded: () => tell({ ended: true }),
  onError: () => tell({ failed: true }),
});

interface Pages {
  page: number;
  onPageChange: (page: number) => void;
  onOpen: (pages: number) => void;
}

/** Ajoute aux feuilles ce que montre leur fichier. Seul celui de devant se prépare. */
export function useFiles(
  preview: { question: string; item: string; page?: number; media?: PillMedia } | null,
  contents: readonly Content[],
) {
  const p = useT().pill.preview.file;
  const [reads, setReads] = useState<Record<string, Read>>({});
  const [refusal, setRefusal] = useState<{ key: string; reason: string }>();
  const { question = "", item = "", page: said = 1 } = preview ?? {};
  // Une touche tenue tourne les pages sans attendre le cœur : la dernière demandée se voit, ses réponses en retard non.
  const [turned, setTurned] = useState({ of: "", pages: [1] });
  const of = `${question}/${item}`;
  const asked = turned.of === of && turned.pages.includes(said) ? turned.pages : [said];
  const page = asked.at(-1) ?? said;
  if (asked.length > 1 && page === said) setTurned({ of, pages: [said] });
  const front = contents.find(({ id }) => id === item)?.show.file;
  const isRead = front?.kind !== undefined;
  const wanted = preview?.media;
  const serial = wanted?.serial ?? 0;
  const tell: Player["tell"] = (report) => void reportMedia({ question, item, serial, ...report }).catch(refused);
  // Un son ou une vidéo que le cœur n’a pas pu préparer ne se lira pas : le récit continue.
  const ready = reads[of];
  const isLost = ready !== undefined && "failure" in ready && (front?.kind === "audio" || front?.kind === "video");
  useEffect(() => {
    if (isLost) void reportMedia({ question, item, serial: 0, failed: true }).catch(refused);
  }, [question, item, isLost]);
  useEffect(() => {
    if (!isRead) return;
    let live = true;
    const keep = (read: Read) => live && setReads((known) => ({ ...known, [of]: read }));
    prepareFile(question, item).then(keep, (error) => keep({ failure: errorMessage(error) }));
    return () => {
      live = false;
    };
  }, [question, item, of, isRead]);

  return (id: string, show: PillShow, sheet: PreviewSheet): PreviewSheet => {
    const key = `${question}/${id}`;
    const gestures = gesturesFor(question, id, (reason) => setRefusal({ key, reason }));
    const told = refusal?.key === key ? refusal.reason : undefined;
    const caption = (...parts: (string | undefined)[]) => {
      const said = [show.caption, ...parts].filter(Boolean).join(" · ");
      return said ? { caption: said } : {};
    };
    const { file } = show;
    if (!file) return { ...sheet, ...(told ? caption(told) : {}), file: { icon: ICONS.image, gestures } };
    const icon = file.kind ? ICONS[file.kind] : <FileUnknown />;
    const size = file.size === undefined ? undefined : formatSize(file.size);
    const { title } = sheet;
    if (!file.kind) return { id, title, ...caption(size, told), file: { icon, gestures } };
    const read = reads[key];
    if (read && "failure" in read)
      return { id, title, ...caption(size, told), file: { icon, gestures, failure: read.failure } };
    const pages: Pages = {
      page,
      onPageChange: (next) => {
        setTurned({ of, pages: [...asked, next] });
        void turnTo(next).catch(refused);
      },
      onOpen: (count) => void tellPages(id, count).catch(refused),
    };
    const player = id === item && wanted ? { wanted, tell } : undefined;
    const { view, ...body } = viewOf(file, title, read, pages, player);
    return {
      id,
      title,
      ...caption(read?.rough ? p.rough : undefined, told),
      ...body,
      file: { icon, gestures, ...view },
    };
  };
}
