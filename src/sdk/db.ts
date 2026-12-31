/** SDK : base de données de l’espace. */

import { request } from "./bridge";

// --- Base de données de l’espace -------------------------------------------------------------------------------

export type SqlValue = string | number | boolean | null;

export const db = {
  /** Exécute une requête de lecture et renvoie les lignes, chacune sous forme d’objet colonne → valeur. */
  query<Row = Record<string, SqlValue>>(sql: string, params: SqlValue[] = []): Promise<Row[]> {
    return request<Row[]>("db.query", { sql, params });
  },
  /** Exécute une écriture ; renvoie le nombre de lignes touchées et l’identifiant de la dernière insertion. */
  execute(sql: string, params: SqlValue[] = []): Promise<{ changes: number; lastInsertId: number }> {
    return request("db.execute", { sql, params });
  },
};
