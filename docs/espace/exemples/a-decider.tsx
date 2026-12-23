// Recette : aucune (décisions : ce qui attend une réponse d’abord, les échéances à côté)
// Quand : « qu’est-ce que je dois faire », des demandes, des relances. L’utilisateur répond sur place, sans ouvrir.
import { announceChange, db, useAsync } from "@alfred/sdk";
import { Stack } from "@alfred/kit";
import { DateScale, DecisionList, Page, PageGrid, PageSection } from "socle-ui";

interface Devis {
  id: string;
  client: string;
  montant: number;
  envoye_le: string;
  expire_le: string;
}

const lister = () => db.query<Devis>("SELECT * FROM devis_devis WHERE reponse IS NULL ORDER BY expire_le");

export default function ADecider() {
  const lecture = useAsync(lister, []);
  const devis = lecture.data ?? [];
  const state = lecture.data ? "ready" : lecture.error ? "error" : "loading";
  const repondre = (id: string, reponse: string) => async () => {
    await db.execute("UPDATE devis_devis SET reponse = ? WHERE id = ?", [reponse, id]);
    lecture.reload();
    void announceChange();
  };
  return (
    <Page>
      <PageGrid columns="main-side">
        <PageSection
          title="Devis sans réponse"
          state={state}
          onRetry={lecture.reload}
          {...(lecture.data?.length === 0 ? { empty: { title: "Tout est réglé" } } : {})}
        >
          <DecisionList
            label="Devis sans réponse"
            type="money"
            items={devis.map((un) => ({
              id: un.id,
              title: un.client,
              value: un.montant,
              actions: [
                { label: "Accepté", primary: true, onPress: repondre(un.id, "accepte") },
                { label: "Refusé", onPress: repondre(un.id, "refuse") },
              ],
            }))}
          />
        </PageSection>
        <PageSection title="Échéances" state={state} onRetry={lecture.reload}>
          <Stack gap="lg">
            {devis.slice(0, 4).map((un) => (
              <DateScale key={un.id} label={un.client} start={un.envoye_le} end={un.expire_le} value={new Date()} />
            ))}
          </Stack>
        </PageSection>
      </PageGrid>
    </Page>
  );
}
