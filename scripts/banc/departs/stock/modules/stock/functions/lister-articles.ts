import { db } from "@alfred/sdk";

export default async function () {
  return db.query("SELECT id, nom, qte AS quantite FROM stock_articles ORDER BY nom");
}
