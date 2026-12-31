/** Contrat de `clients` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export { AccountEditor, accountEditorHeading, urlError } from "./AccountEditor";
export { accountUsers, usageSentence } from "./accountPages";
export { AUTH_TYPES } from "./authTypes";
export {
  type AuthType,
  type ClientConfig,
  type ClientInstanceConfig,
  type ClientInstanceItem,
  type ClientItem,
  type ClientMethod,
  type ClientsOverview,
  deleteClient,
  deleteInstance,
  type FailureReason,
  listClients,
  probeAddress,
  saveInstance,
  testClient,
  validateClient,
} from "./core";
export { createFromTemplate, templateOf } from "./fromTemplate";
export { ParamFields, paramErrors, paramValues } from "./ParamFields";
export { type ClientsController, STATUS, targetKey, useClients } from "./useClients";
