/**
 * Le panneau de droite d’une page, dans la zone droite d’un `Workspace` de socle-ui (D-598), à la place du panneau de
 * détail d’AppShell. Ce que la page y met ne change pas : sa page placée en panneau (`placement: { kind: "panel" }`,
 * un `Drawer`), la conversation d’un agent lancé par la page. L’ouverture pilotée par la page reste la même
 * (`shell.setPanelVisible`) ; sans demande, l’état choisi par l’utilisateur est mémorisé.
 *
 * Le `Workspace` est toujours rendu, panneau ou non : les pages gardées montées au centre ne sont jamais remontées
 * quand un panneau apparaît. Son `id` suit la page affichée : chaque page garde sa largeur et son ouverture (D-611 de
 * socle).
 *
 * Une fonction qui rend des éléments, pas un composant : un composant de plus serait monté et rendu à chaque rendu de la
 * coquille (budgets de rendu).
 */
import type { ReactNode } from "react";
import { type TabItem, Workspace } from "socle-ui";
import { messages } from "../i18n";

/** Onglets en tête du panneau (`Workspace.Zone`, D-598) : la page rend le contenu de l’onglet choisi. */
export interface DetailTabs {
  tabs: TabItem[];
  selectedTab: string;
  onTabChange: (tab: string) => void;
  onTabClose?: (tab: string) => void;
}

export interface DetailZoneProps {
  /** La page affichée (sa référence, ou `agent`, `modules`…) : clé de mémoire de son panneau. */
  id: string;
  /** Contenu du panneau de droite ; sans lui, ni zone ni bouton. */
  detail?: ReactNode;
  /** Ouverture demandée par la page ; absente, l’état mémorisé. */
  isOpen?: boolean;
  onOpenChange?: (isOpen: boolean) => void;
  /** Onglets en tête du panneau ; absents, le panneau n’a pas d’en-tête. */
  tabs?: DetailTabs;
  /** Le contenu de la page, au centre. */
  children: ReactNode;
}

export function detailZone({ id, detail, isOpen, onOpenChange, tabs, children }: DetailZoneProps) {
  const text = messages().shell.page;
  return (
    <Workspace id={`alfred-page:${id}`}>
      <Workspace.Zone placement="center" label={text.content} header={false}>
        {children}
      </Workspace.Zone>
      {detail ? (
        <Workspace.Zone
          placement="right"
          label={text.rightPanel}
          header={Boolean(tabs)}
          {...(tabs
            ? {
                tabs: tabs.tabs,
                selectedTab: tabs.selectedTab,
                onTabChange: tabs.onTabChange,
                ...(tabs.onTabClose ? { onTabClose: tabs.onTabClose } : {}),
              }
            : {})}
          defaultSize={400}
          {...(isOpen !== undefined ? { isOpen } : {})}
          {...(onOpenChange ? { onOpenChange } : {})}
        >
          {detail}
        </Workspace.Zone>
      ) : null}
    </Workspace>
  );
}

/** L’ouverture du panneau telle que le cadre de la page la donne, sans clé vide. */
export function detailOpen(
  frame:
    | { isDetailOpen?: boolean | undefined; onDetailOpenChange?: ((isOpen: boolean) => void) | undefined }
    | undefined,
): { isOpen?: boolean; onOpenChange?: (isOpen: boolean) => void } {
  if (!frame) return {};
  return {
    ...(frame.isDetailOpen !== undefined ? { isOpen: frame.isDetailOpen } : {}),
    ...(frame.onDetailOpenChange ? { onOpenChange: frame.onDetailOpenChange } : {}),
  };
}
