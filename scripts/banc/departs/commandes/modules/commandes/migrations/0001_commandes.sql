CREATE TABLE commandes_commandes (
  id TEXT PRIMARY KEY,
  numero TEXT NOT NULL,
  client TEXT NOT NULL,
  statut TEXT NOT NULL,
  montant REAL NOT NULL,
  date_commande TEXT NOT NULL,
  remarque TEXT NOT NULL DEFAULT ''
);
WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 40)
INSERT INTO commandes_commandes (id, numero, client, statut, montant, date_commande, remarque)
SELECT 'c' || i, 'CMD-' || (1000 + i),
  CASE i % 5 WHEN 0 THEN 'Atelier Morin' WHEN 1 THEN 'Boulangerie Petit' WHEN 2 THEN 'Garage Lenoir' WHEN 3 THEN 'Librairie Horizon' ELSE 'Ferme des Tilleuls' END,
  CASE i % 4 WHEN 0 THEN 'livrée' WHEN 1 THEN 'en attente' WHEN 2 THEN 'expédiée' ELSE 'annulée' END,
  round(35.5 * i, 2), date('now', '-' || i || ' days'), 'Remarque de la commande ' || (1000 + i)
FROM n;
