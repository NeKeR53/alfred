/** Les fonctionnalités s’inscrivent auprès de la coquille (`shell/slots.ts`). Importé avant tout rendu. */
import { useReadyServicesReload } from "../features/setup/useModuleSetup";
import { requestReveal } from "../features/vault/SecretReveal";
import { slots } from "../shell/slots";

slots.reveal = requestReveal;
slots.usePageReloads = useReadyServicesReload;
