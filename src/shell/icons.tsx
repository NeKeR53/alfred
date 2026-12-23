import { icons, type LucideIcon, Square } from "lucide-react";
import { type ComponentType, createElement, memo, type ReactElement, useState } from "react";

/** Icône Lucide désignée par son nom en minuscules et tirets (« list-checks »), tel qu’écrit dans un manifeste. */
function iconByName(name: string | null | undefined): LucideIcon {
  if (!name) return Square;
  const key = name
    .split("-")
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
    .join("");
  return (icons as Record<string, LucideIcon>)[key] ?? Square;
}

/**
 * Icône Lucide d’une longue liste (menu des Réglages) : l’élément que l’icône rendrait, sans son enveloppe
 * `forwardRef`. Un composant monté par icône au lieu de deux (budgets de rendu, AGENTS.md). Mesure du parcours des
 * budgets, étape « Réglages, Marketplaces » : 410 composants montés avec les 24 rubriques, 385 avec cette icône.
 */
export function listIcon(Icon: ComponentType<{ size?: number; "aria-hidden"?: "true" }>, size = 16): ReactElement {
  const props = { size, "aria-hidden": "true" as const };
  const render = (Icon as unknown as { render?: (props: object, ref: null) => ReactElement }).render;
  return render ? render(props, null) : createElement(Icon, props);
}

export function NamedIcon({ name, size = 15 }: { name: string | null | undefined; size?: number }) {
  // Une icône de lucide-react : la même à chaque affichage pour un même nom, sans son enveloppe (budgets de rendu).
  return listIcon(iconByName(name), size);
}

/** Une icône de section qui désigne une image du module (`icons/jira.svg`) plutôt qu’un nom Lucide. */
export function isImageIcon(icon: string | null | undefined): boolean {
  return Boolean(icon && /[./]/.test(icon));
}

/**
 * Icône d’une entrée du menu : le logo posé dans le module (adresse `data:` fournie par Alfred), dans ses propres
 * couleurs, sinon l’icône Lucide nommée. Une image absente ou illisible retombe sur l’icône par défaut.
 * `memo` mesuré (budgets de rendu) : les icônes du menu ne se redessinent plus à chaque rendu de la coquille.
 */
export const SectionIcon = memo(function SectionIcon({
  section,
  size = 15,
}: {
  section: { icon?: string | null; iconUrl?: string | null };
  size?: number;
}) {
  const [broken, setBroken] = useState<string>();
  const { icon, iconUrl } = section;
  if (iconUrl && broken !== iconUrl) {
    return (
      <img
        data-icon-image=""
        src={iconUrl}
        width={size}
        height={size}
        alt=""
        aria-hidden="true"
        draggable={false}
        onError={() => setBroken(iconUrl)}
      />
    );
  }
  // Sans passer par `NamedIcon` : un composant monté de moins par section du menu (budgets de rendu).
  return listIcon(iconByName(isImageIcon(icon) ? null : icon), size);
});
