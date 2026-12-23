import { db } from "@alfred/sdk";

export default async function ({ mois }: { mois: string }) {
  return db.query(
    "SELECT categorie, sum(montant) AS total FROM depenses_depenses WHERE substr(jour, 1, 7) = ? GROUP BY categorie ORDER BY total DESC",
    [mois],
  );
}
