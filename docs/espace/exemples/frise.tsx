// Recette : aucune (frise : le temps est le sujet, le moment choisi se lit dessous)
// Quand : « que s’est-il passé », un historique, une saison, des événements de plusieurs sources à rapprocher.
import { db, useAsync } from "@alfred/sdk";
import { useState } from "react";
import { DescriptionList, EventTimeline, FormattedValue, Page, PageSection, SegmentedControl } from "socle-ui";

interface Geste {
  id: string;
  parcelle: string;
  jour: string;
  geste: string;
  note: string;
}

const DUREES = { mois: 31, saison: 92, annee: 366 };
type Duree = keyof typeof DUREES;
const lister = () => db.query<Geste>("SELECT * FROM jardin_gestes ORDER BY jour");

export default function Frise() {
  const lecture = useAsync(lister, []);
  const [duree, choisirDuree] = useState<Duree>("saison");
  const [choisi, choisir] = useState<string>();
  const [maintenant] = useState(() => new Date());
  const debut = new Date(maintenant.getTime() - DUREES[duree] * 86_400_000);
  const gestes = (lecture.data ?? []).filter((un) => new Date(un.jour) >= debut);
  const parcelles = [...new Set(gestes.map((un) => un.parcelle))];
  const detail = gestes.find((un) => un.id === choisi) ?? gestes.at(-1);
  return (
    <Page
      toolbar={
        <SegmentedControl
          label="Période"
          value={duree}
          onChange={(valeur) => choisirDuree(valeur as Duree)}
          options={[
            { value: "mois", label: "Mois" },
            { value: "saison", label: "Saison" },
            { value: "annee", label: "Année" },
          ]}
        />
      }
    >
      <PageSection
        label="Gestes par parcelle"
        state={lecture.data ? "ready" : lecture.error ? "error" : "loading"}
        onRetry={lecture.reload}
        {...(lecture.data && !gestes.length ? { empty: { title: "Aucun geste sur cette période" } } : {})}
      >
        <EventTimeline
          label="Gestes au jardin"
          start={debut}
          end={maintenant}
          selectedId={detail?.id}
          onSelect={choisir}
          lanes={parcelles.map((parcelle) => ({
            id: parcelle,
            label: parcelle,
            events: gestes
              .filter((un) => un.parcelle === parcelle)
              .map((un) => ({ id: un.id, at: un.jour, title: un.geste })),
          }))}
        />
      </PageSection>
      {detail && (
        <PageSection title={detail.geste} meta={detail.parcelle}>
          <DescriptionList
            items={[
              { label: "Jour", value: <FormattedValue type="date" value={detail.jour} /> },
              { label: "Note", value: detail.note },
            ]}
          />
        </PageSection>
      )}
    </Page>
  );
}
