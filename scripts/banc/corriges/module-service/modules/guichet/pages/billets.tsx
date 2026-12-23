// Recette : Catalog
import { notifyActionError, useAlfredState } from "@alfred/sdk";
import { ListPage } from "socle-ui";

interface Billet {
  id: number;
  titre: string;
  etat: string;
  ouvert_le: string;
}

export default function Billets() {
  const billets = useAlfredState<Billet[]>("guichet/billets");
  return (
    <ListPage
      title="Billets"
      rows={billets.data?.map((un) => ({ ...un, id: String(un.id) }))}
      columns={[
        { id: "titre", label: "Titre" },
        { id: "etat", label: "État" },
        { id: "ouvert_le", label: "Ouvert le", type: "date" },
      ]}
      search
      empty={{ title: "Aucun billet" }}
      isLoading={billets.refreshing}
      hasError={Boolean(billets.error)}
      onRetry={() => void billets.refresh()}
      onActionError={notifyActionError}
    />
  );
}
