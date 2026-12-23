import { db } from "@alfred/sdk";

export default async function () {
  const [ligne] = await db.query<{ nombre: number }>(
    "SELECT count(*) AS nombre FROM taches_taches WHERE faite = 0 AND echeance < date('now')",
  );
  return ligne;
}
