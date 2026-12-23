// Panneau de droite de la page `liste` : `place_page` avec `{"kind":"panel","page":"prets/prets","role":"detail"}`.
// Quand : voir et modifier l’élément choisi, sans quitter la liste. Pas de texte « Sélectionnez… » : sans choix, Alfred
// n’affiche pas le panneau.
import { announceChange, db, notifyActionError, useAsync, useSelection } from "@alfred/sdk";
import { Check } from "lucide-react";
import { Drawer } from "socle-ui";

interface Pret {
  id: string;
  outil: string;
  personne: string;
  rendre_le: string;
  etat: string;
}

export default function DetailDuPret() {
  const id = useSelection<string>();
  const pret = useAsync(
    async () => (id ? (await db.query<Pret>("SELECT * FROM prets_prets WHERE id = ?", [id]))[0] : undefined),
    [id],
  );
  const rendre = async () => {
    if (!id) return;
    await db.execute("UPDATE prets_prets SET etat = 'rendu' WHERE id = ?", [id]);
    pret.reload();
    void announceChange();
  };
  return (
    <Drawer
      header={
        pret.data && {
          title: pret.data.outil,
          subtitle: pret.data.personne,
          actions: [{ id: "rendre", label: "Marquer rendu", icon: <Check size={16} />, primary: true, onPress: rendre }],
        }
      }
      sections={
        pret.data && [
          { id: "pret", title: "Prêt", fields: [{ label: "À rendre le", value: pret.data.rendre_le, type: "date" }] },
        ]
      }
      isLoading={pret.refreshing}
      hasError={Boolean(pret.error)}
      onRetry={pret.reload}
      onActionError={notifyActionError}
    />
  );
}
