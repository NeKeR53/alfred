// Recette : ListDetail
// Quand : « retrouver », beaucoup d’éléments de même nature à chercher et filtrer. Le détail s’ouvre dans le panneau
// (exemple `panneau`), que cette page nourrit par `shell.publish`.
import { announceChange, db, notifyActionError, shell, useAsync } from "@alfred/sdk";
import { Plus } from "lucide-react";
import { useState } from "react";
import { ListPage, type StatusMap, useOpenForm } from "socle-ui";

interface Pret {
  id: string;
  outil: string;
  personne: string;
  rendre_le: string;
  etat: string;
}

const ETATS = {
  prete: { label: "Prêté", tone: "info" },
  rendu: { label: "Rendu", tone: "success" },
  retard: { label: "En retard", tone: "danger" },
} satisfies StatusMap;
const lister = () => db.query<Pret>("SELECT * FROM prets_prets ORDER BY rendre_le");

export default function Prets() {
  const prets = useAsync(lister, []);
  const [choisi, choisir] = useState<string>();
  const openForm = useOpenForm();
  const ajouter = () =>
    openForm({
      title: "Nouveau prêt",
      submitLabel: "Ajouter",
      fields: [
        { type: "text", name: "outil", label: "Outil", isRequired: true },
        { type: "text", name: "personne", label: "Prêté à", isRequired: true },
        // Un formulaire n’a pas de champ de date : un nombre de jours, ou un `DatePicker` dans une page.
        { type: "number", name: "jours", label: "À rendre dans (jours)", min: 1, defaultValue: 7 },
      ],
      onSubmit: async (valeurs) => {
        await db.execute("INSERT INTO prets_prets (id, outil, personne, rendre_le, etat) VALUES (?, ?, ?, date('now', ?), 'prete')", [
          crypto.randomUUID(),
          valeurs.outil as string,
          valeurs.personne as string,
          `+${valeurs.jours} days`,
        ]);
        prets.reload();
        void announceChange();
      },
    });
  return (
    <ListPage
      title="Prêts"
      rows={prets.data}
      columns={[
        { id: "outil", label: "Outil" },
        { id: "personne", label: "Prêté à" },
        { id: "rendre_le", label: "À rendre le", type: "date" },
        { id: "etat", label: "État", type: "status", statuses: ETATS },
      ]}
      search
      filters={[
        {
          id: "etat",
          label: "État",
          allLabel: "Tous les états",
          options: Object.entries(ETATS).map(([id, { label }]) => ({ id, label })),
        },
      ]}
      selectedId={choisi}
      onSelect={(pret) => {
        choisir(pret?.id);
        void shell.publish(pret?.id ?? null);
      }}
      actions={[{ id: "ajouter", label: "Nouveau prêt", icon: <Plus size={16} />, primary: true, onPress: ajouter }]}
      empty={{ title: "Aucun prêt", description: "Notez l’outil que vous prêtez." }}
      isLoading={prets.refreshing}
      hasError={Boolean(prets.error)}
      onRetry={prets.reload}
      onActionError={notifyActionError}
    />
  );
}
