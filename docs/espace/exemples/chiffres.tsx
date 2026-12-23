// Recette : aucune (synthèse : une courbe domine, trois lectures plus courtes la complètent)
// Quand : « où en suis-je », un bilan, une vue d’ensemble. L’évolution est le sujet, le reste l’explique.
import { db, useAsync } from "@alfred/sdk";
import { BarList, Breakdown, Chart, Page, PageGrid, PageSection, UnitGrid } from "socle-ui";

interface Vente {
  id: string;
  mois: string;
  objet: string;
  famille: string;
  montant: number;
  payee: number;
}

const lister = () => db.query<Vente>("SELECT * FROM atelier_ventes ORDER BY mois");
const euros = (valeur: number) => `${Math.round(valeur)} €`;

/** Total des montants par clé, du plus gros au plus petit. */
function totaux(ventes: Vente[], cle: "mois" | "objet" | "famille") {
  const sommes = new Map<string, number>();
  for (const vente of ventes) sommes.set(vente[cle], (sommes.get(vente[cle]) ?? 0) + vente.montant);
  return [...sommes].map(([id, value]) => ({ id, label: id, value })).sort((a, b) => b.value - a.value);
}

export default function Chiffres() {
  const lecture = useAsync(lister, []);
  const ventes = lecture.data ?? [];
  // La page se dessine tout de suite ; chaque bloc montre son attente ou son échec.
  const bloc = {
    state: lecture.data ? ("ready" as const) : lecture.error ? ("error" as const) : ("loading" as const),
    onRetry: lecture.reload,
  };
  const mois = totaux(ventes, "mois").sort((a, b) => a.id.localeCompare(b.id));
  const total = ventes.reduce((somme, vente) => somme + vente.montant, 0);
  const payees = ventes.filter((vente) => vente.payee === 1).length;
  return (
    <Page>
      <PageGrid columns="main-side">
        <PageSection label="Ventes par mois" {...bloc}>
          <Chart
            type="bar"
            label={`Ventes par mois, ${euros(total)} en tout`}
            categories={mois.map((ligne) => ligne.label)}
            series={[{ id: "ventes", label: "Ventes", values: mois.map((ligne) => ligne.value) }]}
            formatValue={euros}
            figure={{ value: euros(total) }}
          />
        </PageSection>
        <PageSection title="Factures payées" {...bloc}>
          <UnitGrid value={payees} total={ventes.length} label={`${payees} factures payées sur ${ventes.length}`}>
            <b>{payees}</b> payées sur {ventes.length}
          </UnitGrid>
        </PageSection>
      </PageGrid>
      <PageGrid columns={2}>
        <PageSection title="Objets les plus vendus" {...bloc}>
          <BarList label="Objets par ventes" type="money" items={totaux(ventes, "objet").slice(0, 5)} />
        </PageSection>
        <PageSection title="Par famille" {...bloc}>
          <Breakdown label="Ventes par famille" type="money" items={totaux(ventes, "famille")} />
        </PageSection>
      </PageGrid>
    </Page>
  );
}
