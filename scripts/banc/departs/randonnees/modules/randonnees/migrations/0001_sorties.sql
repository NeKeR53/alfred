-- statut : 'faite' ou 'prévue'. km : distance. denivele : mètres montés.
CREATE TABLE randonnees_sorties (
  id TEXT PRIMARY KEY,
  lieu TEXT NOT NULL,
  jour TEXT NOT NULL,
  km REAL NOT NULL,
  denivele INTEGER NOT NULL,
  statut TEXT NOT NULL
);
INSERT INTO randonnees_sorties VALUES
  ('r1', 'Lac Blanc', strftime('%Y', 'now') || '-01-14', 12.5, 1050, 'faite'),
  ('r2', 'Crêt de la Neige', strftime('%Y', 'now') || '-01-20', 18.0, 980, 'faite'),
  ('r3', 'Pointe Percée', strftime('%Y', 'now') || '-01-02', 16.5, 1540, 'faite'),
  ('r4', 'Mont Granier', strftime('%Y', 'now') || '-01-06', 14.0, 1130, 'faite'),
  ('r5', 'Dent de Crolles', strftime('%Y', 'now') || '-01-09', 11.0, 720, 'faite'),
  ('r6', 'Grand Veymont', date('now', '+9 days'), 15.0, 1000, 'prévue'),
  ('r7', 'Col du Bonhomme', date('now', '+30 days'), 21.0, 1290, 'prévue');
