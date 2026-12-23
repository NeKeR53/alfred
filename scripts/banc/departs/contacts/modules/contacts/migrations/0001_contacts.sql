CREATE TABLE contacts_contacts (
  id TEXT PRIMARY KEY,
  nom TEXT NOT NULL,
  ville TEXT NOT NULL,
  naissance TEXT NOT NULL
);
-- Trois personnes nées ce mois-ci, deux un autre mois.
INSERT INTO contacts_contacts VALUES
  ('p1', 'Inès Caradec', 'Brest', '1988-' || strftime('%m', 'now') || '-03'),
  ('p2', 'Victor Almeida', 'Lyon', '1975-' || strftime('%m', 'now') || '-17'),
  ('p3', 'Salomé Renaudin', 'Nantes', '1994-' || strftime('%m', 'now') || '-26'),
  ('p4', 'Hugo Baptistin', 'Lille', '1981-' || strftime('%m', 'now', 'start of month', '+4 months') || '-11'),
  ('p5', 'Nora Quillien', 'Vannes', '1990-' || strftime('%m', 'now', 'start of month', '+7 months') || '-21');
