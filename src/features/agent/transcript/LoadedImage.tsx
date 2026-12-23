import { useCallback, useEffect, useRef, useState } from "react";
import { type ImageSource, ImageThumbnail } from "socle-ui";
import { useT } from "../../../i18n";
import { errorMessage } from "../../../lib/errors";
import { withoutKey } from "../../../lib/records";
import { imageDataUrl } from "../lib/chatImages";

/** Une image lue, ou la raison de son échec. */
type Loaded = { url: string } | { failure: string };

/**
 * Images de l’espace de travail d’un agent, lues à la demande (reprises de `LoadedImage` de OneApp), prêtes pour
 * `ImageThumbnail` et `ImageGallery` de Socle : une image en ligne (`data:`) sert telle quelle ; une image citée par
 * son chemin est lue une fois, puis « Réessayer » la relit après un échec.
 */
export function useLoadedImages(wanted: readonly string[], load?: (reference: string) => Promise<string>) {
  const [entries, setEntries] = useState<Record<string, Loaded>>({});
  const started = useRef(new Set<string>());
  // Un autre dossier de travail (autre `load`) relit tout.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `load` change quand le dossier change.
  useEffect(() => {
    started.current = new Set();
    setEntries({});
  }, [load]);
  const fetch = useCallback(
    (reference: string) => {
      if (!load || imageDataUrl(reference) || started.current.has(reference)) return;
      started.current.add(reference);
      load(reference).then(
        (url) => setEntries((current) => ({ ...current, [reference]: { url } })),
        (error) => setEntries((current) => ({ ...current, [reference]: { failure: errorMessage(error) } })),
      );
    },
    [load],
  );
  const key = wanted.join("\n");
  useEffect(() => {
    for (const reference of key ? key.split("\n") : []) fetch(reference);
  }, [key, fetch]);
  const retry = (reference: string) => {
    started.current.delete(reference);
    setEntries((current) => withoutKey(current, reference));
    fetch(reference);
  };
  /** Adresse et état d’une image pour Socle : en ligne, lue, en lecture ou en échec, avec sa raison en légende. */
  const source = (reference: string): Pick<ImageSource, "src" | "status" | "onRetry" | "caption"> => {
    const inline = imageDataUrl(reference);
    if (inline) return { src: inline };
    const entry = entries[reference];
    if (!entry) return { status: "loading" };
    if ("url" in entry) return { src: entry.url };
    return { status: "error", caption: entry.failure, onRetry: () => retry(reference) };
  };
  return { source, fetch };
}

/** Image citée dans le Markdown d’un message : lue à la demande, agrandie d’un clic. */
export function LoadedImage({
  reference,
  alt,
  load,
  onSave,
}: {
  reference: string;
  alt: string;
  load: (reference: string) => Promise<string>;
  onSave?: () => void;
}) {
  const t = useT();
  const { source } = useLoadedImages([reference], load);
  return <ImageThumbnail alt={alt || t.agent.files.image} {...source(reference)} onDownload={onSave} />;
}
