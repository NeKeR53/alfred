/**
 * Listes simples des modales et des fiches de modules : `BulletList` et `DescriptionList` de socle-ui (D-577).
 */
import type { ReactNode } from "react";
import { Accordion, BulletList, DescriptionList, List, type ListItemData, Stack as SocleStack } from "socle-ui";
import { useT } from "../../i18n";
import { Stack, Text } from "../../kit";

/** Liste à puces, un élément par ligne. */
export function Bullets({ items, label }: { items: Array<{ key: string; content: ReactNode }>; label?: string }) {
  return <BulletList items={items} {...(label ? { label } : {})} />;
}

/** Éléments montrés d’emblée dans une liste de la fiche ; les suivants se déplient. */
const SHOWN_FACTS = 6;

/**
 * Liste titrée (pages, fonctions…) : au-delà de quelques éléments, un repli « … et N autres » : un module peut avoir
 * beaucoup de fonctions. Rien quand la liste est vide.
 */
export function Facts({ title, items, count = false }: { title: string; items: string[]; count?: boolean }) {
  const t = useT();
  if (items.length === 0) return null;
  const shown = items.length > SHOWN_FACTS + 1 ? items.slice(0, SHOWN_FACTS) : items;
  const rest = items.slice(shown.length);
  const bullets = (list: string[]) => <Bullets items={list.map((item) => ({ key: item, content: item }))} />;
  return (
    <SocleStack as="section" aria-label={title}>
      <Stack gap="xs">
        <Text weight="strong">{count ? `${title} · ${items.length}` : title}</Text>
        {bullets(shown)}
        {rest.length > 0 ? <Accordion title={t.modules.lists.more(rest.length)}>{bullets(rest)}</Accordion> : null}
      </Stack>
    </SocleStack>
  );
}

/** Paires libellé et valeur dans une modale (détail d’une automatisation, d’une entrée du journal). */
export function KeyValues({ items, label }: { items: Array<{ label: string; value: ReactNode }>; label?: string }) {
  return <DescriptionList items={items} {...(label ? { label } : {})} />;
}

/** Courte liste d’une fenêtre : `List` sans traits (D-400) ; rien sans élément. */
export function shortList(label: string, items: ListItemData[]): ReactNode {
  return items.length ? <List label={label} items={items} dividers={false} selectionMode="none" /> : undefined;
}
