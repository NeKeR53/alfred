/**
 * Ligne « Politique » (de mise à jour) d’une fiche : la politique, et son menu de choix à droite (Drawer, action de ligne avec
 * menu ; une seule coche). Pour un élément, « Comme le marketplace » reprend la politique de son marketplace.
 */
import { SlidersHorizontal } from "lucide-react";
import { type DetailField, DropdownMenu } from "socle-ui";
import { POLICIES, POLICY_LABELS, type UpdatePolicy } from "./policy";

const INHERIT = "inherit";

export function policyField({
  label,
  value,
  selected,
  inherited,
  onChange,
}: {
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
    label: "Politique",
    value,
    action: {
      type: "icon",
      icon: <SlidersHorizontal size={16} aria-hidden />,
      label: `Changer la politique de mise à jour de ${label}`,
      menu: (
        <DropdownMenu.Section
          title="Politique de mise à jour"
          selectionMode="single"
          selectedKeys={[selected ?? INHERIT]}
          onSelectionChange={(keys) => {
            const [key] = [...keys];
            if (key !== undefined) onChange(key === INHERIT ? null : (key as UpdatePolicy));
          }}
        >
          {inherited ? (
            <DropdownMenu.Item
              id={INHERIT}
              label={`Comme le marketplace (${POLICY_LABELS[inherited].toLowerCase()})`}
            />
          ) : null}
          {POLICIES.map((policy) => (
            <DropdownMenu.Item key={policy} id={policy} label={POLICY_LABELS[policy]} />
          ))}
        </DropdownMenu.Section>
      ),
    },
  };
}
