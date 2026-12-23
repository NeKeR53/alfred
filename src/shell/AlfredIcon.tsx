import { Icon } from "lucide-react";

/** Le smoking d’Alfred, le même que dans la barre des menus, en aplat de la couleur du texte. */
export function AlfredIcon({ size = 24 }: { size?: number }) {
  return (
    <Icon iconNode={SUIT} viewBox="3 8.6 58 58" size={size} fill="currentColor" stroke="none" aria-hidden="true" />
  );
}

const SUIT: React.ComponentProps<typeof Icon>["iconNode"] = [
  ["path", { d: "M4 61C4 40 10 22 17.6 14L32 56 46.4 14C54 22 60 40 60 61Z", key: "suit" }],
  ["path", { d: "M22.8 16.6 32 20.6 41.2 16.6V29L32 25 22.8 29Z", key: "tie" }],
  ["circle", { cx: "32", cy: "22.8", r: "3.9", key: "knot" }],
];
