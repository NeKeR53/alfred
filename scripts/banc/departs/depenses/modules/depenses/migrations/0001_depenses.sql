CREATE TABLE depenses_depenses (
  id TEXT PRIMARY KEY,
  jour TEXT NOT NULL,
  categorie TEXT NOT NULL,
  montant REAL NOT NULL
);
INSERT INTO depenses_depenses VALUES
  ('d1', '2026-10-03', 'Courses', 120.5),
  ('d2', '2026-10-11', 'Courses', 79.5),
  ('d3', '2026-10-19', 'Transport', 45.0),
  ('d4', '2026-11-02', 'Courses', 60.0),
  ('d5', '2026-11-28', 'Loisirs', 32.0),
  -- Ce mois-ci : 640 au total.
  ('d6', date('now', 'start of month'), 'Travaux', 400.0),
  ('d7', date('now', 'start of month'), 'Courses', 150.0),
  ('d8', date('now', 'start of month'), 'Transport', 90.0);
