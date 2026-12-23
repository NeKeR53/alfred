CREATE TABLE taches_taches (
  id TEXT PRIMARY KEY,
  titre TEXT NOT NULL,
  echeance TEXT NOT NULL,
  faite INTEGER NOT NULL DEFAULT 0
);
INSERT INTO taches_taches VALUES
  ('t1', 'Renvoyer le contrat signé', date('now', '-6 days'), 0),
  ('t2', 'Changer le pneu du vélo', date('now', '-2 days'), 0),
  ('t3', 'Commander les étiquettes', date('now', '-1 days'), 0),
  ('t4', 'Appeler le plombier', date('now', '-4 days'), 1),
  ('t5', 'Préparer le voyage', date('now', '+12 days'), 0);
