/**
 * Icône et teinte d’un agent, les mêmes partout : menu, panneau, réglages et pastille (AP-52). Le smoking d’Alfred (AP-103), le
 * marteau de Builder, et pour chaque fiche l’icône de son métier. Le cœur la donne toujours (`icon` de `roster.list`) :
 * celle de la fiche, sinon tirée de sa mission. Liste courte, nommée une à une : la fenêtre de la pastille ne charge pas
 * toutes les icônes de Lucide. `agentIcons.json` est la source des noms, que le cœur lit aussi.
 */
import {
  BookOpen,
  Bot,
  BottleWine,
  Bug,
  Calendar,
  Car,
  ChartColumn,
  ChefHat,
  ClipboardList,
  Code,
  Database,
  Dumbbell,
  FileText,
  GitPullRequest,
  GraduationCap,
  Hammer,
  Headset,
  HeartPulse,
  House,
  Image,
  Languages,
  type LucideIcon,
  Mail,
  MessageSquare,
  Mic,
  Music,
  Newspaper,
  PawPrint,
  Plane,
  Presentation,
  Receipt,
  Rocket,
  Scale,
  Search,
  Server,
  Shield,
  ShoppingCart,
  Sprout,
  Ticket,
  Users,
  Wallet,
} from "lucide-react";
import { type ComponentType, createElement } from "react";
import { Tuxedo } from "socle-ui";
import { ALFRED_AGENT, BUILDER_AGENT } from "./ids";

/** Icônes qu’une fiche peut prendre, par leur nom. */
export const AGENT_ICONS: Record<string, LucideIcon> = {
  mail: Mail,
  ticket: Ticket,
  hammer: Hammer,
  "git-pull-request": GitPullRequest,
  rocket: Rocket,
  bug: Bug,
  server: Server,
  calendar: Calendar,
  mic: Mic,
  "message-square": MessageSquare,
  receipt: Receipt,
  wallet: Wallet,
  "shopping-cart": ShoppingCart,
  users: Users,
  headset: Headset,
  newspaper: Newspaper,
  search: Search,
  "file-text": FileText,
  presentation: Presentation,
  languages: Languages,
  "chart-column": ChartColumn,
  database: Database,
  image: Image,
  music: Music,
  house: House,
  plane: Plane,
  "heart-pulse": HeartPulse,
  "graduation-cap": GraduationCap,
  shield: Shield,
  scale: Scale,
  code: Code,
  "clipboard-list": ClipboardList,
  "bottle-wine": BottleWine,
  "chef-hat": ChefHat,
  sprout: Sprout,
  car: Car,
  dumbbell: Dumbbell,
  "book-open": BookOpen,
  "paw-print": PawPrint,
  bot: Bot,
};

/** Un dessin d’icône, à la taille du texte sans `size`. */
export type AgentGlyph = ComponentType<{ size?: number; "aria-hidden"?: "true" }>;

/** Le visage d’Alfred, partout le même : sans nom, il est décoratif. Sans enveloppe : un composant monté, pas deux. */
const AlfredGlyph: AgentGlyph = Tuxedo;

/** Icône d’un agent ; `icon` : celle que le cœur donne pour sa fiche. */
export function agentIconOf(id: string, icon?: string | null): AgentGlyph {
  if (id === ALFRED_AGENT) return AlfredGlyph;
  if (id === BUILDER_AGENT) return Hammer;
  return AGENT_ICONS[icon ?? ""] ?? Bot;
}

export function AgentIcon({ id, icon, size }: { id: string; icon?: string | null; size: number }) {
  // Un composant de lucide-react, du module : le même à chaque affichage pour un même agent.
  return createElement(agentIconOf(id, icon), { size, "aria-hidden": "true" });
}
