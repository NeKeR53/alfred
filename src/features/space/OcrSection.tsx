import type { SettingsSection } from "socle-ui";
import { downloadProgress, type LocalModel, useLocalModelSection } from "./SemanticSection";

export type OcrModel = LocalModel;

/** Modèle local de lecture des images (OCR) : téléchargé une fois, avec l’accord de l’utilisateur. */
export function useOcrSection(): SettingsSection {
  return useLocalModelSection({
    id: "ocr",
    command: "ocr",
    event: "ocr:changed",
    title: "Lecture des images",
    purpose:
      "Lit le texte des images, des photos de documents et des PDF scannés (OCR), en français comme dans 50 autres langues.",
    describe: (model) => {
      const progress = downloadProgress(model);
      if (model?.status === "ready")
        return `Prêt. Les images et les PDF scannés se lisent sur cet ordinateur.${model.revision ? ` Version ${model.revision}.` : ""}`;
      if (model?.status === "downloading") return `Téléchargement en cours${progress ? ` : ${progress}` : "…"}`;
      if (model?.status === "damaged") return model.damaged ?? "Le modèle est abîmé : téléchargez-le à nouveau.";
      return `Environ ${model?.sizeMb ?? 30} Mo à télécharger une seule fois (${model?.model ?? "PaddlePaddle PP-OCRv6 small"}, français compris).`;
    },
  });
}
