// Recette : Catalog
import { db, notifyActionError, useAsync } from "@alfred/sdk";
import { Plus } from "lucide-react";
import { ListPage, useOpenForm } from "socle-ui";

interface Livre {
  id: string;
  titre: string;
  auteur: string;
  note: number;
}

const lister = () => db.query<Livre>("SELECT * FROM livres_livres ORDER BY titre");

export default function Livres() {
  const livres = useAsync(lister, []);
  const openForm = useOpenForm();
  const ajouter = () =>
    openForm({
      title: "Nouveau livre",
      fields: [
        { type: "text", name: "titre", label: "Titre", isRequired: true },
        { type: "text", name: "auteur", label: "Auteur", isRequired: true },
        { type: "number", name: "note", label: "Note sur 5", min: 0, max: 5, isRequired: true },
      ],
      submitLabel: "Ajouter",
      onSubmit: async (valeurs) => {
        await db.execute("INSERT INTO livres_livres VALUES (?, ?, ?, ?)", [
          crypto.randomUUID(),
          valeurs.titre as string,
          valeurs.auteur as string,
          valeurs.note as number,
        ]);
        livres.reload();
      },
    });
  return (
    <ListPage
      title="Livres"
      rows={livres.data}
      columns={[
        { id: "titre", label: "Titre" },
        { id: "auteur", label: "Auteur" },
        { id: "note", label: "Note", type: "number" },
      ]}
      empty={{ title: "Aucun livre", description: "Ajoutez votre première lecture." }}
      actions={[{ id: "ajouter", label: "Nouveau livre", icon: <Plus size={16} />, primary: true, onPress: ajouter }]}
      isLoading={livres.refreshing}
      hasError={Boolean(livres.error)}
      onRetry={livres.reload}
      onActionError={notifyActionError}
    />
  );
}
