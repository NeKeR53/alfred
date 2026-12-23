/** Les lecteurs de documents de socle-ui, chargés à la demande : le premier document ouvert seul paie leur chargement. */

/** pdf.js et son worker. */
export async function loadPdf() {
  const pdfjs = await import("pdfjs-dist");
  if (!pdfjs.GlobalWorkerOptions.workerSrc) {
    const { default: workerUrl } = await import("pdfjs-dist/build/pdf.worker.min.mjs?url");
    pdfjs.GlobalWorkerOptions.workerSrc = workerUrl;
  }
  return pdfjs;
}

/** Le moteur Office du socle : Word, PowerPoint, classeurs, CSV. */
export function loadOffice() {
  return import("socle-ui/office");
}
