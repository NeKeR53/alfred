// Recette : aucune (bilan de l’année : une progression, un graphique et deux listes)
import { db, useAsync } from "@alfred/sdk";
import { BarList, List, Page, PageGrid, PageSection, ProgressBar } from "socle-ui";

interface Sortie {
  id: string;
  lieu: string;
  jour: string;
  km: number;
  denivele: number;
  statut: string;
}

const lister = () => db.query<Sortie>("SELECT * FROM randonnees_sorties ORDER BY jour");

export default function Bilan() {
  const sorties = useAsync(lister, []);
  const etat = sorties.error ? "error" : sorties.data ? undefined : "loading";
  const faites = (sorties.data ?? []).filter((sortie) => sortie.statut === "faite");
  const prevues = (sorties.data ?? []).filter((sortie) => sortie.statut === "prévue");
  const km = faites.reduce((total, sortie) => total + sortie.km, 0);
  return (
    <Page>
      <PageSection title="Distance de l’année" state={etat} onRetry={sorties.reload}>
        <ProgressBar label={`${km} km sur 500`} value={(km / 500) * 100} />
      </PageSection>
      <PageGrid columns={2}>
        <PageSection title="Prochaines sorties" state={etat}>
          <List
            label="Prochaines sorties"
            selectionMode="none"
            items={prevues.map((sortie) => ({ id: sortie.id, title: sortie.lieu, meta: sortie.jour }))}
          />
        </PageSection>
        <PageSection title="Plus gros dénivelés" state={etat}>
          <BarList
            label="Plus gros dénivelés"
            items={[...faites]
              .sort((a, b) => b.denivele - a.denivele)
              .slice(0, 5)
              .map((sortie) => ({ id: sortie.id, label: sortie.lieu, value: sortie.denivele }))}
          />
        </PageSection>
      </PageGrid>
    </Page>
  );
}
