/**
 * Ligne « Politique » (de mise à jour) d’une fiche : la politique, et son menu de choix à droite (Drawer, action de ligne avec
 * menu ; une seule coche). Pour un élément, « Comme le marketplace » reprend la politique de son marketplace.
 */
import { SlidersHorizontal } from "lucide-react";
import { type DetailField, DropdownMenu } from "socle-ui";
import type { AlfredMessages } from "../../i18n";
import { POLICIES, type UpdatePolicy } from "./policy";

const INHERIT = "inherit";

export function policyField({
  t,
  label,
  value,
  selected,
  inherited,
  onChange,
}: {
  /** Libellés de la langue en cours (`useT()` de l’écran). */
  t: AlfredMessages;
  label: string;
  value: string;
  /** Politique choisie ; `undefined` : celle du marketplace. */
  selected: UpdatePolicy | undefined;
  /** Politique du marketplace : présente, l’élément peut la reprendre. */
  inherited?: UpdatePolicy;
  onChange: (policy: UpdatePolicy | null) => void;
}): DetailField {
  return {
    id: "update-policy",
    label: t.updates.policy,
    value,
    action: {
      type: "icon",
      icon: <SlidersHorizontal size={16} aria-hidden />,
      label: t.updates.changePolicy(label),
      menu: (
        <DropdownMenu.Section
          title={t.updates.title}
          selectionMode="single"
          selectedKeys={[selected ?? INHERIT]}
          onSelectionChange={(keys) => {
            const [key] = [...keys];
            if (key !== undefined) onChange(key === INHERIT ? null : (key as UpdatePolicy));
          }}
        >
          {inherited ? (
            <DropdownMenu.Item id={INHERIT} label={t.updates.likeMarketplace(t.updates.policies[inherited])} />
          ) : null}
          {POLICIES.map((policy) => (
            <DropdownMenu.Item key={policy} id={policy} label={t.updates.policies[policy]} />
          ))}
        </DropdownMenu.Section>
      ),
    },
  };
}
