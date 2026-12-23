/** Labels for Alfred’s bubble (AP-2 to AP-5), in English. Reference: `../fr/pill.ts`. */
export const pill = {
  name: "Alfred",
  idle: "I’m listening whenever you speak",
  listening: "I’m listening…",
  typingPlaceholder: "Ask Alfred…",
  typingLabel: "Message for Alfred",
  changePlaceholder: "What should change?",
  thinking: "Alfred is thinking…",
  done: "Noted",
  failed: "I could not finish",
  report: "The work is done",
  later: "Later",
  other: "Something else",
  /** « Mails s’en occupe ». */
  handles: "is on it",
  entrusted: "It’s been handed over",
  /** « Mails n’a pas pu finir ». */
  failedWork: "could not finish",
  waiting: (count: number) => (count > 1 ? `${count} more questions waiting` : "1 more question waiting"),
  open: "Open",
  close: "Close",
  send: "Send",
  write: "Write",
  conversationTitle: "Bubble",
  work: {
    step: (position: number, total: number) => `Step ${position} of ${total}`,
    works: (agent: string) => `${agent} is working`,
  },
  /** À la suite du nom de l’agent : « Mails se repose ». */
  agents: {
    rests: "is resting",
    works: "is working",
    failed: "could not finish",
    tasks: (count: number) => `is on ${count} tasks`,
    working: (names: string) => `${names} are working`,
  },
  muted: {
    call: "I'm quiet: a call is in progress",
    mic: "I'm quiet: another app is using the mic",
    sound: "I'm quiet: sound is playing",
    quiet: "I only speak when spoken to: Do Not Disturb is on",
  },
  approval: {
    allow: "Allow",
    allowAlways: "Always here",
    deny: "Deny",
    see: "View",
  },
  preview: {
    field: (label: string, value: string) => `${label}: ${value}`,
    sources: "Taken from memory",
  },
  live: {
    listening: "I’m listening. Say “that’s all” to finish.",
    end: "End",
  },
  meeting: {
    context: "Meeting question",
    searching: "Searching…",
    say: "Say it",
    cancel: "Cancel",
    speaking: "Alfred is speaking in the meeting…",
    done: "Said in the meeting",
    failed: "Alfred has nothing to suggest",
  },
  activities: {
    stop: "Stop",
    stopFailed: "The activity could not be stopped.",
  },
  shortcuts: {
    title: "Bubble and voice",
    description: "Anywhere on the computer, even when Alfred is hidden. Click a shortcut, then press the keys.",
    notRead: "The bubble shortcuts could not be read",
    notActive: (label: string) => `The “${label}” shortcut is not active`,
    actions: {
      pill: {
        label: "Dictate to Alfred",
        description:
          "Hold: speak, then release to send. Short press: the microphone opens, a second press sends. Esc cancels.",
      },
      dictate: {
        label: "Dictate to Alfred, other key",
        description:
          "Hold: speak, then release to send. Short press: the microphone opens, a second press sends. Esc cancels.",
      },
      write: { label: "Write to Alfred", description: "The bubble opens, ready for typing." },
      live: {
        label: "Talk continuously",
        description: "The voice conversation starts; a second press or Esc ends it.",
      },
      bar: {
        label: "See the agents",
        description: "The agents open beside Alfred’s icon, with what they are doing. A second press closes them.",
      },
      meeting: {
        label: "Answer in a meeting",
        description:
          "During a meeting recorded by Alfred: he finds the question asked and prepares a short answer. “Say it” plays it in the meeting, in his voice and in his own name. A second press or Esc cancels.",
      },
    },
  },
  settings: {
    title: "Bubble",
    description:
      "Talk to Alfred without opening its window: it answers beside its icon, next to the clock. Its keys are set in “Shortcuts”.",
    showActivities: "Show what Alfred is doing in the background",
    showActivitiesDescription:
      "Listening to a meeting, reading, waiting: the ring around the icon turns while it lasts.",
    activitiesNotRead: "The activities setting could not be read",
    live: "Voice conversation",
    liveDescription:
      "Press the “Talk continuously” shortcut, or choose it in the icon menu: speak, Alfred answers aloud then listens again. “That’s all”, Esc or the shortcut end it.",
    liveSilence: "End of a sentence",
    liveSilenceDescription: "The silence after which your sentence goes to Alfred.",
    liveIdle: "Stop without speech",
    liveIdleDescription: "The conversation ends when nobody speaks for this long.",
    liveBargeIn: "Interrupt Alfred by speaking",
    liveBargeInDescription:
      "With headphones only: without them, the microphone would hear Alfred. Otherwise, “Stop the voice” in the bubble.",
    liveNotRead: "The voice conversation settings could not be read",
    liveSilences: {
      "600": "0.6 second",
      "800": "0.8 second",
      "900": "0.9 second",
      "1200": "1.2 seconds",
      "1600": "1.6 seconds",
    },
    liveIdles: {
      "15": "15 seconds",
      "30": "30 seconds",
      "60": "1 minute",
      "120": "2 minutes",
      "0": "Never",
    },
  },
  conversationDeleted: "The conversation that asked this question was deleted: the answer is not sent anywhere.",
  conversationUnreadable: "The bubble conversation could not be read: nothing was sent.",
  conversationArchived: "The conversation that asked this question is archived: unarchive it to answer.",
  reloadedWhileRunning: "Request interrupted: Alfred’s window reloaded.",
  reloadedWhileQueued: "Request not sent: Alfred’s window reloaded. It is waiting in the conversation.",
};
