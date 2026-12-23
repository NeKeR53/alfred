import { db, shell } from "@alfred/sdk";

export default async function () {
  const [{ total }] = await db.query<{ total: number }>(
    "SELECT coalesce(sum(montant), 0) AS total FROM depenses_depenses WHERE substr(jour, 1, 7) = strftime('%Y-%m', 'now')",
  );
  if (total > 500) await shell.notify({ title: `Dépenses du mois : ${total} €` });
  return { total };
}
