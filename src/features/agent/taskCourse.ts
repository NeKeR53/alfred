/**
 * Déroulé d’un sous-agent (AP-142) : son texte et ses outils, dans l’ordre d’arrivée. La session le tient en mémoire ;
 * le cœur le garde sur le disque (`task_course.rs`) et le rend à l’ouverture d’un travail.
 */
import type { TaskActivity } from "./harness";
import { boundedActivityContent } from "./model";

export type CourseItem =
  | { type: "text"; itemId: string; content: string; cut?: boolean }
  | ({ type: "activity" } & TaskActivity);

export interface TaskCourse {
  items: readonly CourseItem[];
  /** Le début n’est plus gardé. */
  cut: boolean;
}

/** Éléments gardés par travail : les derniers. */
export const MAX_COURSE_ITEMS = 100;

export const emptyCourse: TaskCourse = { items: [], cut: false };

/** Place du même élément, en partant de la fin (le plus souvent le dernier) ; -1 s’il est nouveau. */
function placeOf(items: readonly CourseItem[], item: CourseItem): number {
  let index = items.length - 1;
  while (index >= 0 && (items[index]?.type !== item.type || items[index]?.itemId !== item.itemId)) index -= 1;
  return index;
}

/** Élément à jour : un texte se complète (`append`) ou se remplace ; un outil garde le détail reçu au début. */
function updated(previous: CourseItem | undefined, next: CourseItem, append: boolean): CourseItem {
  if (next.type === "text") {
    const before = append && previous?.type === "text" ? previous.content : "";
    return { ...next, content: boundedActivityContent(before + next.content) };
  }
  const known = previous?.type === "activity" ? previous : undefined;
  const content = next.content ?? known?.content;
  return {
    ...next,
    detail: next.detail ?? known?.detail,
    actions: next.actions ?? known?.actions,
    ...(content === undefined ? {} : { content: boundedActivityContent(content, next.kind) }),
  };
}

function bounded(items: readonly CourseItem[], cut: boolean): TaskCourse {
  return items.length > MAX_COURSE_ITEMS ? { items: items.slice(-MAX_COURSE_ITEMS), cut: true } : { items, cut };
}

/** Ajoute un élément reçu de la session, ou met à jour celui du même identifiant, à sa place. */
export function addToCourse(course: TaskCourse = emptyCourse, item: CourseItem, append = false): TaskCourse {
  const index = placeOf(course.items, item);
  const next = updated(course.items[index], item, append);
  const items = [...course.items];
  items[index < 0 ? items.length : index] = next;
  return bounded(items, course.cut);
}

/**
 * Déroulé affiché : celui gardé sur le disque, complété par ce que la page a reçu depuis. Sur un même élément, la
 * page est à jour ; d’un texte, la plus longue des deux versions.
 */
export function mergeCourses(saved: TaskCourse, live: TaskCourse = emptyCourse): TaskCourse {
  const items = [...saved.items];
  for (const item of live.items) {
    const index = placeOf(items, item);
    const known = items[index];
    if (index < 0) items.push(item);
    else if (item.type === "text" && known?.type === "text" && known.content.length > item.content.length) continue;
    else items[index] = updated(known, item, false);
  }
  return bounded(items, saved.cut || live.cut);
}
