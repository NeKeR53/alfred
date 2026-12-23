CREATE TABLE stock_articles (
  id TEXT PRIMARY KEY,
  nom TEXT NOT NULL,
  quantite INTEGER NOT NULL
);
INSERT INTO stock_articles VALUES
  ('a1', 'Vis à bois 4 x 40', 320),
  ('a2', 'Charnières laiton', 18),
  ('a3', 'Colle à carrelage', 6);
