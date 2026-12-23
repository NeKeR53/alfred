/** Texte mis en forme (liste, titre, tableau) ; brut le temps de charger la mise en forme. */
import { lazy, Suspense } from "react";
import { Text } from "socle-ui";
import type { LongTextProps } from "./LongText";

const LongText = lazy(() => import("./LongText"));

export function FormattedText(props: LongTextProps) {
  return (
    <Suspense fallback={<Text>{props.text}</Text>}>
      <LongText {...props} />
    </Suspense>
  );
}
