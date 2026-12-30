-- table settings
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
-- index sqlite_autoindex_settings_1
;
-- table grants
CREATE TABLE grants (
           space TEXT NOT NULL, subject TEXT NOT NULL, resource TEXT NOT NULL, granted_at TEXT NOT NULL,
           PRIMARY KEY (space, subject, resource));
-- index sqlite_autoindex_grants_1
;
-- table journal
CREATE TABLE journal (
           id INTEGER PRIMARY KEY AUTOINCREMENT, space TEXT NOT NULL, at TEXT NOT NULL, kind TEXT NOT NULL,
           subject TEXT NOT NULL, status TEXT NOT NULL, duration_ms INTEGER, summary TEXT NOT NULL, detail TEXT);
-- table sqlite_sequence
CREATE TABLE sqlite_sequence(name,seq);
-- index journal_space_at
CREATE INDEX journal_space_at ON journal (space, id DESC);
-- table conversations
CREATE TABLE conversations (
           id TEXT PRIMARY KEY, space TEXT NOT NULL, updated_at TEXT NOT NULL, data TEXT NOT NULL, header TEXT);
-- index sqlite_autoindex_conversations_1
;
-- index conversations_space
CREATE INDEX conversations_space ON conversations (space, updated_at DESC);
-- table agent_page_specs
CREATE TABLE agent_page_specs (
             conversation TEXT PRIMARY KEY,
             space TEXT NOT NULL,
             module TEXT NOT NULL,
             page TEXT NOT NULL,
             spec TEXT NOT NULL
         );
-- index sqlite_autoindex_agent_page_specs_1
;
-- table mockup_gates
CREATE TABLE mockup_gates (conversation TEXT PRIMARY KEY, data TEXT NOT NULL);
-- index sqlite_autoindex_mockup_gates_1
;
-- table agent_scopes
CREATE TABLE agent_scopes (
           conversation TEXT PRIMARY KEY, module TEXT NOT NULL, functions TEXT NOT NULL);
-- index sqlite_autoindex_agent_scopes_1
;
-- table meetings
CREATE TABLE meetings (
           id TEXT PRIMARY KEY, title TEXT NOT NULL, created_at TEXT NOT NULL, source TEXT NOT NULL,
           status TEXT NOT NULL, error TEXT, notice TEXT, duration_ms INTEGER NOT NULL DEFAULT 0,
           language TEXT NOT NULL DEFAULT 'fr', model TEXT, diarized INTEGER NOT NULL DEFAULT 0, summary TEXT, participants INTEGER, people TEXT, kind TEXT NOT NULL DEFAULT 'reunion', audio_until TEXT, followup TEXT, titled INTEGER NOT NULL DEFAULT 0, drops_prints INTEGER NOT NULL DEFAULT 0);
-- index sqlite_autoindex_meetings_1
;
-- table meeting_segments
CREATE TABLE meeting_segments (
           meeting TEXT NOT NULL, idx INTEGER NOT NULL, start_ms INTEGER NOT NULL, end_ms INTEGER NOT NULL,
           text TEXT NOT NULL, speaker INTEGER, track INTEGER, ask TEXT, words TEXT, PRIMARY KEY (meeting, idx));
-- index sqlite_autoindex_meeting_segments_1
;
-- table meeting_speakers
CREATE TABLE meeting_speakers (
           meeting TEXT NOT NULL, speaker INTEGER NOT NULL, name TEXT, voice TEXT, embedding BLOB,
           speech_ms INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (meeting, speaker));
-- index sqlite_autoindex_meeting_speakers_1
;
-- table meeting_voices
CREATE TABLE meeting_voices (
           id TEXT PRIMARY KEY, name TEXT NOT NULL, embedding BLOB NOT NULL, samples INTEGER NOT NULL,
           updated_at TEXT NOT NULL, source_meeting TEXT, source_speaker INTEGER);
-- index sqlite_autoindex_meeting_voices_1
;
-- table meeting_search
CREATE VIRTUAL TABLE meeting_search USING fts5(
           meeting UNINDEXED, kind UNINDEXED, ref UNINDEXED, text, tokenize = 'unicode61 remove_diacritics 2');
-- table meeting_search_data
CREATE TABLE 'meeting_search_data'(id INTEGER PRIMARY KEY, block BLOB);
-- table meeting_search_idx
CREATE TABLE 'meeting_search_idx'(segid, term, pgno, PRIMARY KEY(segid, term)) WITHOUT ROWID;
-- table meeting_search_content
CREATE TABLE 'meeting_search_content'(id INTEGER PRIMARY KEY, c0, c1, c2, c3);
-- table meeting_search_docsize
CREATE TABLE 'meeting_search_docsize'(id INTEGER PRIMARY KEY, sz BLOB);
-- table meeting_search_config
CREATE TABLE 'meeting_search_config'(k PRIMARY KEY, v) WITHOUT ROWID;
-- table meeting_marks
CREATE TABLE meeting_marks (
           id INTEGER PRIMARY KEY AUTOINCREMENT, meeting TEXT NOT NULL, kind TEXT NOT NULL,
           start_ms INTEGER NOT NULL, end_ms INTEGER NOT NULL, track INTEGER,
           name TEXT, voice TEXT, remember INTEGER NOT NULL DEFAULT 0);
-- index meeting_marks_meeting
CREATE INDEX meeting_marks_meeting ON meeting_marks (meeting);
-- table pill_contents
CREATE TABLE pill_contents (
           id TEXT PRIMARY KEY, at INTEGER NOT NULL, bell INTEGER NOT NULL, read INTEGER NOT NULL DEFAULT 0, data TEXT NOT NULL, card INTEGER NOT NULL DEFAULT 0);
-- index sqlite_autoindex_pill_contents_1
;
-- table pill_launches
CREATE TABLE pill_launches (id TEXT PRIMARY KEY, at INTEGER NOT NULL, agent TEXT NOT NULL, data TEXT NOT NULL);
-- index sqlite_autoindex_pill_launches_1
;
-- table desk_alarms
CREATE TABLE desk_alarms (id TEXT PRIMARY KEY, at INTEGER NOT NULL, kind TEXT NOT NULL, subject TEXT);
-- index sqlite_autoindex_desk_alarms_1
;
-- table agent_tasks
CREATE TABLE agent_tasks (
           conversation TEXT NOT NULL, task_id TEXT NOT NULL, status TEXT NOT NULL,
           started_at INTEGER NOT NULL, ended_at INTEGER, updated_at INTEGER NOT NULL,
           task TEXT NOT NULL, items TEXT NOT NULL, cut INTEGER NOT NULL,
           PRIMARY KEY (conversation, task_id));
-- index sqlite_autoindex_agent_tasks_1
;
-- table voice_said
CREATE TABLE voice_said (
           id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, conversation TEXT NOT NULL, agent TEXT NOT NULL,
           phrase TEXT NOT NULL);
-- index voice_said_conversation
CREATE INDEX voice_said_conversation ON voice_said (conversation, id DESC);
