/**
 * Les images des cartes (AP-130), lues sur le disque par le cœur. La carte s’affiche sans les attendre ; une image absente
 * ou illisible ne montre rien : son nom reste.
 */
import { useEffect, useState } from "react";
import { readPicture } from "./core";

/** Une image lue, ou `""` si elle ne se lit pas : elle n’est pas redemandée. */
type Pictures = Readonly<Record<string, string>>;

const NONE: Pictures = {};

/** `paths` vide : la pile est repliée, les images sont oubliées. */
export function usePictures(paths: readonly string[]): Pictures {
  const [pictures, setPictures] = useState<Pictures>(NONE);
  const key = paths.join("\n");
  useEffect(() => {
    if (!key) {
      setPictures(NONE);
      return;
    }
    let isCurrent = true;
    const keep = (path: string, src: string) => {
      if (isCurrent) setPictures((known) => ({ ...known, [path]: src }));
    };
    for (const path of key.split("\n"))
      readPicture(path).then(
        (src) => keep(path, src),
        (error: unknown) => {
          console.warn("Image de la carte non lue :", error);
          keep(path, "");
        },
      );
    return () => {
      isCurrent = false;
    };
  }, [key]);
  return pictures;
}
