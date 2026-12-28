/**
 * Un lien d’un texte montré par la pastille ou la grande vue. Une adresse web ou de mail prend la place de la vue : le
 * cœur la ferme, sans répondre à sa question (AP-166). Une vidéo ou un son du disque s’ouvre dans la grande vue, à la
 * place de la diapo, et la rend ensuite (AP-179). Rien d’autre.
 */
import { markdownUrl } from "../agent/lib/markdown";
import { followPillLink, openVideo } from "./api";
import { sayError } from "./store";

/** Un chemin ou `file:` vers un fichier qui se lit ; le cœur le vérifie. */
const MEDIA =
  /^(?!(?:https?|data|javascript|mailto):)[^#]+\.(?:mp4|m4v|mov|webm|mp3|m4a|wav|ogg|oga|opus|aac|flac)(?:#.*)?$/i;

export const openLink = (href: string) => {
  const url = markdownUrl(href);
  if (url) void followPillLink(url).catch(sayError);
  else if (MEDIA.test(href.trim())) void openVideo(href.trim()).catch(sayError);
};
