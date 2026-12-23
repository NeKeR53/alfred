/**
 * Les gabarits de socle-ui tels que les pages des modules les reçoivent (AP-105). socle-ui 8 n’a plus de `description` sous un
 * titre ; une page déjà écrite en a encore. Son texte ne se perd pas :
 * - `PageSection` et `DetailPage.Section` : un fait court (« Salon », « 5 branches ») reste visible à côté du titre
 *   (`meta`) ; une phrase passe dans le « ? » du titre (`hint`) ; sans titre, le texte devient le nom du bloc (`label`) ;
 * - `ListPage`, qui n’a pas de « ? » : il passe au pied de la liste (`summary`).
 * La console de la page le dit une fois par gabarit : l’agent la lit avec `page_logs`.
 *
 * `scripts/gen-runtime-shims.mjs` exporte ces trois noms à la place de ceux du socle ; le reste vient du socle tel quel.
 */
import {
  type DetailPageProps,
  type ListPageProps,
  type PageSectionProps,
  DetailPage as SocleDetailPage,
  ListPage as SocleListPage,
  PageSection as SoclePageSection,
} from "socle-ui";

const told = new Set<string>();

function tell(name: string, instead: string) {
  if (told.has(name)) return;
  told.add(name);
  console.warn(`\`description\` de \`${name}\` n’existe plus dans socle-ui 8 : ${instead}`);
}

/** Un fait se lit d’un coup d’œil : court, et sans point final. Une phrase explique : elle va dans le « ? ». */
const isFact = (text: string) => text.length <= 64 && !/[.!?…]\s*$/.test(text);

export type PageSectionCompatProps = PageSectionProps & {
  /** @deprecated `hint` : une explication, dans le « ? » du titre ; `meta` : un fait court, à côté du titre. */
  description?: string;
};

export function PageSection({ description, ...props }: PageSectionCompatProps) {
  if (!description) return <SoclePageSection {...props} />;
  tell("PageSection", "`hint` pour une explication, `meta` pour un fait court, ou rien.");
  if (!props.title) return <SoclePageSection {...props} label={props.label ?? description} />;
  if (props.meta === undefined && isFact(description)) return <SoclePageSection {...props} meta={description} />;
  return <SoclePageSection {...props} hint={props.hint ?? description} />;
}

function DetailPageCompat(props: DetailPageProps) {
  return <SocleDetailPage {...props} />;
}

export const DetailPage = Object.assign(DetailPageCompat, SocleDetailPage, { Section: PageSection });

export type ListPageCompatProps<Row extends { id: string }> = ListPageProps<Row> & {
  /** @deprecated Retirer ce texte, ou le donner à `summary` s’il apprend quelque chose. */
  description?: string;
};

export function ListPage<Row extends { id: string }>({ description, ...props }: ListPageCompatProps<Row>) {
  if (!description) return <SocleListPage<Row> {...props} />;
  tell("ListPage", "retire-le, ou donne à `summary` un fait utile sur la liste.");
  return <SocleListPage<Row> {...props} summary={[...(props.summary ?? []), description]} />;
}
