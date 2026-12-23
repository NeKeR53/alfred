// Recette : aucune (écriture : le texte prend toute la page, son rendu reste à droite)
// Quand : « rédiger », préparer, relire. L’objet se travaille à l’écran ; il n’y a ni liste ni tableau.
import { announceChange, db, notifyActionError, useAsync } from "@alfred/sdk";
import { useState } from "react";
import { Workspace } from "socle-ui";
import { Markdown } from "socle-ui/markdown";
import { MarkdownEditor } from "socle-ui/markdown-editor";

const lire = async () => {
  const [lettre] = await db.query<{ texte: string }>("SELECT texte FROM lettre_brouillon WHERE id = 1");
  return lettre?.texte ?? "";
};
const garder = (texte: string) =>
  db.execute("INSERT INTO lettre_brouillon (id, texte) VALUES (1, ?) ON CONFLICT(id) DO UPDATE SET texte = excluded.texte", [
    texte,
  ]);

export default function Ecrire() {
  const lecture = useAsync(lire, []);
  // Ce que l’utilisateur tape passe avant la dernière valeur lue.
  const [saisi, saisir] = useState<string>();
  const texte = saisi ?? lecture.data ?? "";
  const enregistrer = () =>
    garder(texte).then(
      () => void announceChange(),
      (erreur) => notifyActionError({ label: "Enregistrer" }, erreur),
    );
  return (
    <Workspace id="lettre">
      <Workspace.Zone placement="center" label="Lettre" header={false}>
        <MarkdownEditor
          label="Lettre du mois"
          hideLabel
          fill
          value={texte}
          onChange={saisir}
          onBlur={enregistrer}
          isReadOnly={lecture.data === undefined}
          placeholder="Ce mois-ci…"
        />
      </Workspace.Zone>
      <Workspace.Zone placement="right" label="Aperçu" title="Aperçu" display="fixed">
        <Markdown>{texte}</Markdown>
      </Workspace.Zone>
    </Workspace>
  );
}
