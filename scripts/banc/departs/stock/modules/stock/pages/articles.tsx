// Recette : Catalog
import { functions, notifyActionError, useAsync } from "@alfred/sdk";
import { ListPage, Spacer } from "socle-ui";

interface Article {
  id: string;
  nom: string;
  quantite: number;
}

const lister = () => functions.call<Article[]>("lister-articles", {});

export default function Articles() {
  const articles = useAsync(lister, []);
  return (
    <ListPage
      title="Articles"
      rows={articles.data}
      columns={[
        { id: "nom", label: "Article" },
        { id: "quantite", label: "Quantité", type: "number" },
      ]}
      empty={{ title: "Aucun article", description: "La réserve est vide." }}
      footer={<Spacer size={articles.donnees.length} />}
      isLoading={articles.refreshing}
      hasError={Boolean(articles.error)}
      onRetry={articles.reload}
      onActionError={notifyActionError}
    />
  );
}
