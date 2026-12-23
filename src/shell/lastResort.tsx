/**
 * Une erreur de rendu que personne n’a rattrapée retire tout le contenu de la racine : la fenêtre restait vide, sans un
 * mot. La même racine dit alors le problème et propose de recharger. Rien n’est monté tant que tout va bien.
 */
import { createRoot, type Root, type RootOptions } from "react-dom/client";
import { Alert, SocleProvider, Stack } from "socle-ui";
import { useT } from "../i18n";
import { useAppearanceStore } from "./appearance";
import { rootErrorOptions } from "./rootErrors";
import { soclePlatform, socleStorageKey } from "./socle";

function LastResort() {
  const t = useT();
  const theme = useAppearanceStore((state) => state.theme);
  const locale = useAppearanceStore((state) => state.locale);
  return (
    <SocleProvider
      {...(theme ? { theme } : {})}
      locale={locale}
      color="tinted"
      density="desktop"
      platform={soclePlatform()}
      storageKey={socleStorageKey}
    >
      <Stack padding={24}>
        <Alert
          tone="danger"
          title={t.shell.page.windowBroken}
          action={{ label: t.shell.page.reload, onPress: () => window.location.reload() }}
          announce
        >
          {t.shell.page.windowBrokenHint}
        </Alert>
      </Stack>
    </SocleProvider>
  );
}

/** `createRoot` d’une fenêtre d’Alfred : chaque erreur est journalisée, et la fenêtre ne reste jamais vide. */
export function createWindowRoot(element: Element): Root {
  let told = false;
  const options: RootOptions = {
    ...rootErrorOptions,
    onUncaughtError(error, info) {
      rootErrorOptions.onUncaughtError?.(error, info);
      // Une seule fois : si ce message plantait à son tour, il se redessinerait sans fin.
      if (told) return;
      told = true;
      queueMicrotask(() => root.render(<LastResort />));
    },
  };
  const root = createRoot(element, options);
  return root;
}
