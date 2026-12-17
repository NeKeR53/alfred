/**
 * Choix d’une icône : une grille d’icônes Lucide courantes, une recherche dans toutes les autres, et « Par défaut »
 * (l’icône du modèle, ou le logo du service) pour revenir en arrière. La valeur est le nom Lucide (« list-checks »),
 * ou une chaîne vide pour l’icône par défaut. Sert à « Changer l’icône… » (menu de gauche, fiche d’un module) et à
 * « Ajouter une page ».
 */
import { icons } from "lucide-react";
import { useState } from "react";
import { SearchInput, IconPicker as SocleIconPicker, Stack, Text } from "socle-ui";
import { useT } from "../i18n";
import { NamedIcon, SectionIcon } from "./icons";

/** Icônes proposées d’office : celles qui disent le sujet d’une page de travail. */
const COMMON = [
  "list-checks",
  "layout-dashboard",
  "inbox",
  "mail",
  "calendar",
  "users",
  "user",
  "folder",
  "file-text",
  "briefcase",
  "building-2",
  "chart-line",
  "chart-column",
  "chart-pie",
  "rocket",
  "flask-conical",
  "server",
  "database",
  "cloud",
  "git-branch",
  "git-pull-request",
  "bug",
  "ticket",
  "kanban",
  "clipboard-list",
  "book-open",
  "notebook",
  "receipt",
  "wallet",
  "credit-card",
  "shopping-cart",
  "package",
  "truck",
  "phone",
  "message-square",
  "headset",
  "bell",
  "star",
  "house",
  "settings",
  "wrench",
  "shield",
  "key-round",
  "globe",
  "map",
  "image",
  "code",
  "terminal",
  "cpu",
  "zap",
  "clock",
  "workflow",
  "boxes",
  "tags",
];

/** « ListChecks » → « list-checks », « Building2 » → « building-2 ». */
function kebab(key: string): string {
  return key
    .replace(/([a-z0-9])([A-Z])/g, "$1-$2")
    .replace(/([a-zA-Z])([0-9])/g, "$1-$2")
    .toLowerCase();
}

/** Toutes les icônes Lucide, par leur nom ; celles dont le nom ne se relit pas à l’identique sont écartées. */
let allNames: string[] | undefined;
function everyIcon(): string[] {
  allNames ??= Object.keys(icons)
    .map(kebab)
    .filter((name) => {
      const key = name
        .split("-")
        .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
        .join("");
      return key in icons;
    });
  return allNames;
}

const LIMIT = 60;

/** Icônes proposées pour une recherche : les courantes sans recherche, sinon les premières qui la contiennent. */
function shownIcons(query: string): string[] {
  const words = query.trim().toLowerCase().replace(/\s+/g, "-");
  const known = new Set(everyIcon());
  if (!words) return COMMON.filter((name) => known.has(name));
  const found = everyIcon().filter((name) => name.includes(words));
  return found.slice(0, LIMIT);
}

export function IconPicker({
  value,
  onChange,
  fallback,
  label,
}: {
  /** Nom Lucide choisi ; vide pour l’icône par défaut. */
  value: string;
  onChange: (name: string) => void;
  /** Ce que montre « Par défaut » : l’icône du modèle (nom Lucide) ou le logo du service (adresse `data:`). */
  fallback?: { icon?: string | null; iconUrl?: string | null };
  label?: string;
}) {
  const t = useT();
  const text = t.shell.icons;
  const [query, setQuery] = useState("");
  const shown = shownIcons(query);
  const more =
    query.trim() !== "" && everyIcon().filter((name) => name.includes(query.trim().toLowerCase())).length > LIMIT;
  // « Par défaut » en tête : l’icône du modèle ou le logo du service (valeur vide).
  const options = [
    {
      value: "",
      label: text.byDefault,
      icon: fallback?.iconUrl ? (
        <SectionIcon section={fallback} size={18} />
      ) : (
        <NamedIcon name={fallback?.icon ?? "square"} size={18} />
      ),
    },
    ...shown.map((name) => ({ value: name, label: name, icon: <NamedIcon name={name} size={18} /> })),
  ];
  return (
    <Stack gap={8}>
      <SearchInput label={text.search} onChange={(criteria) => setQuery(criteria.text)} />
      <SocleIconPicker label={label ?? text.label} hideLabel options={options} value={value} onChange={onChange} />
      {shown.length === 0 ? (
        <Text size="meta" tone="muted">
          {text.none}
        </Text>
      ) : more ? (
        <Text size="meta" tone="muted">
          {text.firstOnly(LIMIT)}
        </Text>
      ) : null}
    </Stack>
  );
}
