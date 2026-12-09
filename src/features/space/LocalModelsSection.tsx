import { Settings2 } from "lucide-react";
import { Fragment } from "react";
import { Alert, type SettingsSection } from "socle-ui";
import { useDecisionsSection } from "./DecisionsSection";
import { describeSource, useModelSource } from "./ModelSourceSection";
import { useOcrSection } from "./OcrSection";
import { useSemanticSection } from "./SemanticSection";
import { useVisionSection } from "./VisionSection";

/**
 * « Modèles locaux » : une ligne par modèle téléchargé à la demande (recherche par le sens, décisions, lecture des
 * images, et un par modèle de compréhension des images). La source des téléchargements est dite dans la description et se change par l’action de la section.
 */
export function useLocalModelsSection(): SettingsSection {
  const models = [useSemanticSection(), useDecisionsSection(), useOcrSection(), useVisionSection()];
  const { source, error, edit } = useModelSource();
  const alerts = models.filter((model) => model.content);
  return {
    id: "models",
    title: "Modèles locaux",
    description: `Ils calculent sur cet ordinateur : rien n’est envoyé à un service. Chacun se télécharge une seule fois, avec votre accord. Source : ${source ? describeSource(source) : "…"}`,
    actions: [
      {
        id: "source",
        label: "Changer la source des modèles…",
        icon: <Settings2 size={16} aria-hidden="true" />,
        primary: true,
        isDisabled: !source,
        onPress: edit,
      },
    ],
    settings: models.flatMap((model) => model.settings ?? []),
    content:
      alerts.length || error ? (
        <>
          {alerts.map((model) => (
            <Fragment key={model.id}>{model.content}</Fragment>
          ))}
          {error ? (
            <Alert announce tone="danger" title="La source des modèles n’a pas pu être lue">
              {error}
            </Alert>
          ) : null}
        </>
      ) : undefined,
  };
}
