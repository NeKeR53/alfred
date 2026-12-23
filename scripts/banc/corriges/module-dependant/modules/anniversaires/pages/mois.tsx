// Recette : Catalog
import { useAlfredState } from "@alfred/sdk";
import { ListPage } from "socle-ui";

interface Contact {
  id: string;
  nom: string;
  naissance: string;
}

const ceMois = (contact: Contact) => contact.naissance.slice(5, 7) === new Date().toISOString().slice(5, 7);

export default function Mois() {
  const contacts = useAlfredState<Contact[]>("contacts/contacts");
  return (
    <ListPage
      title="Ce mois-ci"
      rows={contacts.data?.filter(ceMois)}
      columns={[
        { id: "nom", label: "Nom" },
        { id: "naissance", label: "Naissance", type: "date" },
      ]}
      empty={{ title: "Aucun anniversaire ce mois-ci" }}
      isLoading={contacts.refreshing}
      hasError={Boolean(contacts.error)}
      onRetry={() => void contacts.refresh()}
    />
  );
}
