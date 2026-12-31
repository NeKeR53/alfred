/** Demandes d’une page relayées au cœur, une par commande. */

import { invoke } from "../../lib/native";

export const frameCore = {
  filesImportDropped: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.files.importDropped", ...args),
  badgesUpdate: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.badges.update", ...args),
  menuZonesUpdate: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.menuZones.update", ...args),
  menuSectionsUpdate: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.menuSections.update", ...args),
  shellOpenExternal: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.shell.openExternal", ...args),
  functionsAuthorize: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.functions.authorize", ...args),
  statesGet: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("frame.states.get", ...args),
  statesPublish: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.states.publish", ...args),
  statesSubscribe: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.states.subscribe", ...args),
  statesUnsubscribe: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.states.unsubscribe", ...args),
  statesRefresh: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.states.refresh", ...args),
  agentsWatch: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("frame.agents.watch", ...args),
  agentsCancelWatch: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.agents.cancelWatch", ...args),
  voiceSpeak: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("frame.voice.speak", ...args),
  voiceSpeakStop: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.voice.speak.stop", ...args),
  voiceListenStart: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.voice.listen.start", ...args),
  voiceListenStop: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.voice.listen.stop", ...args),
  voiceListenCancel: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.voice.listen.cancel", ...args),
  voiceTranscribe: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.voice.transcribe", ...args),
  voiceTranscribeCancel: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.voice.transcribe.cancel", ...args),
  relay: <Result = unknown>(method: string, args: Record<string, unknown>) => invoke<Result>(`frame.${method}`, args),
  clientsRequest: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.clients.request", ...args),
  clientsDownload: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.clients.download", ...args),
  clientsStream: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.clients.stream", ...args),
  clientsSocket: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.clients.socket", ...args),
  channelsRead: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.channels.read", ...args),
  channelsRelease: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.channels.release", ...args),
  channelsWrite: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.channels.write", ...args),
  channelsClose: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.channels.close", ...args),
  cliRun: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("frame.cli.run", ...args),
  pythonCreate: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.python.create", ...args),
  pythonCall: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("frame.python.call", ...args),
  pythonRun: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("frame.python.run", ...args),
  pythonDispose: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.python.dispose", ...args),
  pythonChannel: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.python.channel", ...args),
  pythonStatus: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.python.status", ...args),
  pythonRelease: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.python.release", ...args),
  filesSave: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("frame.files.save", ...args),
  filesList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("frame.files.list", ...args),
  historyList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("frame.history.list", ...args),
  historyRevert: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.history.revert", ...args),
  eventsPublish: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.events.publish", ...args),
  memoryNote: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("frame.memory.note", ...args),
  memoryAddFile: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.memory.addFile", ...args),
  commandsRun: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("frame.commands.run", ...args),
  semanticSearch: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.semantic.search", ...args),
  semanticStatus: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.semantic.status", ...args),
  visionDescribe: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.vision.describe", ...args),
  visionAsk: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("frame.vision.ask", ...args),
  visionStatus: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.vision.status", ...args),
  aiDecide: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("frame.ai.decide", ...args),
  aiLearnedDecisions: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.ai.learnedDecisions", ...args),
  searchQuery: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("frame.search.query", ...args),
  jobsStart: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("frame.jobs.start", ...args),
  jobsList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("frame.jobs.list", ...args),
  automationsTrigger: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.automations.trigger", ...args),
  meetingsSearch: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.meetings.search", ...args),
  meetingsStart: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.meetings.start", ...args),
  meetingsSetParticipants: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.meetings.setParticipants", ...args),
  meetingsSetPeople: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.meetings.setPeople", ...args),
  meetingsImportPaths: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.meetings.importPaths", ...args),
  meetingsImport: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.meetings.import", ...args),
  meetingsRename: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.meetings.rename", ...args),
  meetingsNameSpeaker: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.meetings.nameSpeaker", ...args),
  meetingsAudio: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.meetings.audio", ...args),
  meetingsVoiceSample: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.meetings.voiceSample", ...args),
  meetingsForgetVoice: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.meetings.forgetVoice", ...args),
  meetingsKnownVoiceSample: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.meetings.knownVoiceSample", ...args),
  meetingsRenameVoice: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.meetings.renameVoice", ...args),
  meetingsFollowup: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.meetings.followup", ...args),
  meetingsSetSummary: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.meetings.setSummary", ...args),
  meetingsExport: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.meetings.export", ...args),
  meetingsSaveSettings: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.meetings.saveSettings", ...args),
  meetingsDownloadModel: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.meetings.downloadModel", ...args),
  meetingsWatch: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.meetings.watch", ...args),
  documentsPdf: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.documents.pdf", ...args),
  documentsCsv: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.documents.csv", ...args),
  documentsXlsx: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.documents.xlsx", ...args),
  documentsDocx: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.documents.docx", ...args),
  documentsPptx: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.documents.pptx", ...args),
  documentsExtractText: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.documents.extractText", ...args),
  documentsOcr: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.documents.ocr", ...args),
  filesImportPaths: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.files.importPaths", ...args),
  filesGet: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("frame.files.get", ...args),
  filesExportTo: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.files.exportTo", ...args),
  clientsClearCache: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.clients.clearCache", ...args),
  foldersGrantPicked: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.folders.grantPicked", ...args),
  foldersList: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("frame.folders.list", ...args),
  foldersEntries: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.folders.entries", ...args),
  foldersWriteText: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.folders.writeText", ...args),
  foldersWriteFile: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.folders.writeFile", ...args),
  foldersRename: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.folders.rename", ...args),
  foldersOpen: <Result = unknown>(...args: [Record<string, unknown>?]) => invoke<Result>("frame.folders.open", ...args),
  clientsInstances: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.clients.instances", ...args),
  clientsParams: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("frame.clients.params", ...args),
  secretsWriteEnvFile: <Result = unknown>(...args: [Record<string, unknown>?]) =>
    invoke<Result>("secrets.writeEnvFile", ...args),
};
