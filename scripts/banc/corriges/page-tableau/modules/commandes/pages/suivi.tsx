// Recette : Catalog
import { db, notifyActionError, useAsync } from "@alfred/sdk";
import { ListPage } from "socle-ui";

interface Commande {
  id: string;
  numero: string;
  client: string;
  statut: string;
  montant: number;
  date_commande: string;
}

const lister = () => db.query<Commande>("SELECT * FROM commandes_commandes ORDER BY date_commande DESC");

export default function Suivi() {
  const commandes = useAsync(lister, []);
  return (
    <ListPage
      title="Suivi"
      rows={commandes.data}
      columns={[
        { id: "numero", label: "Numéro" },
        { id: "client", label: "Client" },
        { id: "statut", label: "Statut" },
        { id: "montant", label: "Montant", type: "number" },
        { id: "date_commande", label: "Date", type: "date" },
      ]}
      filters={[
        {
          id: "statut",
          label: "Statut",
          allLabel: "Tous les statuts",
          options: ["en attente", "expédiée", "livrée", "annulée"].map((id) => ({ id, label: id })),
        },
      ]}
      empty={{ title: "Aucune commande" }}
      isLoading={commandes.refreshing}
      hasError={Boolean(commandes.error)}
      onRetry={commandes.reload}
      onActionError={notifyActionError}
    />
  );
}
